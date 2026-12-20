#!/usr/bin/env python3
"""Generate `tests/fixtures/cases.json` for the qagent-memory differential harness.

The fixture cases are plain JSON (`name`, `fn`, `args`); `differential.py` runs the original
`qagent.memory` on them and the Rust `memory-driver` binary on the same file. Re-run this
script only when editing the case list; the checked-in `cases.json` is the fixture.

Usage (from the repo root):
  .venv/Scripts/python.exe rust/qagent-memory/tests/make_fixtures.py
"""
from __future__ import annotations

import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
NOW = "2026-12-20T00:00:00+00:00"
STATE_KEYS = ["goal", "constraints", "decisions", "completed", "open_questions", "next_steps"]


def state(goal="", **changes):
    value = {"goal": goal, "constraints": [], "decisions": [], "completed": [],
             "open_questions": [], "next_steps": []}
    value.update(changes)
    return value


def summary(text="", method="none", turns=0, last=None):
    value = {"text": text, "method": method, "compacted_turns": turns}
    if last is not None:
        value["last_compacted_run_id"] = last
    return value


def working(run_id="run-1", parent=None, summary_value=None, state_value=None,
            recent=None, warnings=None, extra=None, key_order=None):
    memory = {
        "schema_version": 1,
        "session_id": run_id,
        "run_id": run_id,
        "parent_run_id": parent,
        "updated_at": NOW,
        "run_status": "running",
        "summary": summary_value or summary(),
        "state": state_value or state(),
        "recent_turns": recent or [],
        "warnings": warnings or [],
    }
    if extra:
        memory.update(extra)
    if key_order:
        ordered = {}
        for key in key_order:
            if key in memory:
                ordered[key] = memory[key]
        for key, value in memory.items():
            if key not in ordered:
                ordered[key] = value
        return ordered
    return memory


def row(run_id, parent=None, text="回答", snapshot=None, question=None, status="completed",
        report_marker="__default__", result_override=None, row_extra=None):
    if result_override is not None:
        result = result_override
    else:
        result = {}
        if report_marker == "__default__":
            result["report"] = text
        elif report_marker != "__absent__":
            result["report"] = report_marker
        if parent is not None:
            result["parent_run_id"] = parent
        if snapshot is not None:
            result["working_memory"] = snapshot
    entry = {"id": run_id, "question": "问题" + run_id if question is None else question,
             "status": status, "result": result}
    if row_extra:
        entry.update(row_extra)
    return entry


def rows(*entries):
    return {entry["id"]: entry for entry in entries}


def case(name, fn, **args):
    return {"name": name, "fn": fn, "args": args}


def rep(value, times):
    """Fixture shorthand expanded by both harnesses: `value * times` (string)."""
    return {"$repeat": [value, times]}


def cat(*parts):
    """Fixture shorthand expanded by both harnesses: concatenated string parts."""
    return {"$concat": list(parts)}


def prepare(name, rows_map, **args):
    return case(name, "prepare_memory", rows=rows_map, now=NOW, **args)


CASES = []

# --- excerpt / turn / valid_state / snapshot / json / empty_memory ----------------------
for name, text, limit in [
    ("excerpt/fit", "abcdefghij", 10),
    ("excerpt/marker-only-small-limit", "abcdefghij", 5),
    ("excerpt/marker-at-limit-15", "abcdefghijklmnopqrstuvwxyz", 15),
    ("excerpt/limit-16-head-only", "abcdefghijklmnopqrstuvwxyz", 16),
    ("excerpt/limit-31-head-and-tail", "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ", 31),
    ("excerpt/unicode-scalars-31", "中" * 100, 31),
    ("excerpt/emoji-scalars-20", "😀" * 100, 20),
    ("excerpt/zero-limit-keeps-marker", "abc", 0),
    ("excerpt/empty-fit", "", 0),
]:
    CASES.append(case(name, "excerpt", text=text, limit=limit))

