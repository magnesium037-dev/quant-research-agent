"""Generate the synthetic scenario fixture for the paper differential/golden harness.

The calendars and recipes mirror tests/test_paper.py / scripts/check_expert_paper.py; the
scenario list mirrors tests/test_paper.py, tests/test_paper_runner.py and
tests/test_paper_provenance.py. No network, no real prices.
"""
import json
from pathlib import Path

import pandas as pd

ROOT = Path(__file__).resolve().parents[3]
OUT = Path(__file__).resolve().parent / "fixtures" / "scenarios.json"

S1 = "00000000000000000000000000000001"
S2 = "00000000000000000000000000000002"
S3 = "00000000000000000000000000000003"
S4 = "00000000000000000000000000000004"
S5 = "00000000000000000000000000000005"
S6 = "00000000000000000000000000000006"
S7 = "00000000000000000000000000000007"
S8 = "00000000000000000000000000000008"
S9 = "00000000000000000000000000000009"
S10 = "0000000000000000000000000000000a"
S11 = "0000000000000000000000000000000b"
S12 = "0000000000000000000000000000000c"
S13 = "0000000000000000000000000000000d"
S14 = "0000000000000000000000000000000e"

BASE_CAL = pd.bdate_range("2023-08-01", "2024-03-01")
SHORT_CAL = BASE_CAL.difference(pd.DatetimeIndex(["2023-12-29"]))

CREATE = {"op": "create", "fixture": "base", "calendar": "base", "today": "2026-12-19"}
RUN1 = {"status": "active", "observation": {"as_of": "2024-01-01"}}
RUN2 = {"status": "active", "observation": {"as_of": "2024-01-02"}}


def sc(name, steps):
    return {"name": name, "steps": steps}


