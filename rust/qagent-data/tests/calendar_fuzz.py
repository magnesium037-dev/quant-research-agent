#!/usr/bin/env python3
"""Offline malformed-payload fuzz for the Sina calendar decoder vs the original JS.

The Python oracle is the original `hk_js_decode` (`py_mini_racer`) plus the exact AKShare
wrapper steps (`pd.DataFrame(dict_list)`, column assignment, `pd.to_datetime(...).dt.date`,
unconditional append of 1992-05-04, sort). It does not touch the network: only the payload
string is passed to the JS decoder. Rust is invoked through
`data-driver.exe --calendar-batch <payloads.json>` which calls `calendar_decode::decode_payload`.

Usage:
    .venv/Scripts/python.exe rust/qagent-data/tests/calendar_fuzz.py [--verbose]
Exit code 0 iff every payload agrees on success/failure and (when both succeed) on dates.
"""

import datetime
import json
import random
import subprocess
import sys
import tempfile
from pathlib import Path

import pandas as pd
import py_mini_racer
from akshare.stock.cons import hk_js_decode

HERE = Path(__file__).resolve().parent
CRATE = HERE.parent
FIXTURES = HERE / "fixtures"
DRIVER = CRATE / "target" / "debug" / "data-driver.exe"
ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
ILLEGAL = '#!._-~@[]{}:;=?&%$ "\\\x00'


def seed_payload():
    body = (FIXTURES / "calendar.txt").read_text(encoding="utf-8")
    return body.split("=")[1].split(";")[0].replace('"', "")


def mutations(seed):
    payloads = []
    seen = set()

    def add(value):
        if value not in seen:
            seen.add(value)
            payloads.append(value)

    # 1. every prefix (truncation), every suffix (header cut).
    for end in range(len(seed) + 1):
        add(seed[:end])
    for start in range(1, len(seed)):
        add(seed[start:])
    # 2. single-character substitutions at every position: valid alphabet and illegal.
    for index in range(len(seed)):
        for ch in ("A", "B", "z", "/", "#", "!"):
            add(seed[:index] + ch + seed[index + 1 :])
    # 3. one-character append / prefix.
    for ch in ALPHABET + ILLEGAL:
        add(seed + ch)
        add(ch + seed)
    # 4. long runs / high-bit payloads (w width > 30, N overflow, huge run lengths).
    for length in (8, 16, 24, 32, 48, 64, 96, 128):
        for ch in ("A", "B", "C", "D", "z", "/", "a", "w"):
            add(ch * length)
        add("LC/" + "A" * length)
        add("LC/" + "z" * length)
        add(seed + ch * length)  # append after truncated streams
    # 5. wrong dispatch / version headers and random alphabet + illegal mixes.
    for value in ("AAAA", "BBBB", "CCCC", "A" * 3, "LC", "L", "C", "", "\x00", "\u00ff", "LC/j\"CI9C/ZAAAAAAAAAAAAAAAEAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAACA"):
        add(value)
    rng = random.Random(20261221)
    while len(payloads) < 721:
        kind = rng.randrange(5)
        length = rng.choice([1, 2, 3, 4, 6, 8, 12, 16, 20, 24, 32, 48])
        if kind == 0:
            add("".join(rng.choice(ALPHABET) for _ in range(length)))
        elif kind == 1:
            chars = "".join(rng.choice(ALPHABET + ILLEGAL) for _ in range(length))
            add(chars)
        elif kind == 2:
            end = rng.randrange(1, len(seed) + 1)
            add(seed[:end] + "".join(rng.choice(ALPHABET + ILLEGAL) for _ in range(length)))
        elif kind == 3:
            chars = list(seed)
            for _ in range(rng.randrange(1, 4)):
                if chars:
                    chars[rng.randrange(len(chars))] = rng.choice(ALPHABET + ILLEGAL)
            add("".join(chars))
        else:
            add(seed + "".join(rng.choice(ALPHABET) for _ in range(length)))
    return payloads[:721]


class Oracle:
    def __init__(self):
        self.ctx = py_mini_racer.MiniRacer()
        self.ctx.eval(hk_js_decode)

    def run(self, payload):
        try:
            values = self.ctx.call("d", payload)
            frame = pd.DataFrame(values)
            frame.columns = ["trade_date"]
            frame["trade_date"] = pd.to_datetime(frame["trade_date"]).dt.date
            dates = frame["trade_date"].to_list()
            dates.append(datetime.date(1992, 5, 4))
            dates.sort()
            return {"ok": True, "dates": [day.strftime("%Y-%m-%d") for day in dates]}
        except Exception as exc:  # noqa: BLE001 - the class name is the comparison target
            return {"ok": False, "detail": type(exc).__name__}


def main():
    verbose = "--verbose" in sys.argv
    payloads = mutations(seed_payload())
    if not DRIVER.exists():
        raise SystemExit(f"missing {DRIVER}; run cargo build --bin data-driver first")
    with tempfile.TemporaryDirectory() as temp:
        input_path = Path(temp) / "payloads.json"
        input_path.write_text(json.dumps(payloads), encoding="utf-8")
        proc = subprocess.run(
            [str(DRIVER), "--calendar-batch", str(input_path)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
        )
    rust_results = [
        line
        for line in proc.stdout.splitlines()
        if line.strip()
    ]
    assert len(rust_results) == 1, f"expected one JSON line, got {len(rust_results)}"
    rust_results = json.loads(rust_results[0])
    assert len(rust_results) == len(payloads), (len(rust_results), len(payloads))
    oracle = Oracle()
    python_results = [oracle.run(payload) for payload in payloads]
    date_mismatch = []
    status_mismatch = []
    detail_mismatch = []
    for payload, python, rust in zip(payloads, python_results, rust_results):
        if python["ok"] != rust["ok"]:
            status_mismatch.append((payload, python, rust))
        elif python["ok"]:
            if python["dates"] != rust["dates"]:
                date_mismatch.append((payload, python["dates"], rust["dates"]))
        elif python.get("detail") != rust.get("detail"):
            detail_mismatch.append((payload, python.get("detail"), rust.get("detail")))
    total = len(payloads)
    print(f"payloads: {total}; python_ok: {sum(1 for item in python_results if item['ok'])}")
    print(f"status_mismatch: {len(status_mismatch)}; date_mismatch: {len(date_mismatch)}; "
          f"detail_mismatch_only: {len(detail_mismatch)}")
    if verbose:
        for label, items in (
            ("STATUS", status_mismatch),
            ("DATE", date_mismatch),
            ("DETAIL", detail_mismatch),
        ):
            for item in items[:8]:
                payload, left, right = item
                print(f"[{label}] {payload!r}: py={left!r} rs={right!r}")
    return 0 if not status_mismatch and not date_mismatch else 1


if __name__ == "__main__":
    raise SystemExit(main())
