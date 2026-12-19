#!/usr/bin/env python3
"""Python <-> Rust differential harness for `src/qagent/strategy.py` vs `rust/qagent-core`.

For every case in `tests/fixtures/cases.json` it runs the original `qagent.strategy`
functions and the Rust `strategy-driver` on the same decoded input, then compares the
compact Python-compatible JSON lines byte for byte: return values (dict insertion order,
rank-row field order, Python float text, NaN tokens), error class and exact `str(e)`.

The original Python is imported from `src/` and is never modified. No network is used.

Usage (from the repo):
  .venv/Scripts/python.exe rust/qagent-core/tests/differential.py
  .venv/Scripts/python.exe rust/qagent-core/tests/differential.py --write-golden
  .venv/Scripts/python.exe rust/qagent-core/tests/differential.py --rust-bin path/to/strategy-driver.exe
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from collections import Counter
from pathlib import Path

import pandas as pd

HERE = Path(__file__).resolve().parent
CRATE = HERE.parent
REPO = CRATE.parent.parent
sys.path.insert(0, str(REPO / "src"))

from qagent import strategy  # noqa: E402

FIXTURE = HERE / "fixtures" / "cases.json"
GOLDEN = HERE / "golden" / "expected.jsonl"


def dumps(value) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=True)


def py_float(value):
    if isinstance(value, (bool, int, float)):
        return float(value)
    if isinstance(value, str):
        return float(value)
    raise TypeError(f"unsupported numeric fixture value: {value!r}")


def build_calendar(spec: dict):
    if spec["kind"] == "other":
        return ["2024-01-02"]
    return pd.DatetimeIndex([pd.Timestamp(value) for value in spec["values"]])


def make_frame(index_spec: dict, columns: list[str], raw_values: list[list]):
    rows = [[py_float(value) for value in row] for row in raw_values]
    if index_spec["kind"] == "other":
        return pd.DataFrame(rows, columns=columns) if rows else pd.DataFrame(columns=columns)
    index = pd.DatetimeIndex([pd.Timestamp(value) for value in index_spec["values"]])
    if not rows:
        return pd.DataFrame(columns=columns, index=index)
    return pd.DataFrame(rows, index=index, columns=columns)


def build_frame_input(spec: dict):
    if spec["kind"] == "not_frame":
        return {"Open": [1]}
    return make_frame(spec["index"], spec["columns"], spec["values"])


def build_close(spec: dict):
    return make_frame(
        {"kind": "datetime", "values": spec["index"]}, spec["columns"], spec["values"]
    )


def build_momentum(spec):
    if isinstance(spec, dict):
        return pd.Series({symbol: py_float(score) for symbol, score in spec.items()})
    symbols = [pair[0] for pair in spec]
    values = [py_float(pair[1]) for pair in spec]
    return pd.Series(values, index=symbols)


def fmt_date(value) -> str:
    stamp = pd.Timestamp(value)
    return f"{stamp.year:04d}-{stamp.month:02d}-{stamp.day:02d}"


def fmt_ts(value) -> str:
    stamp = pd.Timestamp(value)
    if (stamp.hour, stamp.minute, stamp.second, stamp.microsecond, stamp.nanosecond) == (0, 0, 0, 0, 0):
        return fmt_date(stamp)
    return (
        f"{stamp.year:04d}-{stamp.month:02d}-{stamp.day:02d} "
        f"{stamp.hour:02d}:{stamp.minute:02d}:{stamp.second:02d}"
    )


def matrix(frame: pd.DataFrame) -> dict:
    return {
        "index": [fmt_ts(value) for value in frame.index],
        "columns": [str(column) for column in frame.columns],
        "values": [[float(cell) for cell in row] for row in frame.to_numpy().tolist()],
    }


def run_python(case: dict) -> dict:
    name, function, args = case["name"], case["fn"], case["args"]
    try:
        if function == "validate_calendar":
            value = [fmt_date(day) for day in strategy.validate_calendar(build_calendar(args["calendar"]))]
        elif function == "weekly_schedule":
            value = [
                [fmt_date(first), fmt_date(second)]
                for first, second in strategy.weekly_schedule(build_calendar(args["calendar"]))
            ]
        elif function == "rank_momentum":
            weights, ranks = strategy.rank_momentum(
                build_momentum(args["momentum"]), args["top_k"]
            )
            value = {"weights": weights, "ranks": ranks}
        elif function == "rotation_targets":
            targets = strategy.rotation_targets(
                build_close(args["close"]),
                build_calendar(args["calendar"]),
                args["lookback"],
                args["top_k"],
                args["rebalance"],
            )
            value = matrix(targets)
        elif function == "validate_frame":
            checked = strategy.validate_frame(
                build_frame_input(args["frame"]),
                build_calendar(args["expected"]),
                args["symbol"],
            )
            value = matrix(checked)
        else:
            raise AssertionError(f"unknown function {function}")
        return {"name": name, "ok": True, "value": value}
    except Exception as exc:  # noqa: BLE001 - the exception class and text are the contract
        return {
            "name": name,
            "ok": False,
            "error": {"type": type(exc).__name__, "message": str(exc)},
        }


def rust_lines(rust_bin: Path, fixture_text: str) -> list[str]:
    completed = subprocess.run(
        [str(rust_bin)],
        input=fixture_text,
        text=True,
        encoding="utf-8",
        capture_output=True,
        check=False,
    )
    if completed.returncode != 0:
        raise RuntimeError(
            f"strategy-driver exited {completed.returncode}:\n{completed.stderr}"
        )
    return completed.stdout.splitlines()


def summarize(cases: list[dict], lines: list[str]) -> dict:
    function_counts = Counter(case["fn"] for case in cases)
    ok = sum(1 for line in lines if json.loads(line)["ok"])
    errors = Counter()
    for line in lines:
        result = json.loads(line)
        if not result["ok"]:
            errors[result["error"]["type"]] += 1
    return {
        "cases": len(cases),
        "ok": ok,
        "errors": len(lines) - ok,
        "error_types": dict(sorted(errors.items())),
        "functions": dict(sorted(function_counts.items())),
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--write-golden", action="store_true")
    parser.add_argument("--rust-bin", default=str(CRATE / "target" / "debug" / "strategy-driver.exe"))
    args = parser.parse_args()

    cases = json.loads(FIXTURE.read_text(encoding="utf-8"))
    fixture_text = FIXTURE.read_text(encoding="utf-8")
    python_results = [run_python(case) for case in cases]
    python_lines = [dumps(result) for result in python_results]

    if args.write_golden:
        GOLDEN.parent.mkdir(parents=True, exist_ok=True)
        GOLDEN.write_bytes(("\n".join(python_lines) + "\n").encode("utf-8"))
        print(f"wrote {len(python_lines)} Python golden lines to {GOLDEN}")

    rust_bin = Path(args.rust_bin)
    if not rust_bin.exists():
        print(f"missing Rust driver {rust_bin}; build it first: cargo build --bin strategy-driver")
        return 2
    rust_output = rust_lines(rust_bin, fixture_text)

    mismatches = 0
    if len(rust_output) != len(python_lines):
        print(f"line count mismatch: python={len(python_lines)} rust={len(rust_output)}")
        mismatches += abs(len(rust_output) - len(python_lines))
    for index, (case, expected, actual) in enumerate(zip(cases, python_lines, rust_output)):
        if expected != actual:
            mismatches += 1
            if mismatches <= 12:
                print(f"MISMATCH [{index}] {case['name']}\n  python: {expected}\n  rust:   {actual}")

    golden_stale = 0
    if GOLDEN.exists():
        golden_lines = GOLDEN.read_text(encoding="utf-8").splitlines()
        golden_stale = sum(1 for a, b in zip(golden_lines, python_lines) if a != b)
        golden_stale += abs(len(golden_lines) - len(python_lines))
        if golden_stale:
            print(f"golden is stale: {golden_stale} line(s) differ from live Python")
    else:
        print("golden file missing (run --write-golden)")
        golden_stale = 1

    summary = summarize(cases, python_lines)
    print(
        f"cases={summary['cases']} ok={summary['ok']} errors={summary['errors']} "
        f"functions={summary['functions']} error_types={summary['error_types']}"
    )
    print(f"mismatches: {mismatches}; golden_stale: {golden_stale}; "
          f"python==rust (byte-exact lines): {len(python_lines) - mismatches}/{len(python_lines)}; "
          f"bytes={sum(len(line.encode('utf-8')) for line in python_lines)}")
    return 1 if mismatches or golden_stale else 0


if __name__ == "__main__":
    raise SystemExit(main())
