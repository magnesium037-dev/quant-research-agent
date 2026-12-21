"""Dump logical SQLite state for rust-anything app recording (`--db-dump`).

Runs in the case working folder. New fixture-backed cases keep `QAGENT_HOME` outside the
case folder (`../qhome`) so SQLite file bytes are not compared; this script compares the
logical rows instead. Existing cases use the `rust/qa-seed` snapshot and keep their exact
recorded effects (no `.effects` file); the dump is deterministic for them too.
"""
import json
import pathlib
import re
import sqlite3


def _home_prefix():
    """Resolved fixture `QAGENT_HOME` used by fixture-backed cases (`../qhome`)."""
    home = (pathlib.Path.cwd() / "../qhome").resolve()
    return str(home) if home.exists() else ""


def _normalize_home(value, home):
    """Replace only the absolute temporary fixture home path with `{HOME}`.

    `episode run` stores `memory_exports.json/text` absolute paths in the run result; the
    temporary run directory differs between the two recording passes and replay. Everything
    else in the result/dump stays byte-exact (no JSON re-serialization; values are compared
    after only this temp-home prefix replacement).
    """
    if not isinstance(value, str):
        return value
    if home:
        escaped = home.replace("\\", "\\\\")
        value = value.replace(escaped, "{HOME}").replace(home, "{HOME}")
    # Agent-run results carry `working_memory.updated_at` from `memory._now()` (wall clock).
    # Only results that also carry `memory_exports` (i.e. run_research finalization) are
    # normalized to `{TS}`; seeded/fixture memory rows keep their exact deterministic stamps.
    if '"memory_exports"' in value:
        value = re.sub(r'("updated_at":")[^"]+(")', r"\1{TS}\2", value)
    return value


def dump(relative):
    path = pathlib.Path.cwd() / relative
    home = _home_prefix()
    print("DB", relative)
    if not path.exists():
        print("MISSING")
        return
    connection = sqlite3.connect(path)
    try:
        tables = [
            row[0]
            for row in connection.execute(
                "select name from sqlite_master where type='table' order by name"
            )
        ]
        for table in tables:
            print("TABLE", table)
            rows = connection.execute(f"select * from {table}").fetchall()
            rows.sort(key=repr)
            for row in rows:
                values = []
                for value in row:
                    if isinstance(value, (bytes, bytearray)):
                        value = {"$bytes": bytes(value).hex()}
                    else:
                        value = _normalize_home(value, home)
                    values.append(value)
                print(
                    json.dumps(
                        values,
                        ensure_ascii=False,
                        sort_keys=True,
                        allow_nan=False,
                    )
                )
    finally:
        connection.close()


if (pathlib.Path.cwd() / "../qhome/research.db").exists():
    dump("../qhome/research.db")
else:
    dump("rust/qa-seed/research.db")
