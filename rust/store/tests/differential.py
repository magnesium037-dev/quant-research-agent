#!/usr/bin/env python3
"""Python <-> Rust differential harness for `src/qagent/store.py` vs `rust/store`.

For each scenario in `tests/fixtures/scenarios.json` it patches the original's clock and
`uuid4` to deterministic values, runs the scenario through the original `Store` and through
the Rust `store-driver`, and compares the compact JSON output byte for byte (return values,
error class+text, dict key order, floats, timestamps, SQLite schema text and rows). It also
checks that Python and Rust open each other's `research.db`.

Usage (from the repo; no source changes are made):
  .venv/Scripts/python.exe rust/store/tests/differential.py
  .venv/Scripts/python.exe rust/store/tests/differential.py --write-golden
  .venv/Scripts/python.exe rust/store/tests/differential.py --rust-bin path/to/store-driver.exe
"""

from __future__ import annotations

import argparse
import json
import shutil
import sqlite3
import subprocess
import sys
import tempfile
from datetime import datetime, timedelta, timezone
from pathlib import Path
from uuid import UUID

HERE = Path(__file__).resolve().parent
CRATE = HERE.parent
REPO = CRATE.parent.parent
sys.path.insert(0, str(REPO / "src"))

from qagent.store import Store  # noqa: E402
import qagent.store as store_module  # noqa: E402

EPOCH = datetime(1970, 1, 1, tzinfo=timezone.utc)
STATE = {"ids": 1, "clock": 0}


class FakeDatetime(datetime):
    @classmethod
    def now(cls, tz=None):
        value = EPOCH + timedelta(microseconds=STATE["clock"])
        return value.astimezone(tz) if tz is not None else value.replace(tzinfo=None)


def fake_uuid4():
    value = UUID(int=STATE["ids"])
    STATE["ids"] += 1
    return value


store_module.datetime = FakeDatetime
store_module.uuid4 = fake_uuid4

LEGACY_SQL = """CREATE TABLE memories (
            id TEXT PRIMARY KEY, text TEXT NOT NULL, source TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('approved','pending','rejected')),
            created_at TEXT NOT NULL, updated_at TEXT NOT NULL)"""


def compact(value) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False)


def error_text(error: BaseException) -> str:
    cls = type(error)
    kind = cls.__name__ if cls.__module__ == "builtins" else f"{cls.__module__}.{cls.__name__}"
    return f"{kind}: {error}"


def dump_connection(connection: sqlite3.Connection) -> dict:
    schema = [
        [row[0], row[1], row[2]]
        for row in connection.execute(
            "SELECT type,name,sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type,name"
        ).fetchall()
    ]
    tables = {}
    names = [
        row[0]
        for row in connection.execute(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
        ).fetchall()
    ]
    for name in names:
        cursor = connection.execute(f'SELECT * FROM "{name}" ORDER BY rowid')
        columns = [description[0] for description in cursor.description]
        rows = [list(row) for row in cursor.fetchall()]
        tables[name] = {"columns": columns, "rows": rows}
    return {"schema": schema, "tables": tables}


def dump_db_file(path: Path) -> dict:
    connection = sqlite3.connect(path)
    try:
        return dump_connection(connection)
    finally:
        connection.close()


def resolve(value, variables: dict):
    if isinstance(value, dict):
        if len(value) == 1 and "$var" in value:
            name = value["$var"]
            if name not in variables:
                raise ValueError(f"unknown variable `{name}`")
            return variables[name]
        return {key: resolve(inner, variables) for key, inner in value.items()}
    if isinstance(value, list):
        return [resolve(item, variables) for item in value]
    return value


def pick_path(value, path):
    current = value
    for segment in path:
        if isinstance(segment, str):
            current = current[segment]
        else:
            current = current[segment]
    return current