for name, item in [
    ("turn/string", "text"),
    ("turn/number", 5),
    ("turn/null", None),
    ("turn/bool", True),
    ("turn/array", ["a", 1]),
    ("turn/array-mixed-quotes", [1, "a'b", 'c"', []]),
    ("turn/question-answer-null", {"question": None, "answer": None, "run_id": 123, "status": "",
                                   "truncated": "false"}),
    ("turn/report-fallback-and-falsy-truncated", {"report": 7, "run_id": None, "truncated": 0}),
    ("turn/absent-answer-falls-to-report", {"question": "q", "report": "r", "truncated": True}),
    ("turn/long-run-id-and-status", {"question": "q", "answer": "a", "run_id": "x" * 150,
                                     "status": "s" * 150}),
    ("turn/answer-key-wins-over-report", {"question": "q", "answer": None, "report": "r"}),
    ("turn/empty-strings", {"question": "", "answer": "", "run_id": ""}),
]:
    CASES.append(case(name, "turn", item=item))

for name, value in [
    ("json/nested", {"a": [], "b": {}, "c": [{"x": 1}, []], "text": "中文 😀"}),
    ("json/controls", "\u0000\u001f\n\r\t\b\f\u007f\u2028\\\""),
    ("json/floats-and-ints", {"one": 1.0, "negzero": -0.0, "sci": 1e16, "int": 7}),
    ("json/big-int", {"big": 10 ** 30}),
    ("json/nonfinite-raw-token", {"x": "__NONFINITE__"}),
]:
    if name == "json/nonfinite-raw-token":
        CASES.append({"name": name, "fn": "json", "args_raw": '{"value": {"x": 1e999}}'})
    else:
        CASES.append(case(name, "json", value=value))

for name, memory in [
    ("snapshot/valid", working()),
    ("snapshot/schema-1.0", working(extra={"schema_version": 1.0})),
    ("snapshot/schema-true", working(extra={"schema_version": True})),
    ("snapshot/schema-string", working(extra={"schema_version": "1"})),
    ("snapshot/schema-null", working(extra={"schema_version": None})),
    ("snapshot/schema-float-false", working(extra={"schema_version": 2.0})),
    ("snapshot/compacted-float", working(summary_value=summary(turns=1.0))),
    ("snapshot/compacted-bool", working(summary_value=summary(turns=True))),
    ("snapshot/compacted-negative", working(summary_value=summary(turns=-1))),
    ("snapshot/compacted-huge", working(summary_value=summary(turns=10 ** 30))),
    ("snapshot/summary-text-too-long", working(summary_value=summary(text="x" * 4001))),
    ("snapshot/summary-missing", {k: v for k, v in working().items() if k != "summary"}),
    ("snapshot/summary-null", working(summary_value=None, extra={"summary": None})),
    ("snapshot/state-extra-key", working(state_value={**state(), "approved": True})),
    ("snapshot/state-missing-key", working(state_value={"goal": ""})),
    ("snapshot/recent-not-list", working(extra={"recent_turns": {}})),
    ("snapshot/session-not-str", working(extra={"session_id": 5})),
    ("snapshot/not-object", [1, 2]),
    ("snapshot/warnings-filter", working(warnings=[1, "a", True, "b", None],
                                         recent=[{"question": 1, "answer": 2, "status": None,
                                                  "truncated": 0}, "plain",
                                                 {"report": "r", "run_id": "id"}],
                                         extra={"extra": {"kept": [1, 2]}})),
    ("snapshot/warnings-over-20", working(warnings=[f"w{i}" for i in range(25)])),
    ("snapshot/warnings-not-list", working(extra={"warnings": "x"})),
    ("snapshot/state-key-order-preserved", working(
        state_value={"next_steps": ["n"], "goal": "g", "constraints": ["c"], "decisions": [],
                     "completed": [], "open_questions": []})),
]:
    CASES.append(case(name, "snapshot", value=memory))

