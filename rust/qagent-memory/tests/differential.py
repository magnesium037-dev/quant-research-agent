#!/usr/bin/env python3
"""Python <-> Rust differential harness for `src/qagent/memory.py` vs `rust/qagent-memory`.

For every case in `tests/fixtures/cases.json` it runs the original `qagent.memory` (with
`_now` patched to the fixture's fixed timestamp, `qagent.store.uuid4` patched for export
scenarios, redaction env keys set explicitly, and `os.replace` optionally failing) and the
Rust `memory-driver` binary on the same input, then compares every output line byte for
byte: values, dict key order, Python float/int text, emitted JSON/Markdown file bytes,
warning/error class and exact message, and cleanup/tamper state.

The original Python is imported from `src/` and never modified. No network is used.

Usage (from the repo root):
  .venv/Scripts/python.exe rust/qagent-memory/tests/differential.py
  .venv/Scripts/python.exe rust/qagent-memory/tests/differential.py --write-golden
  .venv/Scripts/python.exe rust/qagent-memory/tests/differential.py --rust-bin path/to/memory-driver.exe
"""

from __future__ import annotations

import argparse
import copy
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
CRATE = HERE.parent
REPO = CRATE.parent.parent
sys.path.insert(0, str(REPO / "src"))

from qagent import memory  # noqa: E402
from qagent import store as store_module  # noqa: E402
from qagent.store import Store  # noqa: E402

FIXTURE = HERE / "fixtures" / "cases.json"
GOLDEN = HERE / "golden" / "expected.jsonl"
DEFAULT_BIN = CRATE / "target" / "debug" / "memory-driver.exe"


def dumps_line(value) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False)


def error_type(exc: BaseException) -> str:
    cls = type(exc)
    if cls.__module__ == "builtins":
        return cls.__name__
    return f"{cls.__module__}.{cls.__name__}"


class Records:
    """Duck-typed `store.get_run` double, as in `tests/test_memory.py`."""

    def __init__(self, rows):
        self.rows = rows

    def get_run(self, run_id):
        return copy.deepcopy(self.rows[run_id])


def expand(value):
    """Fixture shorthand shared with the Rust harness: `$repeat` and `$concat` strings."""
    if isinstance(value, dict):
        if len(value) == 1 and "$repeat" in value:
            inner, times = value["$repeat"]
            return expand(inner) * int(times)
        if len(value) == 1 and "$concat" in value:
            return "".join(expand(part) for part in value["$concat"])
        return {key: expand(item) for key, item in value.items()}
    if isinstance(value, list):
        return [expand(item) for item in value]
    return value


def resolve_args(case):
    if "args" in case:
        return expand(case["args"])
    if "args_raw" in case:
        return json.loads(case["args_raw"])
    return {}


def dispatch(function: str, args: dict):
    if function == "empty_memory":
        with patch.object(memory, "_now", lambda: args["now"]):
            return memory.empty_memory(args.get("run_id"), args.get("parent_run_id"))
    if function == "prepare_memory":
        store = Records(args.get("rows") or {})
        with patch.object(memory, "_now", lambda: args["now"]):
            working, overflow = memory.prepare_memory(
                store, args.get("run_id"), args.get("parent_run_id"), args.get("previous")
            )
        return {"working": working, "overflow": overflow}
    if function == "compact_input":
        return memory.compact_input(args["working"], args.get("overflow") or [])
    if function == "apply_summary":
        working = copy.deepcopy(args["working"])
        memory.apply_summary(
            working, args.get("overflow") or [], args["text"], args.get("method", "model")
        )
        return working
    if function == "fallback_summary":
        return memory.fallback_summary(args["working"], args.get("overflow") or [])
    if function == "finalize_memory":
        with patch.object(memory, "_now", lambda: args["now"]):
            return memory.finalize_memory(
                args["working"], args["run_id"], args["question"], args["report"],
                args["status"],
            )
    if function == "render_memory":
        return memory.render_memory(args["working"])
    if function == "snapshot":
        return memory._snapshot(args["value"])
    if function == "turn":
        return memory._turn(args["item"])
    if function == "excerpt":
        return memory._excerpt(args["text"], args["limit"])
    if function == "excerpt_turn":
        return memory._excerpt_turn(args["turn"], args["budget"])
    if function == "valid_state":
        return memory._valid_state(args["state"])
    if function == "json":
        return memory._json(args["value"])
    if function == "clean":
        secrets = list(args.get("secrets") or [])[:2]
        env = {"LLM_API_KEY": secrets[0] if len(secrets) > 0 else "",
               "FEISHU_APP_SECRET": secrets[1] if len(secrets) > 1 else ""}
        from qagent.agent import clean
        with patch.dict(os.environ, env):
            return clean(args["value"])
    if function == "atomic_write":
        folder = Path(tempfile.mkdtemp(prefix="qagent-memory-atomic-"))
        try:
            target = folder / "out.txt"
            memory._atomic_write(target, args["content"])
            return {"content": target.read_bytes().decode("utf-8"), "files": ["out.txt"]}
        finally:
            shutil.rmtree(folder, ignore_errors=True)
    if function == "export_memory":
        return export_case(args)
    raise ValueError(f"unknown fixture function `{function}`")


class FakeUuid:
    def __init__(self, value: str):
        self.hex = value