def run_one(scenario: dict, index: int, root_override: str | None = None) -> dict:
    STATE["ids"] = scenario.get("id_start", 1)
    STATE["clock"] = scenario.get("clock_micros", 1797696000000000)
    explicit_root = root_override or scenario.get("root")
    root = Path(explicit_root) if explicit_root else Path(tempfile.mkdtemp(prefix="store-py-"))
    if not explicit_root:
        shutil.rmtree(root, ignore_errors=True)
    root.mkdir(parents=True, exist_ok=True)
    stores: dict[str, Store] = {}
    variables: dict = {}
    dump = None
    steps = []
    try:
        for position, step in enumerate(scenario.get("steps", [])):
            op = step.get("op", "call")
            name = step.get("store", "main")
            try:
                if op == "new":
                    stores[name] = Store(root / name)
                    value = None
                elif op == "reopen":
                    if name in stores:
                        stores.pop(name).close()
                    stores[name] = Store(root / name)
                    value = None
                elif op == "seed_legacy":
                    home = root / name
                    home.mkdir(parents=True, exist_ok=True)
                    connection = sqlite3.connect(home / "research.db")
                    connection.executescript(LEGACY_SQL)
                    connection.execute(
                        "INSERT INTO memories VALUES ('old','旧记忆','user','approved','now','now')"
                    )
                    connection.commit()
                    connection.close()
                    value = None
                elif op == "advance":
                    STATE["clock"] += int(step.get("seconds", 0)) * 1_000_000
                    value = None
                elif op == "exec":
                    stores[name].connection.executescript(step.get("sql", ""))
                    value = None
                elif op == "dump":
                    dump = dump_connection(stores[name].connection)
                    value = None
                elif op == "call":
                    method = step.get("method", "")
                    args = [resolve(arg, variables) for arg in step.get("args", [])]
                    value = getattr(stores[name], method)(*args)
                    bind = step.get("bind")
                    if isinstance(bind, str):
                        variables[bind] = value
                    elif isinstance(bind, dict):
                        variables[bind["name"]] = pick_path(value, bind.get("path", []))
                else:
                    raise ValueError(f"unknown op `{op}`")
                result = {"ok": value}
            except Exception as error:  # noqa: BLE001 - the original's exception is data here
                result = {"error": error_text(error)}
            steps.append({"i": position, "op": op, "result": result})
        return {"name": scenario.get("name", "scenario"), "steps": steps, "dump": dump}
    finally:
        for store in stores.values():
            try:
                store.close()
            except Exception:  # noqa: BLE001
                pass
        if not explicit_root:
            shutil.rmtree(root, ignore_errors=True)


def run_scenarios(scenarios: list[dict]) -> list[dict]:
    return [run_one(scenario, index) for index, scenario in enumerate(scenarios)]


def inspect_dir(directory: str | Path) -> dict:
    store = Store(Path(directory))
    try:
        return {"memory_list": store.memory_list("approved"), "runs": store.list_runs()}
    finally:
        store.close()


def rust_bin(args) -> str:
    if args.rust_bin:
        return args.rust_bin
    suffix = ".exe" if sys.platform == "win32" else ""
    return str(CRATE / "target" / "debug" / f"store-driver{suffix}")


def run_rust(rust: str, scenarios: list[dict]) -> str:
    process = subprocess.run(
        [rust],
        input=compact(scenarios).encode("utf-8"),
        capture_output=True,
        timeout=120,
    )
    if process.returncode != 0:
        raise RuntimeError(
            f"store-driver failed ({process.returncode}): {process.stderr.decode('utf-8', 'replace')}"
        )
    return process.stdout.decode("utf-8").strip()


def run_rust_raw(rust: str, argv: list[str]) -> str:
    process = subprocess.run([rust, *argv], capture_output=True, timeout=60)
    if process.returncode != 0:
        raise RuntimeError(
            f"store-driver {' '.join(argv)} failed ({process.returncode}): "
            f"{process.stderr.decode('utf-8', 'replace')}"
        )
    return process.stdout.decode("utf-8").strip()


def compare(python_output: list[dict], rust_output: list[dict]) -> tuple[int, int, list[dict]]:
    rust_by_name = {item["name"]: item for item in rust_output}
    total = matched = 0
    mismatches = []
    for scenario in python_output:
        other = rust_by_name.get(scenario["name"])
        if other is None:
            mismatches.append({"scenario": scenario["name"], "where": "missing in Rust output"})
            continue
        if len(scenario["steps"]) != len(other["steps"]):
            mismatches.append({"scenario": scenario["name"], "where": "step count"})
            continue
        for left, right in zip(scenario["steps"], other["steps"]):
            total += 1
            if compact(left) == compact(right):
                matched += 1
            else:
                mismatches.append(
                    {
                        "scenario": scenario["name"],
                        "i": left["i"],
                        "op": left["op"],
                        "python": compact(left["result"])[:600],
                        "rust": compact(right["result"])[:600],
                    }
                )
        total += 1
        if compact(scenario["dump"]) == compact(other["dump"]):
            matched += 1
        else:
            mismatches.append(
                {
                    "scenario": scenario["name"],
                    "where": "dump",
                    "python": compact(scenario["dump"])[:600],
                    "rust": compact(other["dump"])[:600],
                }
            )
    return total, matched, mismatches