for name, value in [
    ("valid-state/valid", state(goal="g", constraints=["a"])),
    ("valid-state/goal-1000", state(goal="x" * 1000)),
    ("valid-state/goal-1001", state(goal="x" * 1001)),
    ("valid-state/items-8", state(constraints=["x"] * 8)),
    ("valid-state/items-9", state(constraints=["x"] * 9)),
    ("valid-state/item-300", state(decisions=["x" * 300])),
    ("valid-state/item-301", state(decisions=["x" * 301])),
    ("valid-state/extra-key", {**state(), "approved": True}),
    ("valid-state/missing-key", {"goal": ""}),
    ("valid-state/not-object", "x"),
    ("valid-state/goal-int", state(goal=5)),
    ("valid-state/list-ints", state(completed=[1])),
]:
    CASES.append(case(name, "valid_state", state=value))

CASES.append(case("empty/fresh", "empty_memory", run_id="fresh", now=NOW))
CASES.append(case("empty/parent", "empty_memory", run_id="child", parent_run_id="parent", now=NOW))
CASES.append(case("empty/empty-parent-string", "empty_memory", run_id="child", parent_run_id="", now=NOW))

# --- prepare_memory -------------------------------------------------------------------
CASES.append(prepare("prepare/short-previous-dict", {}, run_id="new", parent_run_id=None,
                     previous={"answer": "旧回答"}))
CASES.append(prepare("prepare/fresh-no-previous", {}, run_id="fresh", parent_run_id=None))
CASES.append(prepare("prepare/previous-string", {}, run_id="new", parent_run_id=None,
                     previous="旧文本"))
CASES.append(prepare("prepare/previous-number", {}, run_id="new", parent_run_id=None,
                     previous=5))
CASES.append(prepare("prepare/previous-empty-list", {}, run_id="new", parent_run_id=None,
                     previous=[]))
CASES.append(prepare("prepare/previous-empty-string", {}, run_id="new", parent_run_id=None,
                     previous=""))
CASES.append(prepare("prepare/previous-null", {}, run_id="new", parent_run_id=None,
                     previous=None))
CASES.append(prepare("prepare/previous-parent-empty-string-uses-previous", {}, run_id="new",
                     parent_run_id="", previous={"answer": "旧回答"}))

overflow_turns = [
    {"run_id": str(i), "question": "早期项目目标" if i == 0 else f"问题{i}",
     "answer": rep("甲", 5000)}
    for i in range(4)
]
CASES.append(prepare("prepare/overflow-four-turns", {}, run_id="new", parent_run_id=None,
                     previous=overflow_turns))
CASES.append(case("compact/overflow-four-turns", "compact_input",
                  working=working("new", state_value=state()),
                  overflow=overflow_turns[:2]))

oversize = {"question": "保留问题",
            "answer": cat("开头锚点", rep("中", 30000), "末尾锚点")}
CASES.append(prepare("prepare/oversize-single-turn", {}, run_id="new", parent_run_id=None,
                     previous=oversize))

CASES.append(prepare("prepare/control-characters", {}, run_id="new", parent_run_id=None,
                     previous={"question": rep("\u0000", 10000),
                               "answer": rep("\n", 30000)}))

hundred_previous = [{"question": f"问题{i}", "answer": "答"} for i in range(105)]
CASES.append(prepare("prepare/previous-over-100", {}, run_id="new", parent_run_id=None,
                     previous=hundred_previous))
CASES.append(prepare("prepare/previous-exactly-100", {}, run_id="new", parent_run_id=None,
                     previous=hundred_previous[:100]))

root_snapshot = working("root", state_value=state("目标", decisions=["使用合成数据"]))
root_snapshot["recent_turns"] = [{"run_id": "root", "question": "第一问", "answer": "第一答",
                                  "status": "completed"}]
CASES.append(prepare("prepare/snapshot-branch-a", rows(row("root", snapshot=root_snapshot)),
                     run_id="branch-a", parent_run_id="root", previous={"answer": "错误分支"}))
CASES.append(prepare("prepare/snapshot-branch-b", rows(row("root", snapshot=root_snapshot)),
                     run_id="branch-b", parent_run_id="root"))
CASES.append(prepare("prepare/chain-a-to-b", rows(row("a", "b"), row("b")), run_id="new",
                     parent_run_id="a"))
CASES.append(prepare("prepare/chain-cycle", rows(row("a", "b"), row("b", "a")), run_id="new",
                     parent_run_id="a"))
