"""Generate `tests/golden/parse_cases.json` from the original Python `_parse`.

Run from the repo root with the repo venv:
    $env:PYTHONPATH='src'; .venv\\Scripts\\python.exe rust\\qagent-materials\\tests\\make_goldens.py
"""

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from cases import parse_cases  # noqa: E402


def python_parse_outcome(case):
    """Call original `materials._parse` and map exceptions like the old worker:
    ValueError/TimeoutError -> str(exc); any other exception -> type name."""
    from qagent import materials

    saved = (materials.MAX_BYTES, materials.MAX_TEXT)
    limits = case.get("limits", {})
    try:
        if "max_bytes" in limits:
            materials.MAX_BYTES = limits["max_bytes"]
        if "max_text" in limits:
            materials.MAX_TEXT = limits["max_text"]
        try:
            result = materials._parse(case["body"], case["content_type"], case["location"])
            result = dict(result)
            result["fetched_at"] = "<fetched_at>"
            return {"ok": result}
        except Exception as exc:  # noqa: BLE001 - mirror worker protocol
            if isinstance(exc, (ValueError, TimeoutError)):
                return {"error": {"agent": str(exc), "kind": "value"}}
            return {"error": {"agent": type(exc).__name__, "kind": "other"}}
    finally:
        materials.MAX_BYTES, materials.MAX_TEXT = saved


def main():
    out_path = Path(__file__).resolve().parent / "golden" / "parse_cases.json"
    out_path.parent.mkdir(parents=True, exist_ok=True)
    records = []
    for case in parse_cases():
        expected = python_parse_outcome(case)
        record = {
            "name": case["name"],
            "body": list(case["body"]),
            "content_type": case["content_type"],
            "location": case["location"],
            "limits": case.get("limits", {}),
            "expected": expected,
        }
        records.append(record)
    out_path.write_text(json.dumps(records, ensure_ascii=False, indent=1), encoding="utf-8")
    ok = sum(1 for r in records if "ok" in r["expected"])
    err = len(records) - ok
    print(f"wrote {len(records)} parse golden cases ({ok} ok, {err} error) to {out_path}")


if __name__ == "__main__":
    main()
