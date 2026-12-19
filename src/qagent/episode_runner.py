"""Run and export complete research opportunities through the bounded agent."""

import json
from pathlib import Path

from .episode import episode_trajectory, observe_episode
from .memory import _atomic_write
from .trajectory import assess_episode, render_episode


QUESTION = (
    "围绕绑定机会完成当前时点的研究与交易判断。实际调查官方材料并计算当时行情，"
    "解释证据与具体假设的联系，比较至少三个备选行动；自主决定买、增、减、卖、持有或等待。"
    "持仓期间对照此前判断与退出条件，写清新信息改变了什么。"
    "通过episode_decide只推进本时点一次；公开解释可以引用实际工具数值。"
)
REVIEW_QUESTION = (
    "读取已结束机会的程序结果与预登记反事实，逐项复盘初始假设、实际调查、入场、"
    "持仓修订和退出。比较实际路径与现金/买持/延迟入场/固定策略，区分依据、运气和执行误差。"
    "通过episode_submit_review保存公开复盘，不改写早先记录或程序数值。"
)


def run_episode(store, episode_id, steps=60, *, client=None, model=None, on_progress=None,
                include_review=True, continue_after_partial=False, stream=False):
    if type(steps) is not int or not 1 <= steps <= 150:
        raise ValueError("steps must be an integer in 1..150")
    from .agent import run_research

    runs, errors, generated = [], [], 0
    for _ in range(steps):
        before = observe_episode(store.home, episode_id)
        if before["status"] == "completed":
            break
        result = run_research(QUESTION, store, client=client, model=model, on_progress=on_progress,
                              episode_session_id=episode_id, stream=stream)
        own_rows = [item["last_step"] for item in result.get("episode_steps", [])
                    if item.get("last_step", {}).get("generation", {}).get("run_id") == result["run_id"]]
        runs.append({"run_id": result["run_id"], "status": result["status"], "phase": "decision"})
        if not own_rows:
            errors.append("本轮未执行新决策，保留调查和失败，停止自动推进。")
            break
        generated += len(own_rows)
        if on_progress:
            on_progress("episode_decision", {"episode_id": episode_id, "run_id": result["run_id"],
                "as_of": own_rows[0]["as_of"], "action": own_rows[0]["decision"]["action"],
                "status": result["status"]})
        if result["status"] != "completed":
            errors.append("决策已执行并保存，但运行含缺口；已推进日不会重做。")
            if not continue_after_partial:
                break
    current = observe_episode(store.home, episode_id)
    trajectory = episode_trajectory(store.home, episode_id)
    if include_review and current["status"] == "completed" and not trajectory.get("review"):
        result = run_research(REVIEW_QUESTION, store, client=client, model=model, on_progress=on_progress,
                              episode_session_id=episode_id, stream=stream)
        runs.append({"run_id": result["run_id"], "status": result["status"], "phase": "review"})
        if result["status"] != "completed":
            errors.append("结果与反事实复盘尚未完整保存。")
    trajectory = episode_trajectory(store.home, episode_id)
    return {"status": "partial" if errors else "completed", "episode_id": episode_id,
            "generated_steps": generated, "episode_status": current["status"], "runs": runs,
            "errors": errors, "assessment": assess_episode(trajectory)}


def export_episode(home, episode_id):
    from .agent import clean
    trajectory = clean(episode_trajectory(home, episode_id))
    folder = Path(home).resolve() / "episode_exports"
    folder.mkdir(parents=True, exist_ok=True)
    paths = {"trajectory": folder / f"{episode_id}.json", "report": folder / f"{episode_id}.md",
             "assessment": folder / f"{episode_id}-assessment.json"}
    assessment = assess_episode(trajectory)
    _atomic_write(paths["trajectory"], json.dumps(trajectory, ensure_ascii=False, indent=2, allow_nan=False) + "\n")
    _atomic_write(paths["report"], render_episode(trajectory))
    _atomic_write(paths["assessment"], json.dumps(assessment, ensure_ascii=False, indent=2, allow_nan=False) + "\n")
    return {"episode_id": episode_id, "paths": {key: str(value) for key, value in paths.items()},
            "assessment": assessment}
