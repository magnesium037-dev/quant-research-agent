"""Dump logical SQLite state for rust-anything app recording (`--db-dump`).

Runs in the case working folder. New fixture-backed cases keep `QAGENT_HOME` outside the
case folder (`../qhome`) so SQLite file bytes are not compared; this script compares the
logical rows instead. Existing cases use the `rust/qa-seed` snapshot and keep their exact
recorded effects (no `.effects` file); the dump is deterministic for them too.
"""
import json
import pathlib
import sqlite3


def dump(relative):
    path = pathlib.Path.cwd() / relative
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