CASES.append(prepare("prepare/chain-missing", {}, run_id="new", parent_run_id="missing"))
many_rows = rows(*[row(str(i), str(i + 1)) for i in range(101)])
CASES.append(prepare("prepare/chain-over-100", many_rows, run_id="new", parent_run_id="0"))
exact_rows = rows(*[row(str(i), str(i + 1) if i < 99 else None) for i in range(100)])
CASES.append(prepare("prepare/chain-exactly-100-no-limit-warning", exact_rows, run_id="new",
                     parent_run_id="0"))

invalid_snapshot = working("old", state_value=state(decisions=["无效" * 301]))
CASES.append(prepare("prepare/invalid-snapshot-recovers",
                     rows(row("old", snapshot=invalid_snapshot)), run_id="new",
                     parent_run_id="old"))

snapshot_zero_turns = working("never-used", state_value=state("snap", decisions=["d1"]))
CASES.append(prepare("prepare/snapshot-session-id-equals-run-id",
                     rows(row("parent1", "parent2"),
                          row("parent2", snapshot=snapshot_zero_turns)),
                     run_id="never-used", parent_run_id="parent1"))

CASES.append(prepare("prepare/row-report-missing", rows(row("p", report_marker="__absent__")),
                     run_id="new", parent_run_id="p"))
CASES.append(prepare("prepare/row-report-null", rows(row("p", report_marker=None)), run_id="new",
                     parent_run_id="p"))
CASES.append(prepare("prepare/row-missing-id-key",
                     rows(row("p", row_extra={}, snapshot=None)),
                     run_id="new", parent_run_id="p"))
# A row without an `id` column raises KeyError('id') after the get_run try/except.
broken_row = {"question": "q", "status": "completed", "result": {}}
CASES.append(prepare("prepare/row-missing-id", {"p": broken_row}, run_id="new",
                     parent_run_id="p"))
CASES.append(prepare("prepare/chain-snapshot-invalid-then-parent",
                     rows(row("p1", "p2"),
                          row("p0", snapshot=invalid_snapshot),
                          row("p2", snapshot=invalid_snapshot)),
                     run_id="new", parent_run_id="p1"))

# --- compact_input --------------------------------------------------------------------
CASES.append(case("compact/fits-small", "compact_input",
                  working=working("new"), overflow=[{"run_id": "old", "question": "q", "answer": "a"}]))
escaped_summary_working = working(
    "new", summary_value=summary(cat("摘要头", rep("\u0000", 3990), "摘要尾")))
CASES.append(case("compact/escaped-controls-one-turn", "compact_input",
                  working=escaped_summary_working,
                  overflow=[{"question": "问题", "answer": "回答"}]))
CASES.append(case("compact/escaped-controls-100-turns", "compact_input",
                  working=escaped_summary_working,
                  overflow=[{"run_id": str(i), "question": "问题",
                             "answer": rep("\u0000", 4000)}
                            for i in range(100)]))
long_working = working("new", summary_value=summary(cat("最早摘要", rep("旧", 3990))))
CASES.append(case("compact/long-100-turns", "compact_input", working=long_working,
                  overflow=[{"run_id": str(i),
                             "question": "早期目标" if i == 0 else rep("\u0000", 10000),
                             "answer": rep("甲", 50000)} for i in range(100)]))
CASES.append(case("compact/no-overflow-escaped-summary", "compact_input",
                  working=escaped_summary_working, overflow=[]))
CASES.append(case("compact/empty-summary-many-turns", "compact_input",
                  working=working("new"),
                  overflow=[{"run_id": f"r{i}", "question": "q" * 100, "answer": "a" * 200}
                            for i in range(30)]))
CASES.append(case("compact/raw-turns-key-order", "compact_input", working=working("new"),
                  overflow=[{"status": "completed", "answer": "a", "question": "q", "run_id": "r"},
                            {"run_id": "x"}]))
CASES.append(case("compact/summary-missing", "compact_input",
                  working={k: v for k, v in working("new").items() if k != "summary"},
                  overflow=[]))

