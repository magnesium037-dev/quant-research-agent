"""Bounded session memory; SQLite records remain the recovery source."""
import copy
import json
import os
import re
import tempfile
from datetime import datetime, timezone
from pathlib import Path

RECENT_BUDGET = 12000
SUMMARY_LIMIT = 4000
COMPACT_INPUT_BUDGET = 24000
MAX_CHAIN = 100
STATE_PROPERTIES = {
    "goal": {"type": "string", "maxLength": 1000},
    **{key: {"type": "array", "maxItems": 8,
             "items": {"type": "string", "maxLength": 300}}
       for key in ("constraints", "decisions", "completed", "open_questions", "next_steps")},
}


def _now():
    return datetime.now(timezone.utc).isoformat()


def _json(value):
    # Match agent.encoded's spacing so its context has the same character bound.
    return json.dumps(value, ensure_ascii=False, allow_nan=False)


def empty_memory(run_id, parent_run_id=None):
    return {"schema_version": 1, "session_id": run_id, "run_id": run_id,
            "parent_run_id": parent_run_id, "updated_at": _now(), "run_status": "running",
            "summary": {"text": "", "method": "none", "compacted_turns": 0},
            "state": {key: "" if key == "goal" else [] for key in STATE_PROPERTIES},
            "recent_turns": [], "warnings": []}


def _valid_state(state):
    if not isinstance(state, dict) or set(state) != set(STATE_PROPERTIES):
        return False
    if not isinstance(state["goal"], str) or len(state["goal"]) > 1000:
        return False
    return all(isinstance(state[key], list) and len(state[key]) <= 8 and
               all(isinstance(item, str) and len(item) <= 300 for item in state[key])
               for key in STATE_PROPERTIES if key != "goal")


def _turn(item):
    if not isinstance(item, dict):
        return {"question": "", "answer": str(item)}
    turn = {"question": str(item.get("question", "")),
            "answer": str(item.get("answer", item.get("report", "")))}
    for key in ("run_id", "status"):
        if item.get(key) is not None:
            turn[key] = str(item[key])[:100]
    if item.get("truncated"):
        turn["truncated"] = True
    return turn


