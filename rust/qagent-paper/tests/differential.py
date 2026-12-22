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
import hashlib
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
    elif name == "tie":
        dates = base
        ties = [971153242725972.25, 96522918098731.12, 1015760201120241.2,
                171271563862778.12, 1722935127840000.2]
        for number, symbol in enumerate(SYMBOLS):
            value = ties[number] if number < len(ties) else 10 + number * 0.1
            frames[symbol] = pd.DataFrame({
                "Open": [value] * len(dates), "High": [value] * len(dates),
                "Low": [value] * len(dates), "Close": [value] * len(dates),
                "Volume": [1000.0] * len(dates),
            }, index=dates)
    elif name == "extreme":
        dates = base
        base_frames(dates, lambda n, length: [10 + i * (.02 if n < 2 else -.01) for i in range(length)])
        for frame in frames.values():
            frame.loc["2024-01-02":, ["Open", "High", "Low", "Close"]] = 1e308
            frame.loc["2024-01-02":, "Volume"] = 1000.0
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
        elif op == "rename_state":
            session_id = step.get("session_id")
            path = home / "paper" / (session_id + ".json")
            if os.name == "nt":
                path.rename(path.with_suffix(".JSON"))
            line["ok"] = True
        elif op == "backup_state":
            session_id = step.get("session_id")
            shutil.copyfile(home / "paper" / (session_id + ".json"), home / "state.base")
            line["ok"] = True
        elif op == "restore_state":
            session_id = step.get("session_id")
            shutil.copyfile(home / "state.base", home / "paper" / (session_id + ".json"))
            line["ok"] = True
        elif op == "rehash":
            session_id = step.get("session_id")
            path = home / "paper" / (session_id + ".json")
            data = json.loads(path.read_text(encoding="utf-8"))
            mutate_state(data, step.get("case", ""))
            snapshot = json.dumps(data["snapshot"], ensure_ascii=False, sort_keys=True,
                                  separators=(",", ":"), allow_nan=False).encode("utf-8")
            data["snapshot_id"] = hashlib.sha256(snapshot).hexdigest()
            path.write_text(json.dumps(data, ensure_ascii=False, sort_keys=True,
                                       separators=(",", ":"), allow_nan=False), encoding="utf-8")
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


def mutate_state(state, case):
    """R7 hand-edit contract cases; `paper-driver.rs::mutate_state` applies the same edits."""
    if case in ("row4", "row6"):
        for symbol in SYMBOLS:
            rows = state["snapshot"]["prices"][symbol]
            if case == "row4":
                for row in rows:
                    row.pop()
            else:
                for row in rows:
                    row.append(777)
    elif case == "int_prices":
        for symbol in SYMBOLS:
            for i in range(len(state["snapshot"]["prices"][symbol])):
                state["snapshot"]["prices"][symbol][i] = [12, 13, 11, 12, 1000]
    elif case == "initial_cash_int":
        state["initial_cash"] = 100000
    elif case == "account_cash_int":
        state["account"]["cash"] = 100000
    elif case == "extra_top":
        state["extra_note"] = {"x": [1, 2, 3]}
        state["schema"] = 7
    elif case == "traj_nonobject":
        state["trajectory"] = [1]
    elif case == "traj_extra_key":
        state["trajectory"] = [{"attempt": 1, "step": 1, "advanced": False, "note": "x"}]
    elif case == "version_true":
        state["version"] = True
    elif case == "version_float":
        state["version"] = 1.0
    elif case == "positions_extra":
        state["account"]["positions"]["999999"] = "5"
    elif case == "missing_source":
        state["snapshot"].pop("source", None)
    elif case == "snapshot_extra":
        state["snapshot"]["extra"] = {"a": 1}
    else:
        raise ValueError(f"unknown rehash case {case}")


def run_rust(workdir, rust_bin, fixtures=FIXTURES):
    proc = subprocess.run(
        [str(rust_bin), str(fixtures), str(workdir)],
        cwd=str(ROOT), capture_output=True, text=True, encoding="utf-8", check=False)
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr)
        raise SystemExit(f"paper-driver exited {proc.returncode}")
    # Split on LF only: `json.dumps(ensure_ascii=False)` (like CPython) emits raw U+2028/U+2029,
    # which `str.splitlines()` would treat as line breaks (N1 line-protocol note).
    return [json.loads(line.rstrip("\r")) for line in proc.stdout.split("\n") if line.strip()]


