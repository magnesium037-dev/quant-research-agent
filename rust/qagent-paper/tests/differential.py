"""Python <-> Rust differential + golden generator for `qagent-paper`.

Replays `tests/fixtures/scenarios.json` with the original Python `qagent.paper` /
`qagent.paper_runner` (PYTHONPATH=src, .venv python, no network) and with the Rust
`paper-driver`, normalizes the per-scenario temporary home path to `<HOME>`, and compares
every line byte-for-byte (values, dict field order, CPython float text, error class/message,
persisted state file bytes).

Usage (from the repository root):
  .venv\\Scripts\\python.exe rust\\qagent-paper\\tests\\differential.py
  .venv\\Scripts\\python.exe rust\\qagent-paper\\tests\\differential.py --write-golden
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from contextlib import ExitStack, contextmanager
from datetime import date
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import pandas as pd

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "src"))

from qagent import paper, paper_runner  # noqa: E402

SYMBOLS = list(paper.SYMBOLS)
FIXTURES = HERE / "fixtures" / "scenarios.json"
GOLDEN = HERE / "golden" / "scenarios.expected.jsonl"
RUST_BIN = HERE.parent / "target" / "debug" / "paper-driver.exe"


def build_fixture(name, source, calendars):
    base = pd.DatetimeIndex(pd.to_datetime(calendars["base"]))
    short = pd.DatetimeIndex(pd.to_datetime(calendars["short"]))
    adjust = {s: "hfq" for s in SYMBOLS}
    frames = {}

    def base_frames(dates, values_by_symbol):
        for number, symbol in enumerate(SYMBOLS):
            values = values_by_symbol(number, len(dates))
            frame = pd.DataFrame({
                "Open": values, "High": [x + 1 for x in values],
                "Low": [x - 1 for x in values], "Close": values, "Volume": 1000.0,
            }, index=dates)
            frames[symbol] = frame

    if name in ("base", "adjust_qfq", "extra"):
        dates = base
        base_frames(dates, lambda n, length: [10 + i * (.02 if n < 2 else -.01) for i in range(length)])
        if name == "extra":
            frames["000000"] = frames["510300"].copy()
        if name == "adjust_qfq":
            adjust["510300"] = "qfq"
    elif name == "gap":
        dates = base
        base_frames(dates, lambda n, length: [10 + i * (.02 if n < 2 else -.01) for i in range(length)])
        for frame in frames.values():
            frame.loc["2024-01-01", ["Open", "High", "Low", "Close"]] *= 20
    elif name == "switch":
        dates = base
        base_frames(dates, lambda n, length: [10 + i * (.02 if n < 2 else -.01) for i in range(length)])
        for symbol in SYMBOLS[:2]:
            frames[symbol].loc["2024-01-05", ["Open", "High", "Low", "Close"]] = [1, 2, .5, 1]
        for symbol in SYMBOLS[2:4]:
            frames[symbol].loc["2024-01-05", ["Open", "High", "Low", "Close"]] = [40, 41, 39, 40]
    elif name == "future":
        dates = base
        base_frames(dates, lambda n, length: [10 + i * (.02 if n < 2 else -.01) for i in range(length)])
        for frame in frames.values():
            frame.loc["2024-01-03":, ["Open", "High", "Low", "Close"]] *= 7777
    elif name == "missing":
        dates = base
        base_frames(dates, lambda n, length: [10 + i * (.02 if n < 2 else -.01) for i in range(length)])
        frames[SYMBOLS[0]] = frames[SYMBOLS[0]].drop(pd.Timestamp("2023-12-29"))
    elif name == "short":
        dates = short
        values = [100 - i * .1 for i in range(len(dates))]
        for symbol in SYMBOLS:
            frames[symbol] = pd.DataFrame({
                "Open": values, "High": [x + 1 for x in values],
                "Low": [x - 1 for x in values], "Close": values, "Volume": 1000.0,
            }, index=dates)
    else:
        raise ValueError(f"unknown fixture recipe {name}")
    for symbol in frames:
        frames[symbol].attrs.update(adjust=adjust.get(symbol, "hfq"), source=source)
    return dates, frames


def decode_cash(value):
    if value is None:
        return None
    if isinstance(value, dict):
        if value.get("$nan"):
            return float("nan")
        if value.get("$inf"):
            return float("inf")
    return value


def error_dict(exc):
    return {"class": type(exc).__name__, "message": str(exc)}


def call_outcome(function):
    try:
        return {"kind": "value", "value": function()}
    except Exception as exc:  # noqa: BLE001 - mirrors the differential error convention
        return {"kind": "error", "error": error_dict(exc)}


def run_python_scenario(scenario, calendars, home):
    name = scenario["name"]
    lines = []
    for index, step in enumerate(scenario["steps"]):
        op = step["op"]
        line = {"scenario": name, "op": index, "kind": op, "home": str(home)}
        if op == "create":
            provider_name = step.get("provider")
            source = {"akshare": "AKShare/fund_etf_hist_em",
                      "tencent": "Tencent Finance/web.ifzq.gtimg.cn/hfqday"}.get(
                          provider_name, "synthetic fixture")
            fixture_calendar, frames = build_fixture(step.get("fixture", "base"), source, calendars)
            calls, calendar_calls = [], [0]

            def get_history(symbol, start, end, adjust="hfq", _frames=frames, _calls=calls, _err=step.get("history_error")):
                _calls.append({"source": "akshare", "symbol": symbol, "start": start, "end": end, "adjust": adjust})
                if _err == symbol:
                    raise RuntimeError(step.get("history_error_message", "Future 999999"))
                return _frames[symbol].loc[start:end]

            def get_tencent_history(symbol, start, end, adjust="hfq", _frames=frames, _calls=calls, _err=step.get("history_error")):
                _calls.append({"source": "tencent", "symbol": symbol, "start": start, "end": end, "adjust": adjust})
                if _err == symbol:
                    raise RuntimeError(step.get("history_error_message", "Future 999999"))
                return _frames[symbol].loc[start:end]

            def get_calendar(_calendar=fixture_calendar, _count=calendar_calls):
                _count[0] += 1
                return _calendar

            with ExitStack() as stack:
                if step.get("today"):
                    stack.enter_context(patch("qagent.paper._today", return_value=date.fromisoformat(step["today"])))
                stack.enter_context(patch("qagent.paper.uuid.uuid4",
                                          return_value=SimpleNamespace(hex=step.get("session_id", ""))))
                injected = provider_name is None
                kwargs = {}
                if injected:
                    kwargs["histories"] = frames
                else:
                    kwargs["history_source"] = provider_name
                    stack.enter_context(patch("qagent.paper.get_calendar", side_effect=get_calendar))
                    if provider_name == "tencent":
                        stack.enter_context(patch("qagent.paper_data.get_tencent_history", side_effect=get_tencent_history))
                    else:
                        stack.enter_context(patch("qagent.paper.get_history", side_effect=get_history))
                if "calendar" in step:
                    kwargs["calendar"] = fixture_calendar
                elif injected:
                    kwargs["calendar"] = fixture_calendar

                def create(_home=home, _step=step, _kwargs=kwargs):
                    initial = decode_cash(_step["initial_cash"]) if "initial_cash" in _step else 100000
                    return paper.create_session(
                        _home, _step["start"], _step["end"],
                        initial, **_kwargs)

                result = call_outcome(create)
            if provider_name is not None:
                line["provider_calls"] = calls
                line["calendar_calls"] = calendar_calls[0]
            line["result"] = result
        elif op == "status":
            line["result"] = call_outcome(lambda: paper.status_session(home, step.get("session_id")))
        elif op == "list":
            line["result"] = call_outcome(lambda: paper.list_sessions(home))
        elif op == "step":
            session_id = step.get("session_id")
            action = step.get("action", "invalid")
            summary = step["summary"] if "summary" in step else ""
            case_ids = step.get("case_ids")
            expected = step.get("expected_as_of")
            audit = step.get("audit_context")
            with ExitStack() as stack:
                if step.get("fail_execute"):
                    stack.enter_context(patch("qagent.paper._execute",
                                              side_effect=RuntimeError("Future price FUTURE_SECRET_4872 on 2024-01-05")))

                def do_step():
                    return paper.step_session(home, session_id, action, summary, case_ids,
                                              audit_context=audit, expected_as_of=expected)

                line["result"] = call_outcome(do_step)
        elif op == "trajectory":
            limit = step.get("limit", 20)
            line["result"] = call_outcome(lambda: paper.get_trajectory(home, step.get("session_id"), limit=limit))
        elif op == "state":
            path = home / "paper" / (step.get("session_id") + ".json")
            try:
                text = path.read_text(encoding="utf-8")
                line["text"] = text
            except Exception as exc:  # noqa: BLE001
                line["result"] = {"kind": "error", "error": error_dict(exc)}
        elif op == "files":
            names = []
            folder = home / "paper"
            if folder.exists():
                for root, _dirs, files in os.walk(folder):
                    for filename in files:
                        path = Path(root) / filename
                        names.append(path.relative_to(home).as_posix())
            names.sort()
            line["names"] = names
        elif op == "read":
            path = home / step.get("path", "")
            try:
                line["text"] = path.read_text(encoding="utf-8")
            except Exception as exc:  # noqa: BLE001
                line["result"] = {"kind": "error", "error": error_dict(exc)}
        elif op == "tamper":
            path = home / "paper" / (step.get("session_id") + ".json")
            data = json.loads(path.read_text(encoding="utf-8"))
            data["snapshot"]["prices"][paper.SYMBOLS[0]][-1][0] = 999999
            path.write_text(json.dumps(data), encoding="utf-8")
            line["ok"] = True
        elif op == "runner":
            session_id = step.get("session_id")
            steps = step.get("steps", 1)
            statuses = list(step.get("statuses", []))
            repeat_last = step.get("repeat_last", False)
            replies = list(step.get("replies", []))
            calls, status_calls, reply_cursor = [], [0], [0]

            def fake_status(_home, _session_id, _statuses=statuses, _repeat=repeat_last, _count=status_calls):
                _count[0] += 1
                if _count[0] > len(_statuses):
                    if _repeat and _statuses:
                        return _statuses[-1]
                    raise StopIteration()
                return _statuses[_count[0] - 1]

            def fake_research(question, store, **kwargs):
                calls.append({"question": question, "paper_session_id": kwargs.get("paper_session_id"),
                              "home": str(store.home)})
                if reply_cursor[0] >= len(replies):
                    raise StopIteration()
                reply = replies[reply_cursor[0]]
                reply_cursor[0] += 1
                return reply

            with patch("qagent.paper_runner.status_session", side_effect=fake_status), \
                    patch("qagent.agent.run_research", side_effect=fake_research):
                result = call_outcome(lambda: paper_runner.run_session(
                    SimpleNamespace(home=home), session_id, steps=steps))
            line["result"] = result
            line["calls"] = calls
            line["status_calls"] = status_calls[0]
        else:
            raise ValueError(f"unknown op {op}")
        lines.append(line)
    return lines


def run_rust(workdir, rust_bin, fixtures=FIXTURES):
    proc = subprocess.run(
        [str(rust_bin), str(fixtures), str(workdir)],
        cwd=str(ROOT), capture_output=True, text=True, encoding="utf-8", check=False)
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr)
        raise SystemExit(f"paper-driver exited {proc.returncode}")
    return [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]


def normalize(value, home_text, escaped_home):
    if isinstance(value, str):
        return value.replace(home_text, "<HOME>").replace(escaped_home, "<HOME>")
    if isinstance(value, list):
        return [normalize(item, home_text, escaped_home) for item in value]
    if isinstance(value, dict):
        return {key: normalize(item, home_text, escaped_home) for key, item in value.items()}
    return value


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False)


def assertions(python_lines):
    """Mirror the key `tests/test_paper.py` / `test_paper_runner.py` invariants on the Python
    replay so the scenario list is not just a smoke test."""
    by_scenario = {}
    for line in python_lines:
        by_scenario.setdefault(line["scenario"], []).append(line)
    checked = 0

    def check(condition, label):
        nonlocal checked
        checked += 1
        if not condition:
            raise AssertionError("assertion failed: " + label)

    # core_flow
    created = by_scenario["core_flow"][0]["result"]["value"]
    check(created["observation"]["as_of"] == "2023-12-29", "core as_of")
    check(created["observation"]["program_target"]["action"] == "rebalance", "core target action")
    check(created["account"]["cash"] == 100000, "core cash")
    check(created["training_cutoff"] == "2024-01-01", "core cutoff")
    check(created["source"] == "injected historical fixture", "core source")
    first_step = by_scenario["core_flow"][3]["result"]["value"]
    row = first_step["last_step"]
    check(row["execution_date"] == "2024-01-01", "core execution date")
    check(first_step["observation"]["as_of"] == "2024-01-01", "core second as_of")
    check([o["side"] for o in row["fills"]] == ["buy", "buy"], "core fills")
    check(abs(row["fees"] - sum(o["quantity"] * o["price"] * .0005 for o in row["fills"])) < 1e-12, "core fees")
    check(abs(first_step["account"]["equity"] - (100000 - row["fees"])) < 1e-6, "core equity")
    check(row["case_ids"] == ["HIST-001"], "core case ids")
    second = by_scenario["core_flow"][4]["result"]["value"]
    check(second["last_step"]["outcome"] == "no_rebalance" and not second["last_step"]["fills"], "core no rebalance")
    # visibility
    vis = by_scenario["visibility"]
    a = vis[0]["result"]["value"]
    b = vis[1]["result"]["value"]
    check(a["observation"] == b["observation"], "visibility observation equality")
    check("2024-01-03" not in compact(a) and "prices" not in a and "snapshot" not in a, "visibility hidden future")
    check("2024-01-03" not in compact(vis[2]["result"]["value"]), "visibility status")
    check("2024-01-03" not in compact(vis[8]["result"]["value"]), "visibility trajectory")
    check(vis[4]["result"]["value"]["account"] == vis[5]["result"]["value"]["account"], "visibility account equality")
    check(vis[4]["result"]["value"]["last_step"] == vis[5]["result"]["value"]["last_step"], "visibility last_step equality")
    check(all(r["date"] <= "2024-01-01" for r in vis[4]["result"]["value"]["observation"]["bars"]), "visibility bars")
    # gap
    gap = by_scenario["gap_partial_fill"]
    step = gap[1]["result"]["value"]
    check(step["last_step"]["partial_or_unfilled"] is True, "gap partial")
    check(step["account"]["cash"] >= 0, "gap cash")
    check(abs(step["account"]["equity"] - 100000 / 1.0005) < 1e-7, "gap equity")
    check(sum(step["account"]["positions"].values()) < sum(step["last_step"]["target_quantities"].values()), "gap unfilled")
    # sell before buy
    switch = by_scenario["sell_before_buy"]
    before = switch[6]["result"]["value"]
    final = switch[7]["result"]["value"]
    sides = [o["side"] for o in final["last_step"]["fills"]]
    check(sides == ["sell", "sell", "buy", "buy"], "switch sides")
    check(abs(final["last_step"]["target_quantities"][paper.SYMBOLS[2]] - .495 * before["account"]["equity"] / 40) < 1e-6, "switch target")
    check(final["account"]["cash"] >= 0 and all(q >= 0 for q in final["account"]["positions"].values()), "switch constraints")
    # short week
    short = by_scenario["short_week_negative"]
    created = short[0]["result"]["value"]
    check(created["observation"]["program_target"]["signal_date"] == "2023-12-28", "short signal")
    check(sum(created["observation"]["program_target"]["target_weights"].values()) == 0, "short weights")
    result = short[2]["result"]["value"]
    check(result["last_step"]["outcome"] == "executed" and result["last_step"]["fills"] == [], "short executed")
    check(result["account"]["cash"] == 100000, "short cash")
    # hold/reject/completion
    hold = by_scenario["hold_reject_completion"]
    check(hold[1]["result"]["value"]["last_step"]["outcome"] == "rejected", "hold rejected")
    check("weights" not in hold[1]["result"]["value"]["last_step"]["action"], "hold action hides dict")
    completed = hold[4]["result"]["value"]
    check(completed["status"] == "completed" and completed["account"]["cash"] == 100000, "hold completed")
    check(completed == hold[3]["result"]["value"] and hold[5]["result"]["value"]["last_step"]["outcome"] == "rejected_completed", "hold rejected completed")
    check(len(hold[6]["result"]["value"]["items"]) == 4, "hold trajectory")
    check(hold[7]["result"]["value"][0]["status"] == "completed", "hold list")
    check(not any(n.endswith(".tmp") for n in hold[8]["names"]), "hold no temp files")
    # validation
    validation = by_scenario["validation"]
    for idx in (1, 2, 3, 4, 5, 6, 7):
        check(validation[idx]["result"]["value"]["last_step"]["outcome"] == "rejected", f"validation rejected {idx}")
        check(validation[idx]["result"]["value"]["completed_steps"] == 0, f"validation no advance {idx}")
    # failed step
    failed = by_scenario["failed_step"]
    result = failed[1]["result"]["value"]
    check(result["completed_steps"] == 0 and result["last_step"]["outcome"] == "failed", "failed outcome")
    check(result["account"] == failed[0]["result"]["value"]["account"], "failed account unchanged")
    dumped = compact(result)
    check("FUTURE_SECRET_4872" not in dumped and "2024-01-05" not in dumped, "failed hidden future")
    check("revealed_bars" not in result["last_step"], "failed no bars")
    check(len(failed[3]["result"]["value"]["items"]) == 1, "failed trajectory")
    # stale
    stale = by_scenario["stale_observation"]
    check(stale[1]["result"]["value"]["completed_steps"] == 1, "stale first step")
    check(stale[3]["result"]["kind"] == "error" and "changed after observation" in stale[3]["result"]["error"]["message"], "stale error")
    check(stale[4]["result"]["value"]["completed_steps"] == 1, "stale no advance")
    check(stale[4]["result"]["value"]["account"] == stale[2]["result"]["value"]["account"], "stale account")
    check(stale[5]["result"]["value"]["items"][-1]["outcome"] == "rejected_stale", "stale row")
    # audit
    audit = by_scenario["audit_context"]
    check(audit[1]["result"]["value"]["last_step"]["generation"]["run_id"] == "run-1", "audit generation")
    for idx in (2, 3, 4, 5, 9, 10):
        check(audit[idx]["result"]["kind"] == "error" and audit[idx]["result"]["error"]["message"] == "Invalid trusted paper audit context", f"audit invalid {idx}")
    for idx in (6, 7, 8):
        check(audit[idx]["result"]["kind"] == "error" and audit[idx]["result"]["error"]["message"] == "Invalid trusted paper prompt version", f"audit prompt version {idx}")
    check(audit[11]["result"]["kind"] == "error" and "Invalid trusted paper observation date" in audit[11]["result"]["error"]["message"], "audit expected date precedence")
    check(audit[12]["result"]["value"]["last_step"]["generation"]["prompt_version"] == 1, "audit second")
    # invalid create
    inv = by_scenario["invalid"]
    for idx in (2, 3, 4, 5, 6):
        check(inv[idx]["result"]["kind"] == "error" and "ID" in inv[idx]["result"]["error"]["message"], f"invalid id {idx}")
    for idx in range(8, 22):
        check(inv[idx]["result"]["kind"] == "error", f"invalid create {idx}")
    check(inv[22]["result"]["kind"] == "value", "invalid create success")
    tampered = inv[24]
    check(tampered["result"]["kind"] == "error" and tampered["result"]["error"]["message"] == "Paper session unavailable or invalid", "tamper")
    check(inv[25]["result"]["value"] == [], "tamper list")
    # create errors
    ce = by_scenario["create_errors"]
    check("history unavailable" in ce[0]["result"]["error"]["message"], "missing history")
    check("history unavailable" in ce[1]["result"]["error"]["message"], "qfq")
    check("fixed ten ETF universe" in ce[2]["result"]["error"]["message"], "extra symbols")
    check("warmup" in ce[3]["result"]["error"]["message"], "warmup")
    check("60-session" in ce[4]["result"]["error"]["message"], "60 warmup")
    check("calendar" in ce[5]["result"]["error"]["message"], "calendar range")
    check(ce[6]["result"]["kind"] == "value" and ce[6]["result"]["value"]["planned_steps"] == 5, "short fixture with short calendar")
    # provider
    prov = by_scenario["provider_akshare"]
    created = prov[0]["result"]["value"]
    check(created["planned_steps"] == 2, "provider planned steps")
    check(len(prov[0]["provider_calls"]) == 10 and prov[0]["calendar_calls"] == 1, "provider calls")
    check(all(c["end"] == "2024-01-02" and c["adjust"] == "hfq" and c["source"] == "akshare" for c in prov[0]["provider_calls"]), "provider call args")
    check("AKShare" in created["source"], "provider source")
    check("159915" in prov[3]["result"]["error"]["message"], "provider history error")
    tencent = prov[5]["result"]["value"]
    check("Tencent" in tencent["source"] and "AKShare/tool_trade_date_hist_sina" in tencent["source"], "tencent source")
    check(all(c["source"] == "tencent" for c in prov[5]["provider_calls"]), "tencent calls")
    check("510300" in prov[8]["result"]["error"]["message"], "tencent error")
    # runner
    runner = by_scenario["runner"]
    check(runner[0]["result"]["value"]["generated_steps"] == 0 and runner[0]["result"]["value"]["status"] == "partial", "runner no advance")
    check(len(runner[0]["calls"]) == 1 and runner[0]["calls"][0]["paper_session_id"] == "s1", "runner call")
    check(runner[1]["result"]["value"]["generated_steps"] == 1 and len(runner[1]["calls"]) == 1, "runner incomplete")
    check(runner[2]["result"]["value"]["generated_steps"] == 0 and runner[2]["calls"] == [], "runner completed no model")
    check(runner[3]["result"]["value"]["generated_steps"] == 0, "runner other run")
    check(runner[4]["result"]["value"]["generated_steps"] == 1 and len(runner[4]["calls"]) == 2, "runner advance then stall")
    for idx in (5, 6, 7, 8):
        check(runner[idx]["result"]["kind"] == "error" and "steps" in runner[idx]["result"]["error"]["message"] and runner[idx]["calls"] == [] and runner[idx]["status_calls"] == 0, f"runner invalid steps {idx}")
    check(runner[9]["result"]["value"]["generated_steps"] == 1 and runner[9]["result"]["value"]["status"] == "completed", "runner missing before observation")
    return checked


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--write-golden", action="store_true")
    parser.add_argument("--rust-bin", default=str(RUST_BIN))
    parser.add_argument("--fixtures", default=str(FIXTURES))
    args = parser.parse_args()
    fixtures_path = Path(args.fixtures)
    fixture = json.loads(fixtures_path.read_text(encoding="utf-8"))
    calendars = fixture["calendars"]
    rust_bin = Path(args.rust_bin)
    if not rust_bin.exists():
        raise SystemExit(f"missing Rust driver {rust_bin}; build with `cargo build --bin paper-driver`")

    with tempfile.TemporaryDirectory() as py_base, tempfile.TemporaryDirectory() as rust_base:
        py_lines = []
        for scenario in fixture["scenarios"]:
            home = Path(py_base).resolve() / scenario["name"]
            home.mkdir(parents=True, exist_ok=True)
            py_lines.extend(run_python_scenario(scenario, calendars, home))
        rust_raw = run_rust(Path(rust_base).resolve(), rust_bin, fixtures_path)
        rust_lines = []
        for line in rust_raw:
            home = line["home"]
            rust_lines.append(normalize(line, home, json.dumps(home)[1:-1]))
        py_normalized = []
        for line in py_lines:
            home = line["home"]
            py_normalized.append(normalize(line, home, json.dumps(home)[1:-1]))

    checked = assertions(py_lines)
    rust_text = [compact(line) for line in rust_lines]
    py_text = [compact(line) for line in py_normalized]
    mismatches = 0
    for index, (left, right) in enumerate(zip(py_text, rust_text)):
        if left != right:
            mismatches += 1
            if mismatches <= 5:
                print(f"--- mismatch line {index} ---")
                print("python:", left[:1200])
                print("rust  :", right[:1200])
    if len(py_text) != len(rust_text):
        mismatches += abs(len(py_text) - len(rust_text))
        print(f"line count differs: python={len(py_text)} rust={len(rust_text)}")
    golden = "\n".join(py_text) + "\n"
    GOLDEN.parent.mkdir(parents=True, exist_ok=True)
    if args.write_golden:
        GOLDEN.write_text(golden, encoding="utf-8", newline="\n")
    golden_exists = GOLDEN.exists()
    golden_matches = golden_exists and GOLDEN.read_text(encoding="utf-8").replace("\r\n", "\n") == golden
    print(
        f"scenarios={len(fixture['scenarios'])} lines={len(py_text)} "
        f"python==rust: {len(py_text) - mismatches}/{len(py_text)} "
        f"mismatches={mismatches} assertions_checked={checked} "
        f"golden_bytes={len(golden.encode('utf-8'))} golden_matches={golden_matches} "
        f"rust_bin={rust_bin}"
    )
    if mismatches or not golden_matches:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