def _excerpt(text, limit):
    if len(text) <= limit:
        return text
    marker = "\n[已截断，原文见运行记录]\n"
    room = max(0, limit - len(marker))
    return text[:(room + 1) // 2] + marker + (text[-(room // 2):] if room // 2 else "")


def _excerpt_turn(turn, budget):
    result = dict(turn, truncated=True)
    question_limit, answer_limit = min(len(turn["question"]), budget // 3), budget // 2
    while True:
        result["question"] = _excerpt(turn["question"], question_limit)
        result["answer"] = _excerpt(turn["answer"], answer_limit)
        if len(_json([result])) <= budget:
            return result
        if question_limit == answer_limit == 0:
            # Fixed metadata can dominate unusually small per-turn input budgets.
            return {"question": "", "answer": "", "truncated": True}
        question_limit = max(0, int(question_limit * .7) - 1)
        answer_limit = max(0, int(answer_limit * .7) - 1)


def _snapshot(value):
    if (not isinstance(value, dict) or value.get("schema_version") != 1 or
            not isinstance(value.get("session_id"), str) or
            not _valid_state(value.get("state")) or
            not isinstance(value.get("recent_turns"), list)):
        raise ValueError("会话状态格式无效，已从运行原文恢复")
    summary = value.get("summary", {})
    if (not isinstance(summary, dict) or not isinstance(summary.get("text"), str) or
            len(summary["text"]) > SUMMARY_LIMIT or
            type(summary.get("compacted_turns")) is not int or summary["compacted_turns"] < 0):
        raise ValueError("会话摘要格式无效，已从运行原文恢复")
    result = copy.deepcopy(value)
    result["recent_turns"] = [_turn(item) for item in value["recent_turns"]]
    warnings = value.get("warnings", [])
    result["warnings"] = [item for item in warnings if isinstance(item, str)][-20:] if isinstance(warnings, list) else []
    return result


def prepare_memory(store, run_id, parent_run_id=None, previous=None):
    """Inherit only the selected lineage, then move oldest turns out of context."""
    working = empty_memory(run_id, parent_run_id)
    warnings, newer = [], []
    if parent_run_id:
        cursor, seen = parent_run_id, set()
        for _ in range(MAX_CHAIN):
            if cursor in seen:
                warnings.append("历史父链存在环路，恢复在环路前停止")
                break
            seen.add(cursor)
            try:
                row = store.get_run(cursor)
            except (ValueError, KeyError, AttributeError):
                warnings.append("历史父记录缺失，恢复在缺失处停止")
                break
            payload = row.get("result") if isinstance(row.get("result"), dict) else {}
            if payload.get("working_memory") is not None:
                try:
                    working = _snapshot(payload["working_memory"])
                    break
                except ValueError as exc:
                    warnings.append(str(exc))
            newer.append({"run_id": row["id"], "question": row["question"],
                          "answer": payload.get("report", ""), "status": row["status"]})
            cursor = payload.get("parent_run_id")
            if not cursor:
                break
        else:
            warnings.append("历史父链超过100轮恢复上限，更早记录可按ID召回")
        if newer:
            if working["session_id"] == run_id:
                working["session_id"] = newer[-1]["run_id"]
            working["recent_turns"].extend(reversed(newer))
    else:
        items = previous if isinstance(previous, list) else [previous] if previous else []
        if len(items) > MAX_CHAIN:
            warnings.append("传入历史超过100轮恢复上限，更早记录未载入")
        working["recent_turns"] = [_turn(item) for item in items[-MAX_CHAIN:]]
    working.update(run_id=run_id, parent_run_id=parent_run_id, updated_at=_now(), run_status="running")
    turns, retained, overflow = working["recent_turns"], [], []
    for index in range(len(turns) - 1, -1, -1):
        candidate = [turns[index]] + retained
        if len(_json(candidate)) > RECENT_BUDGET:
            overflow = turns[:index + 1]
            if not retained:
                retained = [_excerpt_turn(turns[index], RECENT_BUDGET)]
                warnings.append("最近单轮超过上下文预算，保留带截断标记的摘录")
            break
        retained = candidate
    working["recent_turns"] = retained
    working["warnings"] = list(dict.fromkeys(working["warnings"] + warnings))[-20:]
    return working, overflow


def compact_input(working, overflow):
    """Build valid bounded JSON, retaining old-summary and turn provenance."""
    result = {"old_summary": working["summary"]["text"], "old_turns": copy.deepcopy(overflow),
              "total_turns": len(overflow), "truncated": False}
    if len(_json(result)) <= COMPACT_INPUT_BUDGET:
        return result
    result["truncated"] = True
    # A 4000-character summary can consume 24000 JSON characters when escaped.
    # Keep room for turn provenance even for those valid but unusual summaries.
    summary_limit = len(result["old_summary"])
    while len(_json(result["old_summary"])) > COMPACT_INPUT_BUDGET // 2:
        summary_limit = summary_limit * 3 // 4
        result["old_summary"] = _excerpt(working["summary"]["text"], summary_limit)
    # Distribute the available space so early questions survive alongside later ones.
    per_turn = max(120, (COMPACT_INPUT_BUDGET - len(_json(result["old_summary"])) - 300) // max(1, len(overflow)))
    result["old_turns"] = [_excerpt_turn(_turn(turn), per_turn) for turn in overflow]
    while len(_json(result)) > COMPACT_INPUT_BUDGET:
        if len(result["old_turns"]) > 2:
            del result["old_turns"][len(result["old_turns"]) // 2]
        else:
            result["old_turns"] = [_excerpt_turn(turn, 1000) for turn in result["old_turns"]]
            break
    return result


def apply_summary(working, overflow, text, method="model"):
    if not isinstance(text, str) or not text.strip() or len(text) > SUMMARY_LIMIT:
        raise ValueError("摘要须为1–4000字符")
    if method not in ("model", "extractive"):
        raise ValueError("无效摘要方法")
    working["summary"] = {"text": text, "method": method,
                          "compacted_turns": working["summary"]["compacted_turns"] + len(overflow),
                          "last_compacted_run_id": overflow[-1].get("run_id") if overflow else None}
    return working


def fallback_summary(working, overflow):
    header = "[摘录回退，已截断；仅作会话线索，原文见运行记录]\n"
    parts = []
    if working["summary"]["text"]:
        parts.append("此前摘要：" + _excerpt(working["summary"]["text"], 1400))
    room = SUMMARY_LIMIT - len(header) - sum(len(part) + 1 for part in parts)
    selected = overflow if len(overflow) <= 20 else overflow[:10] + overflow[-10:]
    limit = max(60, room // max(1, len(selected)) - 40)
    for turn in selected:
        turn = _turn(turn)
        parts.append("运行 " + turn.get("run_id", "未留档") + "\n问题：" +
                     _excerpt(turn["question"], limit // 2) + "\n回答：" + _excerpt(turn["answer"], limit // 2))
    return (header + "\n".join(parts))[:SUMMARY_LIMIT]


def finalize_memory(working, run_id, question, report, status):
    result = copy.deepcopy(working)
    result.update(run_id=run_id, updated_at=_now(), run_status=status)
    result["recent_turns"].append({"run_id": run_id, "question": question, "answer": report, "status": status})
    return result


def render_memory(working):
    labels = {"goal": "目标", "constraints": "约束", "decisions": "已作决策", "completed": "已完成事项",
              "open_questions": "未决问题", "next_steps": "下一步"}
    lines = ["# 会话记忆", "", "这是会话线索与可修订状态；长期记忆仍须单独批准。", "",
             f"会话：{working['session_id']}；运行：{working['run_id']}；状态：{working['run_status']}", "",
             "## 滚动摘要", "", working["summary"]["text"] or "暂无压缩摘要", "",
             f"方法：{working['summary']['method']}；累计压缩轮次：{working['summary']['compacted_turns']}", "",
             "## 工作状态", ""]
    for key, label in labels.items():
        value = working["state"][key]
        lines.append(f"- {label}：" + ("；".join(value) if isinstance(value, list) else value or "未设置"))
    lines.extend(["", "## 恢复与维护", "", "SQLite 为恢复依据。两份导出如有差异，用 memory export RUN_ID 从原记录重建；不直接导入编辑后的导出文件。", "",
                  "## 完整状态 JSON", "", "```json", json.dumps(working, ensure_ascii=False, indent=2, allow_nan=False), "```", ""])
    return "\n".join(lines)


def _atomic_write(path, content):
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", newline="\n", dir=path.parent,
                                         prefix=".memory-", suffix=".tmp", delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(content)
        os.replace(temporary, path)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def export_memory(store, run_id):
    if not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,100}", run_id):
        raise ValueError("无效的运行 ID")
    row = store.get_run(run_id)
    value = (row.get("result") or {}).get("working_memory")
    if value is None:
        raise ValueError("这条旧记录没有会话状态")
    from .agent import clean
    _snapshot(value)  # Validate without exporting the normalization used on restore.
    working = clean(copy.deepcopy(value))
    folder = Path(store.home).resolve() / "memory"
    folder.mkdir(parents=True, exist_ok=True)
    paths = {"json": folder / f"{run_id}.json", "text": folder / f"{run_id}.md"}
    _atomic_write(paths["json"], json.dumps(working, ensure_ascii=False, indent=2, allow_nan=False) + "\n")
    _atomic_write(paths["text"], render_memory(working))
    return {kind: str(path) for kind, path in paths.items()}