scenarios = [
    sc("core_flow", [
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "initial_cash": 100000, "session_id": S1},
        {"op": "status", "session_id": S1},
        {"op": "list"},
        {"op": "step", "session_id": S1, "action": "execute", "summary": "按既定正动量目标执行", "case_ids": ["HIST-001"]},
        {"op": "step", "session_id": S1, "action": "execute"},
        {"op": "step", "session_id": S1, "action": "hold", "summary": "等待"},
        {"op": "status", "session_id": S1},
        {"op": "trajectory", "session_id": S1, "limit": 20},
        {"op": "state", "session_id": S1},
        {"op": "files"},
    ]),
    sc("visibility", [
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "session_id": S2},
        {**CREATE, "fixture": "future", "start": "2024-01-01", "end": "2024-01-05", "session_id": S3},
        {"op": "status", "session_id": S2},
        {"op": "status", "session_id": S3},
        {"op": "step", "session_id": S2, "action": "execute"},
        {"op": "step", "session_id": S3, "action": "execute"},
        {"op": "status", "session_id": S2},
        {"op": "status", "session_id": S3},
        {"op": "trajectory", "session_id": S2},
        {"op": "trajectory", "session_id": S3},
        {"op": "state", "session_id": S2},
        {"op": "state", "session_id": S3},
    ]),
    sc("gap_partial_fill", [
        {**CREATE, "fixture": "gap", "start": "2024-01-01", "end": "2024-01-05", "session_id": S4},
        {"op": "step", "session_id": S4, "action": "execute"},
        {"op": "status", "session_id": S4},
        {"op": "state", "session_id": S4},
        {"op": "trajectory", "session_id": S4},
    ]),
    sc("sell_before_buy", [
        {**CREATE, "fixture": "switch", "start": "2024-01-01", "end": "2024-01-08", "session_id": S5},
        {"op": "step", "session_id": S5, "action": "execute"},
        {"op": "step", "session_id": S5, "action": "hold"},
        {"op": "step", "session_id": S5, "action": "hold"},
        {"op": "step", "session_id": S5, "action": "hold"},
        {"op": "step", "session_id": S5, "action": "hold"},
        {"op": "status", "session_id": S5},
        {"op": "step", "session_id": S5, "action": "execute"},
        {"op": "status", "session_id": S5},
        {"op": "state", "session_id": S5},
        {"op": "trajectory", "session_id": S5},
    ]),
    sc("short_week_negative", [
        {**CREATE, "fixture": "short", "calendar": "short", "start": "2024-01-01", "end": "2024-01-01", "session_id": S6},
        {"op": "status", "session_id": S6},
        {"op": "step", "session_id": S6, "action": "execute"},
        {"op": "status", "session_id": S6},
        {"op": "state", "session_id": S6},
        {"op": "trajectory", "session_id": S6},
    ]),
    sc("hold_reject_completion", [
        {**CREATE, "start": "2024-01-01", "end": "2024-01-02", "initial_cash": 100000.0, "session_id": S7},
        {"op": "step", "session_id": S7, "action": {"weights": {"510300": 1}}},
        {"op": "step", "session_id": S7, "action": "hold", "summary": "等待"},
        {"op": "step", "session_id": S7, "action": "hold", "summary": "等待"},
        {"op": "status", "session_id": S7},
        {"op": "step", "session_id": S7, "action": "execute"},
        {"op": "trajectory", "session_id": S7, "limit": 150},
        {"op": "list"},
        {"op": "files"},
        {"op": "state", "session_id": S7},
    ]),
    sc("validation", [
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "session_id": S8},
        {"op": "step", "session_id": S8, "action": "execute", "summary": "x" * 601},
        {"op": "step", "session_id": S8, "action": "execute", "summary": "ok", "case_ids": ["../bad"]},
        {"op": "step", "session_id": S8, "action": "execute", "summary": "ok", "case_ids": ["a"] * 11},
        {"op": "step", "session_id": S8, "action": "execute", "summary": None},
        {"op": "step", "session_id": S8, "action": "execute", "summary": 123},
        {"op": "step", "session_id": S8, "action": "EXECUTE", "summary": "ok"},
        {"op": "step", "session_id": S8, "action": "hold", "summary": "ok", "case_ids": "a"},
        {"op": "status", "session_id": S8},
        {"op": "trajectory", "session_id": S8, "limit": 20},
        {"op": "state", "session_id": S8},
    ]),
    sc("failed_step", [
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "session_id": S9},
        {"op": "step", "session_id": S9, "action": "execute", "fail_execute": True},
        {"op": "status", "session_id": S9},
        {"op": "trajectory", "session_id": S9},
        {"op": "state", "session_id": S9},
    ]),
    sc("stale_observation", [
        {**CREATE, "start": "2024-01-08", "end": "2024-01-09", "session_id": S10},
        {"op": "step", "session_id": S10, "action": "execute", "summary": "Use the observed program target", "expected_as_of": "2024-01-05"},
        {"op": "status", "session_id": S10},
        {"op": "step", "session_id": S10, "action": "execute", "summary": "A stale decision", "expected_as_of": "2024-01-05"},
        {"op": "status", "session_id": S10},
        {"op": "trajectory", "session_id": S10},
        {"op": "state", "session_id": S10},
    ]),
    sc("audit_context", [
        {**CREATE, "start": "2024-01-01", "end": "2024-01-02", "session_id": S11},
        {"op": "step", "session_id": S11, "action": "hold", "summary": "hold", "audit_context": {"run_id": "run-1", "model": "m", "protocol_id": "p", "prompt_version": 1}},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "audit_context": {"run_id": "run-1", "model": "m", "prompt_version": 1}},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "audit_context": {"run_id": "run-1", "model": "m", "protocol_id": "p", "prompt_version": 1, "extra": 2}},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "audit_context": {"run_id": "", "model": "m", "protocol_id": "p", "prompt_version": 1}},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "audit_context": {"run_id": "bad\ncontrol", "model": "m", "protocol_id": "p", "prompt_version": 1}},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "audit_context": {"run_id": "run-1", "model": "m", "protocol_id": "p", "prompt_version": 0}},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "audit_context": {"run_id": "run-1", "model": "m", "protocol_id": "p", "prompt_version": True}},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "audit_context": {"run_id": "run-1", "model": "m", "protocol_id": "p", "prompt_version": 1.5}},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "audit_context": {"run_id": 5, "model": "m", "protocol_id": "p", "prompt_version": 1}},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "audit_context": []},
        {"op": "step", "session_id": S11, "action": "execute", "summary": "x", "expected_as_of": "2024-1-01", "audit_context": []},
        {"op": "step", "session_id": S11, "action": "hold", "summary": "again", "expected_as_of": "2024-01-01", "audit_context": {"run_id": "run-1", "model": "m", "protocol_id": "p", "prompt_version": 1}},
        {"op": "status", "session_id": S11},
        {"op": "trajectory", "session_id": S11},
        {"op": "state", "session_id": S11},
    ]),
    sc("invalid", [
        {"op": "list"},
        {"op": "files"},
        {"op": "status", "session_id": "../escape"},
        {"op": "status", "session_id": "x" * 32},
        {"op": "status", "session_id": "A" * 32},
        {"op": "status", "session_id": ""},
        {"op": "status", "session_id": "0" * 31},
        {"op": "status", "session_id": S1},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "initial_cash": -1, "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "initial_cash": 0, "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "initial_cash": {"$inf": True}, "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "initial_cash": {"$nan": True}, "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "initial_cash": True, "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "initial_cash": 1000000001, "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "initial_cash": "abc", "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "initial_cash": None, "session_id": S12},
        {**CREATE, "start": "not-a-date", "end": "2024-01-05", "session_id": S12},
        {**CREATE, "start": "20240101", "end": "2024-01-05", "session_id": S12},
        {**CREATE, "start": "2024-13-01", "end": "2024-01-05", "session_id": S12},
        {**CREATE, "start": "2024-01-05", "end": "2024-01-01", "session_id": S12},
        {**CREATE, "start": "2017-12-30", "end": "2024-01-05", "session_id": S12},
        {**CREATE, "today": "2024-01-01", "start": "2024-01-01", "end": "2024-01-05", "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "session_id": S12},
        {"op": "tamper", "session_id": S12},
        {"op": "status", "session_id": S12},
        {"op": "list"},
        {"op": "trajectory", "session_id": S12},
    ]),
    sc("create_errors", [
        {**CREATE, "fixture": "missing", "start": "2024-01-01", "end": "2024-01-05", "session_id": S12},
        {**CREATE, "fixture": "adjust_qfq", "start": "2024-01-01", "end": "2024-01-05", "session_id": S12},
        {**CREATE, "fixture": "extra", "start": "2024-01-01", "end": "2024-01-05", "session_id": S12},
        {**CREATE, "start": "2023-08-02", "end": "2023-08-04", "session_id": S12},
        {**CREATE, "start": "2023-08-07", "end": "2023-08-07", "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-03-01", "session_id": S12},
        {**CREATE, "start": "2024-01-01", "end": "2024-01-05", "session_id": S12, "fixture": "short", "calendar": "short"},
        {"op": "list"},
    ]),
    sc("provider_akshare", [
        {"op": "create", "provider": "akshare", "fixture": "base", "start": "2024-01-01", "end": "2024-01-05", "today": "2024-01-03", "session_id": S13},
        {"op": "status", "session_id": S13},
        {"op": "state", "session_id": S13},
        {"op": "create", "provider": "akshare", "fixture": "base", "start": "2024-01-01", "end": "2024-01-05", "today": "2024-01-03", "session_id": S12, "history_error": "159915"},
        {"op": "list"},
        {"op": "create", "provider": "tencent", "fixture": "base", "start": "2024-01-01", "end": "2024-01-05", "today": "2024-01-03", "session_id": S14},
        {"op": "status", "session_id": S14},
        {"op": "state", "session_id": S14},
        {"op": "create", "provider": "tencent", "fixture": "base", "start": "2024-01-01", "end": "2024-01-05", "today": "2024-01-03", "session_id": S12, "history_error": "510300"},
    ]),
    sc("runner", [
        {"op": "runner", "session_id": "s1", "steps": 150, "statuses": [RUN1], "repeat_last": True, "replies": [{"run_id": "r1", "status": "completed"}]},
        {"op": "runner", "session_id": "s1", "steps": 150, "statuses": [RUN1, RUN2, RUN2], "replies": [{"run_id": "r1", "status": "partial"}]},
        {"op": "runner", "session_id": "s1", "steps": 2, "statuses": [{"status": "completed", "observation": {"as_of": "2024-01-01"}}], "repeat_last": True, "replies": []},
        {"op": "runner", "session_id": "s1", "steps": 1, "statuses": [RUN1, {**RUN2, "last_step": {"advanced": True, "generation": {"entrypoint": "agent", "run_id": "other"}}}, RUN2], "replies": [{"run_id": "this", "status": "partial"}]},
        {"op": "runner", "session_id": "s1", "steps": 2, "statuses": [RUN1, {**RUN2, "last_step": {"advanced": True, "generation": {"entrypoint": "agent", "run_id": "r1"}}}, RUN2, RUN2, RUN2], "replies": [{"run_id": "r1", "status": "completed"}, {"run_id": "r2", "status": "completed"}]},
        {"op": "runner", "session_id": "s1", "steps": 0, "statuses": [], "replies": []},
        {"op": "runner", "session_id": "s1", "steps": 151, "statuses": [], "replies": []},
        {"op": "runner", "session_id": "s1", "steps": True, "statuses": [], "replies": []},
        {"op": "runner", "session_id": "s1", "steps": 1.5, "statuses": [], "replies": []},
        {"op": "runner", "session_id": "s1", "steps": 1, "statuses": [{"status": "active"}, {**RUN2, "observation": {"as_of": "2024-01-02"}}, {**RUN2, "observation": {"as_of": "2024-01-02"}}], "replies": [{"run_id": "r1", "status": "completed"}]},
    ]),
]

fixture = {
    "calendars": {
        "base": [d.date().isoformat() for d in BASE_CAL],
        "short": [d.date().isoformat() for d in SHORT_CAL],
    },
    "scenarios": scenarios,
}
OUT.parent.mkdir(parents=True, exist_ok=True)
OUT.write_text(json.dumps(fixture, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
print(f"wrote {OUT} scenarios={len(scenarios)} base_calendar={len(BASE_CAL)} short_calendar={len(SHORT_CAL)}")