# --- apply_summary --------------------------------------------------------------------
for name, args in [
    ("apply/model-empty-overflow", dict(working=working("new"), overflow=[], text="ok")),
    ("apply/model-with-overflow", dict(working=working("new"),
                                       overflow=[{"run_id": "old"}, {"run_id": 7}], text="ok")),
    ("apply/extractive", dict(working=working("new", summary_value=summary("old", "model", 3, "x")),
                              overflow=[{"run_id": None}], text="later", method="extractive")),
    ("apply/compacted-huge-int", dict(working=working("new", summary_value=summary(turns=10 ** 30)),
                                      overflow=[{"run_id": "a"}] * 3, text="ok")),
    ("apply/text-whitespace", dict(working=working("new"), overflow=[], text="   ")),
    ("apply/text-info-separator", dict(working=working("new"), overflow=[], text="\u001c")),
    ("apply/text-whitespace-plus-info-separator", dict(working=working("new"), overflow=[],
                                                       text="a\u001c")),
    ("apply/text-4000", dict(working=working("new"), overflow=[], text="x" * 4000)),
    ("apply/text-4001", dict(working=working("new"), overflow=[], text="x" * 4001)),
    ("apply/text-empty", dict(working=working("new"), overflow=[], text="")),
    ("apply/method-invalid", dict(working=working("new"), overflow=[], text="ok", method="human")),
    ("apply/overflow-item-int", dict(working=working("new"), overflow=[5], text="ok")),
    ("apply/overflow-item-missing-run-id", dict(working=working("new"),
                                                overflow=[{"question": "q"}], text="ok")),
]:
    CASES.append(case(name, "apply_summary", **args))

# --- fallback_summary -----------------------------------------------------------------
fallback_turns = [{"run_id": str(i), "question": "早期约束" if i == 0 else "后续",
                   "answer": rep("答", 3000)} for i in range(100)]
CASES.append(case("fallback/100-turns", "fallback_summary", working=working("new"),
                  overflow=fallback_turns))
CASES.append(case("fallback/with-existing-summary", "fallback_summary",
                  working=working("new", summary_value=summary("旧摘要", "model", 2)),
                  overflow=fallback_turns))
CASES.append(case("fallback/21-turns-first10-last10", "fallback_summary", working=working("new"),
                  overflow=[{"run_id": f"r{i}", "question": f"q{i}", "answer": f"a{i}"}
                            for i in range(21)]))
CASES.append(case("fallback/20-turns-all", "fallback_summary", working=working("new"),
                  overflow=[{"run_id": f"r{i}", "question": f"q{i}", "answer": f"a{i}"}
                            for i in range(20)]))
CASES.append(case("fallback/empty-overflow", "fallback_summary",
                  working=working("new", summary_value=summary("旧摘要")), overflow=[]))
CASES.append(case("fallback/no-run-id", "fallback_summary", working=working("new"),
                  overflow=[{"question": "q", "answer": "a"}]))
CASES.append(case("fallback/empty-run-id", "fallback_summary", working=working("new"),
                  overflow=[{"run_id": "", "question": "q", "answer": "a"}]))
CASES.append(case("fallback/number-run-id", "fallback_summary", working=working("new"),
                  overflow=[{"run_id": 9, "question": "q", "answer": "a"}]))
CASES.append(case("fallback/final-truncation-4000", "fallback_summary",
                  working=working("new", summary_value=summary(rep("旧", 1400))),
                  overflow=[{"run_id": "r" * 100, "question": rep("q", 200),
                             "answer": rep("a", 200)}
                            for _ in range(20)]))
CASES.append(case("fallback/one-turn-long", "fallback_summary", working=working("new"),
                  overflow=[{"run_id": "r", "question": rep("问", 5000),
                             "answer": rep("答", 5000)}]))
CASES.append(case("fallback/summary-missing", "fallback_summary",
                  working={k: v for k, v in working("new").items() if k != "summary"},
                  overflow=[]))

# --- finalize_memory ------------------------------------------------------------------
CASES.append(case("finalize/fresh", "finalize_memory", working=working("new"), run_id="new",
                  question="当前问题", report=rep("长", 30000), status="partial", now=NOW))