def cross_check(rust: str, scenarios: list[dict]) -> tuple[int, int, list[str]]:
    cross = next(item for item in scenarios if item.get("name") == "cross_db")
    checks = 0
    passed = 0
    notes: list[str] = []
    root = Path(tempfile.mkdtemp(prefix="store-cross-"))
    py_dir = root / "python"
    rs_dir = root / "rust"
    try:
        python_scenario = dict(cross, root=str(py_dir))
        rust_scenario = dict(cross, root=str(rs_dir))
        python_output = run_one(python_scenario, 0, root_override=str(py_dir))
        rust_output = json.loads(run_rust(rust, [rust_scenario]))[0]
        checks += 1
        if compact(python_output) == compact(rust_output):
            passed += 1
        else:
            notes.append("cross_db scenario output differs")
        py_db = py_dir / "main" / "research.db"
        rs_db = rs_dir / "main" / "research.db"
        checks += 1
        py_dump_text = compact(dump_db_file(py_db))
        if run_rust_raw(rust, ["--dump-db", str(py_db)]) == py_dump_text:
            passed += 1
        else:
            notes.append("Rust --dump-db of Python DB differs")
        checks += 1
        rs_dump_text = compact(dump_db_file(rs_db))
        if run_rust_raw(rust, ["--dump-db", str(rs_db)]) == rs_dump_text:
            passed += 1
        else:
            notes.append("Python dump of Rust DB differs")
        checks += 1
        if py_dump_text == rs_dump_text:
            passed += 1
        else:
            notes.append("Python DB and Rust DB dumps differ")
        py_inspect_own = compact(inspect_dir(py_dir / "main"))
        rs_inspect_own = run_rust_raw(rust, ["--inspect-dir", str(rs_dir / "main")])
        py_inspect_other = compact(inspect_dir(rs_dir / "main"))
        rs_inspect_other = run_rust_raw(rust, ["--inspect-dir", str(py_dir / "main")])
        for label, left, right in [
            ("Python Store opens Python DB", py_inspect_own, run_rust_raw(rust, ["--inspect-dir", str(py_dir / "main")])),
            ("Rust Store opens Rust DB", rs_inspect_own, py_inspect_own),
            ("Python Store opens Rust DB", py_inspect_other, rs_inspect_own),
            ("Rust Store opens Python DB", rs_inspect_other, rs_inspect_own),
        ]:
            checks += 1
            if left == right:
                passed += 1
            else:
                notes.append(f"{label}: mismatch")
    finally:
        shutil.rmtree(root, ignore_errors=True)
    return checks, passed, notes


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rust-bin", default=None)
    parser.add_argument("--write-golden", action="store_true")
    parser.add_argument("--scenarios", default=str(HERE / "fixtures" / "scenarios.json"))
    args = parser.parse_args()
    scenarios = json.loads(Path(args.scenarios).read_text(encoding="utf-8"))
    python_output = run_scenarios(scenarios)
    python_text = compact(python_output)
    golden = HERE / "golden" / "scenarios.expected.json"
    if args.write_golden:
        golden.parent.mkdir(parents=True, exist_ok=True)
        golden.write_text(python_text + "\n", encoding="utf-8")
    golden_ok = golden.exists() and golden.read_text(encoding="utf-8").strip() == python_text
    rust = rust_bin(args)
    rust_text = run_rust(rust, scenarios)
    rust_output = json.loads(rust_text)
    total, matched, mismatches = compare(python_output, rust_output)
    checks, cross_passed, cross_notes = cross_check(rust, scenarios)
    steps = sum(len(item["steps"]) for item in python_output)
    print(f"scenarios: {len(scenarios)}; python steps: {steps}; python output bytes: {len(python_text.encode('utf-8'))}")
    print(f"python==rust (steps+dumps, text-exact): {matched}/{total}")
    print(f"python full output == rust full output: {python_text == rust_text}")
    print(f"golden {golden.name} matches Python: {golden_ok}")
    print(f"cross-DB / interop checks: {cross_passed}/{checks}")
    for note in cross_notes:
        print(f"  note: {note}")
    if mismatches:
        print(f"mismatches: {len(mismatches)}")
        for item in mismatches[:20]:
            print("  " + compact(item))
    if python_text != rust_text and not mismatches:
        print("  note: full texts differ without per-step mismatch (ordering/whitespace)")
    return 0 if (not mismatches and python_text == rust_text and golden_ok and not cross_notes) else 1


if __name__ == "__main__":
    raise SystemExit(main())
