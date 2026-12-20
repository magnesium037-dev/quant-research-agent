#!/usr/bin/env python3
"""Python <-> Rust differential harness for `src/qagent/backtest.py` vs `rust/qagent-backtest`.

Reads `tests/fixtures/cases.json`, runs every case through the original `qagent.backtest`
(with `get_calendar`/`get_history` patched to offline synthetic providers and `datetime.now`
injected; `Store` is a real SQLite store in a temporary directory) and through the Rust
`backtest-driver`, then compares the complete compact Python-JSON output byte for byte:
simulate summaries/details (including NaN tokens and field order), run_backtest result/
failure/experiment/snapshot/call-log structures, snapshot ids for both hash paths, split
indices, error class and message text.

Offline only: no network, no model calls, no changes to the original source.

Usage (from the repo root):
  .venv/Scripts/python.exe rust/qagent-backtest/tests/differential.py
  .venv/Scripts/python.exe rust/qagent-backtest/tests/differential.py --write-golden
  .venv/Scripts/python.exe rust/qagent-backtest/tests/differential.py --rust-bin path/to/backtest-driver.exe
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from datetime import date, datetime, timedelta, timezone
from pathlib import Path
from unittest.mock import patch

import pandas as pd

HERE = Path(__file__).resolve().parent
CRATE = HERE.parent
REPO = CRATE.parent.parent
sys.path.insert(0, str(REPO / "src"))

from qagent import backtest as bt  # noqa: E402
from qagent.store import Store  # noqa: E402

FIXTURES = HERE / "fixtures" / "cases.json"
GOLDEN = HERE / "golden" / "expected.jsonl"
TZ8 = timezone(timedelta(hours=8))
TAGS = {"NaN": float("nan"), "Infinity": float("inf"), "-Infinity": float("-inf")}


def decode_num(value):
    if isinstance(value, str) and value in TAGS:
        return TAGS[value]
    return value


def decode_tagged(value):
    if isinstance(value, str) and value in TAGS:
        return TAGS[value]
    if isinstance(value, list):
        return [decode_tagged(item) for item in value]
    if isinstance(value, dict):
        return {key: decode_tagged(item) for key, item in value.items()}
    return value


def decode_matrix(values):
    return [[decode_num(cell) for cell in row] for row in values]


def parse_ts(text):
    return pd.NaT if text == "NaT" else pd.Timestamp(text)


def make_exc(spec):
    cls = {
        "ValueError": ValueError,
        "TimeoutError": TimeoutError,
        "ArithmeticError": ArithmeticError,
        "OverflowError": OverflowError,
        "ZeroDivisionError": ZeroDivisionError,
        "KeyError": KeyError,
        "IndexError": IndexError,
    }.get(spec["class"], ValueError)
    return cls(spec["message"])


def frame_from_spec(spec):
    dates = pd.DatetimeIndex([pd.Timestamp(d) for d in spec["dates"]])
    return pd.DataFrame(decode_matrix(spec["values"]), index=dates, columns=spec["columns"])


def build_datetime_index(values):
    return pd.DatetimeIndex([parse_ts(v) for v in values])


def build_calendar(spec):
    if "error" in spec:
        raise make_exc(spec["error"])
    if spec["kind"] == "not_datetime_index":
        return list(spec["values"])
    return build_datetime_index(spec["values"])


def build_history(spec):
    if "error" in spec:
        raise make_exc(spec["error"])
    values = decode_matrix(spec["values"])
    columns = spec.get("columns", ["Open", "High", "Low", "Close", "Volume"])
    index_spec = spec["index"]
    if index_spec["kind"] == "not_datetime_index":
        index = pd.RangeIndex(len(values))
    else:
        index = build_datetime_index(index_spec["values"])
    frame = pd.DataFrame(values, index=index, columns=columns)
    frame.attrs = decode_tagged(spec.get("attrs", {}))
    return frame


def make_fake_datetime(now_text):
    fixed = datetime.fromisoformat(now_text)

    class FakeDateTime(datetime):
        @classmethod
        def now(cls, tz=None):
            if tz is None:
                return fixed.replace(tzinfo=None)
            return fixed.astimezone(tz)

    return FakeDateTime


def experiment_sort_key(experiment):
    def text(key):
        value = experiment.get(key)
        return value if isinstance(value, str) else ""

    def canonical(key):
        return json.dumps(experiment.get(key), ensure_ascii=False, sort_keys=True, separators=(",", ":"))

    return (
        text("status"),
        "1" if experiment.get("holdout_previously_viewed") else "0",
        text("snapshot_id"),
        text("holdout_start"),
        text("holdout_end"),
        canonical("params"),
        canonical("result"),
    )


def run_simulate_case(case):
    close = frame_from_spec(case["close"])
    opening = frame_from_spec(case["opening"])
    targets = frame_from_spec(case["targets"])
    initial_cash = decode_num(case["initial_cash"])
    fee = decode_num(case["fee"])
    try:
        summary, details = bt.simulate(close, opening, targets, initial_cash, fee)
        result, error = {"summary": summary, "details": details}, None
    except Exception as exc:  # noqa: BLE001 - the original's exception is the expected output
        result, error = None, {"class": type(exc).__name__, "message": str(exc)}
    return {"name": case["name"], "kind": "simulate", "result": result, "error": error}


def run_split_case(case):
    splits = [{"n": n, "split": int(n * 0.7)} for n in case["ns"]]
    return {"name": case["name"], "kind": "split", "splits": splits}


def run_run_case(case):
    provider = case["provider"]
    calls = []
    fake_datetime = make_fake_datetime(case["now"])
    store_enabled = bool(case.get("store"))

    def fake_calendar():
        calls.append({"api": "get_calendar"})
        return build_calendar(provider["calendar"])

    def fake_history(symbol, start, end, adjust):
        calls.append({"api": "get_history", "symbol": symbol, "start": start, "end": end, "adjust": adjust})
        return build_history(provider["histories"][symbol])

    store = None
    run_id = None
    run_results = []
    if store_enabled:
        tmp = tempfile.TemporaryDirectory()
        store = Store(Path(tmp.name))
        run_id = store.create_run("test")
    try:
        with patch("qagent.backtest.get_calendar", side_effect=fake_calendar), \
                patch("qagent.backtest.get_history", side_effect=fake_history), \
                patch("qagent.backtest.datetime", fake_datetime):
            for override in case.get("runs", [{}]):
                args = {key: case[key] for key in
                        ("symbols", "start", "end", "lookback", "top_k", "rebalance", "initial_cash")
                        if key in case}
                args.update(override)
                args["initial_cash"] = decode_num(args["initial_cash"])
                try:
                    if store_enabled:
                        result = bt.run_backtest(**args, store=store, run_id=run_id)
                    else:
                        result = bt.run_backtest(**args)
                    run_results.append({"result": result, "error": None})
                except Exception as exc:  # noqa: BLE001 - error class+text is the expected output
                    run_results.append({"result": None, "error": {"class": type(exc).__name__, "message": str(exc)}})
            experiments = []
            snapshots = []
            if store_enabled:
                for experiment in store.get_run(run_id)["experiments"]:
                    experiments.append({
                        "status": experiment["status"],
                        "snapshot_id": experiment["snapshot_id"],
                        "holdout_start": experiment["holdout_start"],
                        "holdout_end": experiment["holdout_end"],
                        "holdout_previously_viewed": experiment["holdout_previously_viewed"],
                        "params": experiment["params"],
                        "result": experiment["result"],
                    })
                snapshots = sorted(row[0] for row in store.connection.execute("SELECT id FROM snapshots").fetchall())
    finally:
        if store is not None:
            store.close()
            tmp.cleanup()
    experiments.sort(key=experiment_sort_key)
    return {"name": case["name"], "kind": "run", "runs": run_results,
            "experiments": experiments, "store_snapshots": snapshots, "calls": calls}


def execute_case(case):
    kind = case["kind"]
    if kind == "simulate":
        return run_simulate_case(case)
    if kind == "split":
        return run_split_case(case)
    if kind == "run":
        return run_run_case(case)
    raise ValueError(f"unknown case kind {kind}")


def python_lines(cases):
    return [json.dumps(execute_case(case), ensure_ascii=False, separators=(",", ":")) for case in cases]


def rust_lines(cases_text, rust_bin):
    proc = subprocess.run([str(rust_bin)], input=cases_text.encode("utf-8"),
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if proc.returncode != 0:
        raise SystemExit(f"rust driver failed ({proc.returncode}):\n{proc.stderr.decode('utf-8', 'replace')}")
    return proc.stdout.decode("utf-8").splitlines()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--write-golden", action="store_true")
    parser.add_argument("--rust-bin", default=str(CRATE / "target" / "debug" / "backtest-driver.exe"))
    parser.add_argument("--skip-rust", action="store_true")
    args = parser.parse_args()

    cases_text = FIXTURES.read_text(encoding="utf-8")
    cases = json.loads(cases_text)["cases"]
    expected = python_lines(cases)

    if args.write_golden or not GOLDEN.exists():
        GOLDEN.parent.mkdir(parents=True, exist_ok=True)
        GOLDEN.write_text("\n".join(expected) + "\n", encoding="utf-8")

    golden_lines = GOLDEN.read_text(encoding="utf-8").splitlines()
    stale = sum(1 for a, b in zip(expected, golden_lines) if a != b) + abs(len(expected) - len(golden_lines))

    mismatches = 0
    if not args.skip_rust:
        actual = rust_lines(cases_text, args.rust_bin)
        if len(actual) != len(expected):
            print(f"line count mismatch: rust={len(actual)} python={len(expected)}")
            mismatches = abs(len(actual) - len(expected))
        for index, (want, got) in enumerate(zip(expected, actual)):
            if want != got:
                mismatches += 1
                if mismatches <= 5:
                    print(f"case {index} {cases[index]['name']}:\n  python: {want}\n  rust:   {got}")

    error_results = sum(1 for line in expected if ('"error":{"class"' in line and ('"result":null' in line or '"kind":"run"' in line)))
    print(f"cases={len(expected)} mismatches={mismatches} golden_stale={stale} "
          f"golden_lines={len(golden_lines)} golden_bytes={GOLDEN.stat().st_size} "
          f"lines_with_error={error_results}")
    kinds = {}
    for case in cases:
        kinds[case["kind"]] = kinds.get(case["kind"], 0) + 1
    print(f"kinds={kinds}")
    if stale or mismatches:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