CASES.append(case("finalize/from-compacted", "finalize_memory",
                  working=working("old", parent="p", summary_value=summary("摘要", "model", 2, "p"),
                                  state_value=state("目标", next_steps=["x"])),
                  run_id="old", question="问", report="答", status="completed",
                  now="2026-12-21T01:02:03.004500+00:00"))
CASES.append(case("finalize/recent-not-list", "finalize_memory",
                  working=working("new", extra={"recent_turns": "x"}), run_id="new",
                  question="q", report="a", status="completed", now=NOW))
CASES.append(case("finalize/recent-missing", "finalize_memory",
                  working={k: v for k, v in working("new").items() if k != "recent_turns"},
                  run_id="new", question="q", report="a", status="completed", now=NOW))
CASES.append(case("finalize/working-not-object", "finalize_memory", working="x", run_id="new",
                  question="q", report="a", status="completed", now=NOW))

# --- render_memory --------------------------------------------------------------------
CASES.append(case("render/empty", "render_memory", working=working("run-1")))
CASES.append(case("render/full-sample", "render_memory", working=working(
    "run-1", parent="parent-1",
    summary_value=summary("摘要😀\n第二行", "model", 2, "p"),
    state_value=state("目标", constraints=["a", "b"], decisions=[], completed=["完成"],
                      open_questions=["待定"], next_steps=["下一步"]),
    recent=[{"run_id": "run-1", "question": "q", "answer": "a", "status": "completed"}],
    warnings=["w1"], extra={"run_status": "partial"})))
CASES.append(case("render/empty-goal-and-lists", "render_memory", working=working("r")))
CASES.append(case("render/non-matching-state-order", "render_memory", working=working(
    "r", state_value={"next_steps": ["n"], "goal": "g", "constraints": ["c"], "decisions": [],
                      "completed": [], "open_questions": []})))
CASES.append(case("render/huge-compacted-turns", "render_memory",
                  working=working("r", summary_value=summary(turns=10 ** 30))))
CASES.append(case("render/session-not-str", "render_memory",
                  working=working("r", extra={"session_id": 5})))
CASES.append(case("render/goal-int", "render_memory",
                  working=working("r", state_value=state(goal=5))))
CASES.append(case("render/state-list-int", "render_memory",
                  working=working("r", state_value=state(completed=[1]))))

# --- atomic_write ---------------------------------------------------------------------
CASES.append(case("atomic-write/content", "atomic_write", content="# 标题\nline2\n"))
CASES.append(case("atomic-write/empty", "atomic_write", content=""))

# --- clean ----------------------------------------------------------------------------
CASES.append(case("clean/secrets-and-sk-token", "clean",
                  value={"text": "llm-secret-key-123456 feishu-secret-abcdef "
                                 "sk-AbCdEfGhIjKlMnOp1234",
                         "short": "sk-12345678901", "greedy": "sk-sk-abcdefghijkl",
                         "unicode": "前缀 sk-中文"},
                  secrets=["llm-secret-key-123456", "feishu-secret-abcdef"]))
CASES.append(case("clean/no-secrets-sk-token-only", "clean",
                  value={"text": "sk-AbCdEfGhIjKlMnOp1234", "plain": "keep"},
                  secrets=["", ""]))

# --- export_memory --------------------------------------------------------------------
def export_working(run_id="run-ok", **kwargs):
    memory = working(run_id, **kwargs)
    memory["recent_turns"] = [{"run_id": run_id, "question": "问题", "answer": "回答",
                               "status": "completed"}]
    return memory


def export(name, run_id="run-ok", runs=None, secrets=None, steps=None):
    arguments = {"run_id": run_id, "runs": runs or []}
    if secrets is not None:
        arguments["secrets"] = secrets
    if steps is not None:
        arguments["steps"] = steps
    CASES.append(case(name, "export_memory", **arguments))


base_working = export_working("run-ok", state_value=state("测试目标", decisions=["d"],
                                                         constraints=["c1", "c2"]),
                              summary_value=summary("摘要", "model", 2, "old"))
export("export/ok", runs=[{"id": "run-ok", "question": "问题", "result": {"working_memory": base_working}}],
       secrets=["", ""])