def export_case(args: dict) -> dict:
    run_id = args["run_id"]
    runs = args.get("runs") or []
    secrets = list(args.get("secrets") or [])[:2]
    env = {"LLM_API_KEY": secrets[0] if len(secrets) > 0 else "",
           "FEISHU_APP_SECRET": secrets[1] if len(secrets) > 1 else ""}
    steps = args.get("steps") or [{"op": "export"}]
    home = Path(tempfile.mkdtemp(prefix="qagent-memory-py-"))
    store = Store(home)
    ids = iter([run["id"] for run in runs])
    original_uuid = store_module.uuid4
    store_module.uuid4 = lambda: FakeUuid(next(ids))
    try:
        try:
            for run in runs:
                rid = store.create_run(run.get("question", ""))
                assert rid == run["id"], (rid, run["id"])
                if "result" in run and run["result"] is not None:
                    store.finish_run(rid, run["result"], run.get("status", "completed"))
        finally:
            store_module.uuid4 = original_uuid

        step_values = []
        for step in steps:
            op = step.get("op", "")
            if op == "export":
                fail_at = set(step.get("fail_at") or [])
                calls = [0]
                real_replace = os.replace

                def replace(source, target, _calls=calls, _fail=fail_at, _real=real_replace):
                    _calls[0] += 1
                    if _calls[0] in _fail:
                        raise OSError("synthetic write failure")
                    return _real(source, target)

                entry = {}
                try:
                    with patch.dict(os.environ, env), patch.object(
                        memory.os, "replace", side_effect=replace
                    ):
                        try:
                            paths = memory.export_memory(store, run_id)
                        except BaseException as exc:  # noqa: BLE001 - every failure shape
                            entry = {"ok": False, "error": {"type": error_type(exc),
                                                            "message": str(exc)}}
                        else:
                            entry = {
                                "ok": True,
                                "value": {
                                    "json": Path(paths["json"]).relative_to(
                                        home.resolve()).as_posix(),
                                    "text": Path(paths["text"]).relative_to(
                                        home.resolve()).as_posix(),
                                },
                            }
                finally:
                    step_values.append(entry)
            elif op == "tamper":
                target = home / "memory" / f"{run_id}.json"
                target.write_bytes(str(step.get("content", "")).encode("utf-8"))
                step_values.append({"ok": True, "value": None})
            else:
                raise ValueError(f"unknown export step `{op}`")

        folder = home / "memory"
        files = {}
        if folder.is_dir():
            for path in sorted(folder.iterdir(), key=lambda item: item.name):
                files[path.name] = path.read_bytes().decode("utf-8", errors="replace")
        try:
            row = store.get_run(run_id)
            result = row.get("result")
            stored = result.get("working_memory") if isinstance(result, dict) else None
        except Exception:
            stored = None
        store.close()
        return {"steps": step_values, "files": files, "store_working_memory": stored}
    finally:
        shutil.rmtree(home, ignore_errors=True)


def run_python_case(case: dict) -> dict:
    try:
        value = dispatch(case["fn"], resolve_args(case))
    except BaseException as exc:  # noqa: BLE001 - the harness records every failure shape
        return {
            "name": case["name"],
            "ok": False,
            "error": {"type": error_type(exc), "message": str(exc)},
        }
    return {"name": case["name"], "ok": True, "value": value}


def python_lines(cases) -> list[str]:
    return [dumps_line(run_python_case(case)) for case in cases]


def run_rust(cases, rust_bin: Path) -> list[str]:
    payload = json.dumps(cases, ensure_ascii=False).encode("utf-8")
    completed = subprocess.run(
        [str(rust_bin)], input=payload, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        check=False,
    )
    if completed.returncode != 0:
        raise SystemExit(
            f"memory-driver failed (exit {completed.returncode}): "
            f"{completed.stderr.decode('utf-8', errors='replace')}"
        )
    text = completed.stdout.decode("utf-8")
    # Split only on LF: Python `ensure_ascii=False` emits U+2028/U+0085 raw and those are
    # line separators to `str.splitlines()`, not to JSONL.
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    if len(lines) != len(cases):
        raise SystemExit(f"memory-driver returned {len(lines)} lines for {len(cases)} cases")
    return lines


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--write-golden", action="store_true")
    parser.add_argument("--rust-bin", default=str(DEFAULT_BIN))
    args = parser.parse_args()
    cases = json.loads(FIXTURE.read_text(encoding="utf-8"))
    rust_bin = Path(args.rust_bin)
    if not rust_bin.is_file():
        raise SystemExit(
            f"missing Rust driver {rust_bin}; run `cargo build --bin memory-driver` first"
        )
    py = python_lines(cases)
    rust = run_rust(cases, rust_bin)
    mismatches = []
    for case, expected, actual in zip(cases, py, rust):
        if expected != actual:
            mismatches.append((case["name"], expected, actual))
    print(f"cases: {len(cases)}; python_lines: {len(py)}; rust_lines: {len(rust)}")
    print(f"mismatches: {len(mismatches)}")
    print(f"python bytes: {sum(len(line.encode('utf-8')) + 1 for line in py)}; "
          f"rust bytes: {sum(len(line.encode('utf-8')) + 1 for line in rust)}")
    for name, expected, actual in mismatches[:10]:
        print(f"--- mismatch: {name}")
        print(f"python: {expected[:400]}")
        print(f"rust:   {actual[:400]}")
    if args.write_golden:
        GOLDEN.parent.mkdir(parents=True, exist_ok=True)
        # LF bytes on every platform: the golden test includes the file and compares bytes.
        GOLDEN.write_bytes("".join(line + "\n" for line in py).encode("utf-8"))
        print(f"wrote golden {GOLDEN} ({len(py)} lines)")
    else:
        if GOLDEN.is_file():
            golden_text = GOLDEN.read_text(encoding="utf-8")
            golden = golden_text.split("\n")
            if golden and golden[-1] == "":
                golden.pop()
            stale = sum(1 for a, b in zip(golden, py) if a != b) + abs(len(golden) - len(py))
            print(f"golden_stale: {stale}")
        else:
            print("golden_stale: golden missing")
    return 0 if not mismatches else 1


if __name__ == "__main__":
    raise SystemExit(main())
