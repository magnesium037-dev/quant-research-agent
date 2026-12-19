"""Bounded orchestration of one existing research agent over a paper account."""

from .paper import status_session


def run_session(store, session_id, steps=1, *, client=None, model=None, on_progress=None):
    """Generate at most 150 sequential decisions; never substitute a fake model."""
    if type(steps) is not int or not 1 <= steps <= 150:
        raise ValueError("steps must be an integer in 1..150")
    from .agent import run_research

    runs, generated, errors = [], 0, []
    for _ in range(steps):
        before = status_session(store.home, session_id)
        if before.get("status") == "completed":
            break
        result = run_research(
            "请完成当前虚拟盘的一次决策：先查看当时可见行情、账户和程序方案，"
            "按需检索当时之前的历史案例，再选择 execute 或 hold。"
            "给出简短公开决策理由、关键反证和失效条件。只推进一次，"
            "完成后说明程序实际记录的结果；不要查询当前新闻或市场。",
            store, client=client, model=model, on_progress=on_progress,
            paper_session_id=session_id,
        )
        runs.append({"run_id": result["run_id"], "status": result["status"]})
        after = status_session(store.home, session_id)
        # A successful paper step changes the observed date, even if the agent's
        # subsequent explanation fails validation. Do not retry that day.
        last_step = after.get("last_step") or {}
        generation = last_step.get("generation") or {}
        advanced = (before.get("observation", {}).get("as_of") != after.get("observation", {}).get("as_of")
                    and last_step.get("advanced", True)
                    and (not generation or generation.get("run_id") == result["run_id"]))
        if not advanced:
            errors.append("Agent did not advance the paper account; stopped without inventing a decision.")
            break
        generated += 1
        if result["status"] != "completed":
            errors.append("The paper step was saved but the research run was incomplete; stopped for review.")
            break
    return {"status": "partial" if errors else "completed", "session_id": session_id,
            "requested_steps": steps, "generated_steps": generated, "runs": runs,
            "errors": errors, "account": status_session(store.home, session_id)}