export("export/ok-with-sk-token",
       runs=[{"id": "run-ok", "question": "问题",
              "result": {"working_memory": export_working(
                  "run-ok", state_value=state("sk-AbCdEfGhIjKlMnOp1234"))}}],
       secrets=["", ""])
redact_working = export_working(
    "run-redact", state_value=state("test-secret-value", constraints=["channel-test-secret"]),
    summary_value=summary("摘要含 test-secret-value 与 sk-ZzYyXxWwVvUuTtSsRrQq", "model", 1, "r"))
export("export/redacts-secrets-and-sk-token",
       runs=[{"id": "run-redact", "question": "问题",
              "result": {"report": "channel-test-secret", "working_memory": redact_working}}],
       run_id="run-redact", secrets=["test-secret-value", "channel-test-secret"])
export("export/failure-at-second-replace-retry",
       runs=[{"id": "run-ok", "question": "问题", "result": {"working_memory": base_working}}],
       secrets=["", ""],
       steps=[{"op": "export", "fail_at": [2]}, {"op": "export"}])
export("export/failure-at-first-replace",
       runs=[{"id": "run-ok", "question": "问题", "result": {"working_memory": base_working}}],
       secrets=["", ""],
       steps=[{"op": "export", "fail_at": [1]}])
export("export/failure-both-replaces",
       runs=[{"id": "run-ok", "question": "问题", "result": {"working_memory": base_working}}],
       secrets=["", ""],
       steps=[{"op": "export", "fail_at": [1, 2]}])
export("export/tamper-then-rebuild",
       runs=[{"id": "run-ok", "question": "问题", "result": {"working_memory": base_working}}],
       secrets=["", ""],
       steps=[{"op": "export"},
              {"op": "tamper", "content": '{"state":{"goal":"手动篡改"}}'},
              {"op": "export"}])
export("export/old-record-without-memory",
       runs=[{"id": "run-old", "question": "旧记录", "result": {"report": "历史回答"}}],
       run_id="run-old")
export("export/null-working-memory",
       runs=[{"id": "run-old", "question": "旧记录",
              "result": {"working_memory": None}}],
       run_id="run-old")
export("export/invalid-working-memory",
       runs=[{"id": "run-bad", "question": "问题",
              "result": {"working_memory": {"schema_version": 1}}}],
       run_id="run-bad")
export("export/missing-run", runs=[], run_id="run-missing")
export("export/valid-id-chars", run_id="run_1-2",
       runs=[{"id": "run_1-2", "question": "问题", "result": {"working_memory": export_working("run_1-2")}}])
for index, bad_id in enumerate(["../escape", "a/b", "a\\b", ".", "", "a" * 101, "中文", " run"]):
    export(f"export/reject-invalid-id-{index}", run_id=bad_id)

warnings_working = export_working("run-warn", warnings=[f"运行警告{i}" for i in range(25)])
warnings_working["recent_turns"][0]["truncated"] = False
export("export/warnings-over-20-and-truncated-false",
       runs=[{"id": "run-warn", "question": "问题", "result": {"working_memory": warnings_working}}],
       run_id="run-warn")

extra_working = working("run-extra", state_value={"next_steps": ["n"], "goal": "g",
                                                  "constraints": ["c"], "decisions": [],
                                                  "completed": [], "open_questions": []},
                        summary_value=summary("摘要", "model", 3, "x"))
extra_working["extra_key"] = {"float": 1.5, "sci": 1e16, "flag": True, "none": None,
                              "list": [1, "a"], "bigger": 10 ** 18}
extra_working["recent_turns"] = [{"run_id": "run-extra", "question": "问题", "answer": "回答",
                                  "status": "completed", "truncated": False}]
export("export/extra-keys-and-state-order",
       runs=[{"id": "run-extra", "question": "问题", "result": {"working_memory": extra_working}}],
       run_id="run-extra")


def main():
    target = HERE / "fixtures" / "cases.json"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(CASES, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(f"wrote {len(CASES)} cases to {target}")


if __name__ == "__main__":
    main()