def normalize(value, home_text, escaped_home):
    if isinstance(value, str):
        return value.replace(home_text, "<HOME>").replace(escaped_home, "<HOME>")
    if isinstance(value, list):
        return [normalize(item, home_text, escaped_home) for item in value]
    if isinstance(value, dict):
        return {key: normalize(item, home_text, escaped_home) for key, item in value.items()}
    return value


def compact(value):
    # `allow_nan=True` (CPython default) renders `Infinity`/`NaN` tokens like `Json::dumps`.
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=True)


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
    # R5: truthy non-mapping observation/last_step/generation (and non-dict status) raise the
    # original's AttributeError; the typed reply contract stays out of the differential.
    for idx, (type_name, expected_calls) in [(10, ("NoneType", 1)), (11, ("list", 1)), (12, ("list", 1)), (13, ("list", 1)), (14, ("list", 0))]:
        err = runner[idx]["result"]["error"]
        check(runner[idx]["result"]["kind"] == "error" and err["class"] == "AttributeError" and err["message"] == f"'{type_name}' object has no attribute 'get'", f"runner attribute {idx}: {err}")
        check(len(runner[idx]["calls"]) == expected_calls, f"runner attribute calls {idx}")

    # R1: float repr ties -> state digest / mutual readability (self-consistent Python digest).
    tie = by_scenario["float_repr_tie"]
    tie_state_text = tie[5]["text"]
    tie_state = json.loads(tie_state_text)
    snapshot_bytes = json.dumps(tie_state["snapshot"], ensure_ascii=False, sort_keys=True,
                                separators=(",", ":"), allow_nan=False).encode("utf-8")
    check(hashlib.sha256(snapshot_bytes).hexdigest() == tie_state["snapshot_id"], "tie digest self-check")
    check("971153242725972.2" in tie_state_text, "tie value uses CPython even repr")
    check(tie[2]["result"]["value"]["last_step"]["outcome"] == "executed", "tie step executed")
    check(len(tie[6]["result"]["value"]) == 1, "tie list")

    # R2: non-finite account view -> ValueError before save, state stays at cursor 1.
    ext = by_scenario["extreme_equity_nonfinite"]
    check(ext[1]["result"]["kind"] == "value" and ext[1]["result"]["value"]["account"]["equity"] == 100000.0, "extreme before")
    check(ext[2]["result"]["kind"] == "value" and ext[2]["result"]["value"]["completed_steps"] == 1, "extreme first step")
    check(ext[4]["result"]["kind"] == "error" and ext[4]["result"]["error"]["class"] == "ValueError" and ext[4]["result"]["error"]["message"] == "Out of range float values are not JSON compliant: inf", "extreme error text")
    check(not any(n.endswith(".tmp") for n in ext[5]["names"]), "extreme no temp file")
    ext_state = json.loads(ext[6]["text"])
    check(ext_state["cursor"] == 1 and "Infinity" not in ext[6]["text"], "extreme state unchanged")
    check(ext[7]["result"]["kind"] == "value" and ext[7]["result"]["value"]["completed_steps"] == 1, "extreme status after")
    check(len(ext[8]["result"]["value"]["items"]) == 1, "extreme trajectory")
    check(len(ext[9]["result"]["value"]) == 1, "extreme list")

    # R3: initial_cash string exponent forms.
    cash = by_scenario["initial_cash_string_exponent_forms"]
    cash_states = {}
    for line in cash:
        if line["kind"] == "state":
            state = json.loads(line["text"])
            cash_states[state["session_id"]] = state
    cash_cases = ["1e_2", "1e-2_0", "1e999999999999", "1e-999999999999", "0e999999999999",
                  "1e5", " 100000 ", "1_000", "+100", ".5", "5.", "1__0", "0_0.0_1",
                  "123.4500", "1e9", "1E+9", "1e1000000000"]
    expected_ok = {"1e_2": "1E+2", "1e-2_0": "1E-20", "1e-999999999999": "1E-999999999999",
                   "1e5": "1E+5", "1E+9": "1E+9", "123.4500": "123.4500"}
    for i, case in enumerate(cash_cases):
        sid = format(0x31 + i, "032x")
        if case in expected_ok:
            check(sid in cash_states and cash_states[sid]["initial_cash"] == expected_ok[case], f"cash state {case!r}")
    ok_count = sum(1 for line in cash if line["kind"] == "state")
    check(ok_count == 6, "cash state count")
    # 1e-999999999999 creates and advances with tiny-cash accounting.
    tiny_sid = format(0x31 + 3, "032x")
    tiny_status = [line for line in cash if line["kind"] == "status" and line["result"]["kind"] == "value" and line["result"]["value"]["session_id"] == tiny_sid]
    check(len(tiny_status) == 2 and tiny_status[0]["result"]["value"]["initial_cash"] == 0.0, "tiny cash status")
    tiny_account = tiny_status[1]["result"]["value"]["account"]
    check(tiny_status[1]["result"]["value"]["completed_steps"] == 1
          and tiny_account["cash"] == 0.0 and tiny_account["net_value"] == 0.0
          and tiny_account["total_return"] == -1.0 and tiny_account["max_drawdown"] == 1.0,
          "tiny cash step (subnormal underflow -> 0E-1000038)")
    check(cash[-1]["result"]["value"] and len(cash[-1]["result"]["value"]) == 14, "cash list count")
    cash_errors = [line for line in cash if line["kind"] == "create" and line["result"]["kind"] == "error"]
    check(len(cash_errors) == 3, "cash errors count")

    # R4: ISO week/date edge texts.
    dates = by_scenario["date_iso_week_forms"]
    date_cases = [("2024-W01","2024-01-05"),("2024W01","2024-01-05"),("2024-01-01","2024-W01"),("2026-W01-1","2024-01-05"),("2019-W01-1","2024-01-05"),("2025-W01-1","2024-01-05"),("2024-W01-9","2024-01-05"),("9999-W52-7","9999-12-31"),("9999-W52-1","9999-12-31"),("2024-W53-1","2024-01-05"),("2020-W53-1","2024-01-05"),("2024-1-1","2024-01-05"),("2024-13-01","2024-01-05"),("2024-00-01","2024-01-05"),("2024-02-30","2024-01-05"),("2024-001","2024-01-05"),("2024-01-01T00:00:00","2024-01-05"),(" 2024-01-01","2024-01-05"),("2024W1","2024-01-05"),("2024011","2024-01-05"),("0001-01-01","2024-01-05"),("0001-01-01","0001-01-02"),("9999-12-31","9999-12-31"),("2024-01-05","2024-01-01"),("2024-01-01","2024-01-01")]
    for i, (start, _end) in enumerate(date_cases):
        result = dates[i]["result"]
        if start in ("2024-W01","2024W01","2024-01-01") and _end in ("2024-01-05","2024-W01"):
            pass
        if start in ("2024-W01", "2024W01", "2026-W01-1", "2019-W01-1", "2025-W01-1", "9999-W52-1", "2020-W53-1") or _end == "2024-W01":
            check(result["kind"] == "error" and result["error"]["message"] == "Dates must use YYYY-MM-DD", f"date week format {start}")
        elif start == "9999-W52-7":
            check(result["kind"] == "error" and result["error"]["message"] == "year 10000 is out of range", "date year 10000")
        elif start in ("2024-W01-9", "2024-W53-1", "2024-1-1", "2024-001", "2024-01-01T00:00:00", " 2024-01-01", "2024W1", "2024011"):
            check(result["kind"] == "error" and result["error"]["message"].startswith("Invalid isoformat string"), f"date invalid {start!r}/{_end!r}: {result}")
        elif start == "2024-13-01":
            check(result["kind"] == "error" and result["error"]["message"] == "month must be in 1..12", "date month")
        elif start in ("2024-00-01", "2024-02-30"):
            check(result["kind"] == "error" and (result["error"]["message"] == "month must be in 1..12" or result["error"]["message"] == "day is out of range for month"), f"date month/day {start}")
        elif start == "0001-01-01" and _end == "2024-01-05":
            check(result["kind"] == "error" and result["error"]["message"] == "Paper date range must be ordered and at most six years", "date six years")
        elif start == "0001-01-01":
            check(result["kind"] == "error" and "calendar" in result["error"]["message"], "date year 1 calendar")
        elif start == "9999-12-31":
            check(result["kind"] == "error" and "today is excluded" in result["error"]["message"], "date year 9999 today")
        elif start == "2024-01-05":
            check(result["kind"] == "error" and "ordered" in result["error"]["message"], "date reversed")
        elif start == "2024-01-01" and _end == "2024-01-01":
            check(result["kind"] == "value", "date exact day")

    # R6: Windows glob matches `<id>.JSON` (POSIX leaves the lowercase file).
    upper = by_scenario["paper_list_uppercase_extension"]
    check(len(upper[2]["result"]["value"]) == 1 and upper[2]["result"]["value"][0]["session_id"] == "00000000000000000000000000000012", "uppercase list")
    check(upper[3]["result"]["kind"] == "value", "uppercase status")
    check('"session_id":"00000000000000000000000000000012"' in upper[4]["text"], "uppercase state")

    # R7: re-hashed hand-edited state contract.
    rehash = by_scenario["paper_state_rehashed_contract"]
    cases = [("row4", "execute"), ("row6", "execute"), ("int_prices", "execute"),
             ("initial_cash_int", "execute"), ("account_cash_int", "execute"),
             ("extra_top", "hold"), ("traj_nonobject", "hold"), ("traj_extra_key", "execute"),
             ("version_true", "hold"), ("version_float", "execute"),
             ("positions_extra", "hold"), ("positions_extra", "execute"),
             ("missing_source", "hold"), ("snapshot_extra", "execute")]
    states7 = {}
    for k, (case, action) in enumerate(cases):
        base = 2 + 7 * k
        status_before = rehash[base + 2]["result"]
        step_line = rehash[base + 3]
        status_after = rehash[base + 4]["result"]
        state_line = rehash[base + 5]
        if case == "missing_source":
            check(status_before["kind"] == "error" and status_before["error"]["class"] == "KeyError" and status_before["error"]["message"] == "'source'", "r7 missing source status")
            check(step_line["result"]["kind"] == "error" and step_line["result"]["error"]["class"] == "KeyError", "r7 missing source step")
            check(status_after["kind"] == "error" and status_after["error"]["class"] == "KeyError", "r7 missing source after")
        else:
            check(status_before["kind"] == "value", f"r7 status {case}")
            check(step_line["result"]["kind"] == "value", f"r7 step {case}: {step_line['result']}")
            check(status_after["kind"] == "value", f"r7 status after {case}")
        state = json.loads(state_line["text"])
        states7[(case, action)] = state
    check(len(states7[("row4", "execute")]["snapshot"]["prices"][SYMBOLS[0]][0]) == 4, "r7 row4 preserved")
    check(len(states7[("row6", "execute")]["snapshot"]["prices"][SYMBOLS[0]][0]) == 6, "r7 row6 preserved")
    check(states7[("row6", "execute")]["snapshot"]["prices"][SYMBOLS[0]][0][5] == 777, "r7 row6 extra cell")
    check(states7[("int_prices", "execute")]["snapshot"]["prices"][SYMBOLS[0]][0] == [12, 13, 11, 12, 1000], "r7 int prices preserved")
    check(states7[("initial_cash_int", "execute")]["initial_cash"] == 100000, "r7 initial_cash int")
    check(isinstance(states7[("account_cash_int", "execute")]["account"]["cash"], str), "r7 account cash rewritten")
    check(states7[("extra_top", "hold")]["extra_note"] == {"x": [1, 2, 3]} and states7[("extra_top", "hold")]["schema"] == 7, "r7 extra top preserved")
    check(states7[("traj_nonobject", "hold")]["trajectory"][0] == 1 and len(states7[("traj_nonobject", "hold")]["trajectory"]) == 2, "r7 nonobject trajectory")
    check(states7[("traj_extra_key", "execute")]["trajectory"][0]["note"] == "x", "r7 trajectory extra key")
    check(states7[("version_true", "hold")]["version"] is True, "r7 version true")
    check(states7[("version_float", "execute")]["version"] == 1.0 and "1.0" in rehash[2 + 7 * 9 + 5]["text"], "r7 version float")
    check(states7[("positions_extra", "hold")]["account"]["positions"].get("999999") == "5", "r7 positions extra preserved on hold")
    check("999999" not in states7[("positions_extra", "execute")]["account"]["positions"], "r7 positions extra dropped on execute")
    check("source" not in states7[("missing_source", "hold")]["snapshot"], "r7 missing source preserved")
    check(states7[("snapshot_extra", "execute")]["snapshot"]["extra"] == {"a": 1}, "r7 snapshot extra preserved")
    check(not any(n.endswith(".tmp") for n in rehash[-2]["names"]), "r7 no temp files")
    check(len(rehash[-1]["result"]["value"]) == 1, "r7 list")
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
