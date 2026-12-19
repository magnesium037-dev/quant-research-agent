"""Public decision contracts and auditable, episode-level research reports.

These checks establish provenance, time order and lifecycle coverage.  They do
not grade financial judgement, infer private model reasoning, or approve memory.
"""

from copy import deepcopy
from datetime import datetime, time, timezone, timedelta
import json
import math


ACTIONS = ("buy", "increase", "reduce", "sell", "hold", "wait")
THESIS_STATES = ("new", "supported", "weakened", "invalidated", "unchanged")
ORIGINS = ("model_run", "historical_reconstruction", "synthetic_test")
_DECISION_KEYS = {"action", "symbol", "target_weight", "reasoning_summary", "hypothesis",
                  "evidence_ids", "metric_refs", "alternatives", "risk_plan", "management", "uncertainties"}


def _object(value, required, optional=(), label="object"):
    if not isinstance(value, dict) or set(value) - set(required) - set(optional) or set(required) - set(value):
        raise ValueError(f"{label}: unknown or missing fields")
    return value


def _text(value, limit, label):
    if not isinstance(value, str) or not value.strip() or len(value) > limit:
        raise ValueError(f"{label}: expected nonempty text up to {limit} characters")
    return value.strip()


def _texts(value, maximum, label, *, limit=1000, minimum=0):
    if not isinstance(value, list) or not minimum <= len(value) <= maximum:
        raise ValueError(f"{label}: invalid list length")
    return [_text(item, limit, label) for item in value]


def _number(value, low, high, label):
    if type(value) not in (int, float) or not math.isfinite(value) or not low <= value <= high:
        raise ValueError(f"{label}: expected finite number in {low}..{high}")
    return float(value)


def _refs(value, allowed, maximum, label):
    refs = _texts(value, maximum, label, limit=160)
    if len(refs) != len(set(refs)) or set(refs) - set(allowed):
        raise ValueError(f"{label}: duplicated or unobserved reference")
    return refs


def _position(portfolio, symbol):
    """Read ledger shape only; never calculate an order or overwrite a ledger."""
    if not isinstance(portfolio, dict):
        return None, None
    positions = portfolio.get("positions", {})
    if isinstance(positions, list):
        row = next((p for p in positions if isinstance(p, dict) and p.get("symbol") == symbol), {})
    else:
        row = positions.get(symbol, 0) if isinstance(positions, dict) else 0
    quantity = row.get("quantity", 0) if isinstance(row, dict) else row
    try:
        quantity = float(quantity)
        if not math.isfinite(quantity) or quantity < 0:
            return None, None
    except (TypeError, ValueError):
        return None, None
    weights = portfolio.get("actual_weights", portfolio.get("weights", {}))
    weight = weights.get(symbol) if isinstance(weights, dict) else None
    if weight is None and isinstance(row, dict):
        weight = row.get("weight", row.get("actual_weight"))
    try:
        weight = float(weight) if weight is not None else None
        if weight is not None and (not math.isfinite(weight) or weight < 0):
            weight = None
    except (TypeError, ValueError):
        weight = None
    return quantity, weight


def validate_decision(decision, *, symbols, evidence_ids, metric_refs, portfolio=None):
    """Validate a public decision against references actually seen this round.

    Financial numbers in the explanation are allowed.  Only the bounded target
    weight is an instruction; quantity, price, cash and fills belong to the
    deterministic simulator and cannot be supplied in this object.
    """
    _object(decision, _DECISION_KEYS, label="decision")
    result = deepcopy(decision)
    action = result["action"]
    if action not in ACTIONS or result["symbol"] not in symbols:
        raise ValueError("decision: unknown action or symbol")
    weight = result["target_weight"]
    if weight is None:
        if action not in ("hold", "wait"):
            raise ValueError("target_weight: required for an exposure change")
    else:
        weight = _number(weight, 0, .6, "target_weight")
    if action in ("buy", "increase") and weight == 0:
        raise ValueError("target_weight: entry or increase must be positive")
    if action == "sell" and weight != 0:
        raise ValueError("target_weight: sell requires a complete exit at zero")
    quantity, current_weight = _position(portfolio, result["symbol"])
    if quantity is not None:
        if action in ("increase", "reduce", "sell", "hold") and quantity == 0:
            raise ValueError("action: no position to manage")
        if action in ("buy", "wait") and quantity > 0:
            raise ValueError("action: an existing position requires a management action")
        if current_weight is not None and action == "increase" and weight <= current_weight:
            raise ValueError("target_weight: increase must exceed current weight")
        if current_weight is not None and action == "reduce" and weight >= current_weight:
            raise ValueError("target_weight: reduce must be below current weight")
        if current_weight is not None and action in ("hold", "wait") and weight is not None and abs(weight - current_weight) > 1e-9:
            raise ValueError("target_weight: hold/wait cannot change exposure")
    result["target_weight"] = weight
    result["reasoning_summary"] = _text(result["reasoning_summary"], 3000, "reasoning_summary")
    result["hypothesis"] = _text(result["hypothesis"], 1000, "hypothesis")
    result["evidence_ids"] = _refs(result["evidence_ids"], evidence_ids, 10, "evidence_ids")
    result["metric_refs"] = _refs(result["metric_refs"], metric_refs, 20, "metric_refs")
    alternatives = result["alternatives"]
    if not isinstance(alternatives, list) or not 3 <= len(alternatives) <= len(ACTIONS):
        raise ValueError("alternatives: compare at least three distinct actions")
    seen = set()
    for alternative in alternatives:
        _object(alternative, ("action", "reason"), label="alternative")
        if alternative["action"] not in ACTIONS or alternative["action"] in seen:
            raise ValueError("alternatives: invalid or duplicate action")
        seen.add(alternative["action"])
        alternative["reason"] = _text(alternative["reason"], 1000, "alternative.reason")
    risk = _object(result["risk_plan"], ("invalidation", "exit_conditions", "review_triggers"),
                   ("max_loss_pct",), "risk_plan")
    risk["invalidation"] = _text(risk["invalidation"], 1000, "risk_plan.invalidation")
    for key in ("exit_conditions", "review_triggers"):
        # A single concrete trigger is convenient at the model tool boundary;
        # normalize it to a list so reports retain each condition separately.
        risk[key] = _texts([risk[key]] if isinstance(risk[key], str) else risk[key], 10,
                           f"risk_plan.{key}", minimum=1)
    if "max_loss_pct" in risk:
        risk["max_loss_pct"] = _number(risk["max_loss_pct"], 0, 100, "risk_plan.max_loss_pct")
    management = _object(result["management"], ("what_changed", "prior_thesis_status", "why_action_now"), label="management")
    if management["prior_thesis_status"] not in THESIS_STATES:
        raise ValueError("management.prior_thesis_status: invalid status")
    for key in ("what_changed", "why_action_now"):
        management[key] = _text(management[key], 1500, f"management.{key}")
    result["uncertainties"] = _texts(result["uncertainties"], 10, "uncertainties")
    return result


def _when(value):
    if not isinstance(value, str):
        return None
    try:
        if len(value) == 10:
            return datetime.combine(datetime.fromisoformat(value).date(), time.max,
                                    tzinfo=timezone(timedelta(hours=8)))
        stamp = datetime.fromisoformat(value.replace("Z", "+00:00"))
        return stamp if stamp.tzinfo else None
    except ValueError:
        return None


def _entries(value, names):
    if isinstance(value, dict):
        # Mapping references to scalar values is the simulator's compact form.
        return [{"id": key, **item} if isinstance(item, dict) else {"id": key, "value": item}
                for key, item in value.items()]
    if isinstance(value, list):
        return [item for item in value if isinstance(item, dict)]
    return []


def _identifier(row, names):
    return next((row[name] for name in names if isinstance(row.get(name), str)), None)


def _contains(value, ref, depth=0):
    if depth > 15:
        return False
    if isinstance(value, dict):
        return ref in value or any(_contains(item, ref, depth + 1) for item in value.values())
    if isinstance(value, list):
        return any(_contains(item, ref, depth + 1) for item in value)
    return value == ref


def _successful(tool):
    return (isinstance(tool, dict) and tool.get("status") in ("success", "ok", "completed")
            and isinstance(tool.get("name"), str) and bool(tool.get("call_id")) and "result" in tool)


def _metric_values(value, ref, depth=0):
    """Find the value bound to a reference, rather than merely finding its ID."""
    if depth > 15:
        return []
    found = []
    if isinstance(value, dict):
        if ref in value:
            found.append(value[ref].get("value") if isinstance(value[ref], dict) else value[ref])
        if _identifier(value, ("metric_ref", "ref", "id")) == ref and "value" in value:
            found.append(value["value"])
        if isinstance(value.get("metric_refs"), list) and ref in value["metric_refs"] and isinstance(value.get("metrics"), dict):
            metric = value["metrics"].get(ref, value["metrics"].get(ref.rsplit(":", 1)[-1]))
            if metric is not None:
                found.append(metric.get("value") if isinstance(metric, dict) else metric)
        for item in value.values():
            found.extend(_metric_values(item, ref, depth + 1))
    elif isinstance(value, list):
        for item in value:
            found.extend(_metric_values(item, ref, depth + 1))
    return found


def _review_present(review):
    if not isinstance(review, dict) or not review:
        return False, False
    counterfactuals = review.get("counterfactuals", review.get("counterfactual", review.get("benchmarks")))
    explanation = any(review.get(key) for key in ("summary", "thesis_outcome", "decision_errors", "analysis", "lessons", "outcome"))
    return bool(explanation), bool(counterfactuals)


def _opportunity_present(value):
    if not isinstance(value, dict):
        return False
    event = next((value[key] for key in ("event", "trigger", "observation")
                  if isinstance(value.get(key), str) and value[key].strip()), None)
    thesis = next((value[key] for key in ("hypothesis", "thesis")
                   if isinstance(value.get(key), str) and value[key].strip()), None)
    return bool(event and thesis)


def assess_episode(trajectory, review=None):
    """Assess computable coverage, never investment quality or human approval.

    A losing episode may pass these structural checks.  A profitable episode
    without an actual entry, management, exit and review cannot pass them.
    """
    if not isinstance(trajectory, dict):
        raise ValueError("trajectory: expected object")
    steps = trajectory.get("steps", trajectory.get("items", []))
    if not isinstance(steps, list) or len(steps) > 2000:
        raise ValueError("trajectory.steps: expected at most 2000 steps")
    origin = trajectory.get("sample_origin", "unknown")
    final_review = review if review is not None else trajectory.get("review")
    program_result = trajectory.get("program_result", {})
    checks = {"opportunity_recorded": _opportunity_present(trajectory.get("opportunity")), "decisions_valid": bool(steps),
              "tool_traceable": bool(steps), "source_traceable": bool(steps), "metrics_traceable": bool(steps),
              "time_isolated": bool(steps), "generation_recorded": bool(steps), "entry_filled": False,
              "position_managed": False, "exit_filled": False, "final_position_flat": False,
              "outcome_recorded": bool(trajectory.get("result")), "review_recorded": False,
              "counterfactual_recorded": False}
    gaps, prior_as_of, entry_time, exited = [], None, None, False
    symbols = set(trajectory.get("symbols", []))
    for row in steps:
        if isinstance(row, dict) and isinstance(row.get("decision"), dict):
            symbols.add(row["decision"].get("symbol"))
    symbols.discard(None)
    all_declined = bool(steps)
    final_portfolio = None
    for number, row in enumerate(steps, 1):
        if not isinstance(row, dict):
            checks["decisions_valid"] = False
            gaps.append(f"步骤 {number} 不是结构化记录。")
            continue
        label = row.get("step_id", number)
        decision = row.get("decision", {})
        as_of = _when(row.get("as_of"))
        if as_of is None or (prior_as_of is not None and as_of <= prior_as_of):
            checks["time_isolated"] = False
            gaps.append(f"步骤 {label} 的决策时钟缺失或未严格递增。")
        prior_as_of = as_of or prior_as_of
        evidence = _entries(row.get("evidence"), ("evidence_id", "source_id", "id"))
        metrics = _entries(row.get("metrics"), ("metric_ref", "ref", "id"))
        eids = {_identifier(item, ("evidence_id", "source_id", "id")) for item in evidence}
        mids = {_identifier(item, ("metric_ref", "ref", "id")) for item in metrics}
        eids.discard(None)
        mids.discard(None)
        try:
            decision = validate_decision(decision, symbols=symbols, evidence_ids=eids, metric_refs=mids,
                                         portfolio=row.get("portfolio_before"))
        except (TypeError, ValueError) as exc:
            checks["decisions_valid"] = False
            gaps.append(f"步骤 {label} 的公开决策契约不完整：{exc}")
            decision = {}
        action = decision.get("action")
        all_declined = all_declined and action == "wait"
        tools = row.get("tools", [])
        successful = [tool for tool in tools if _successful(tool)] if isinstance(tools, list) else []
        if not successful:
            checks["tool_traceable"] = False
            gaps.append(f"步骤 {label} 缺少实际成功工具调用账本。")
        for tool in successful:
            tool_time = _when(tool.get("as_of"))
            if tool_time is None or as_of is None or tool_time > as_of:
                checks["time_isolated"] = False
                gaps.append(f"步骤 {label} 的工具 {tool['name']} 缺少模拟时钟或含决策时点之后的信息。")
        for key, entries, names, check in (("evidence_ids", evidence, ("evidence_id", "source_id", "id"), "source_traceable"),
                                           ("metric_refs", metrics, ("metric_ref", "ref", "id"), "metrics_traceable")):
            refs = decision.get(key, [])
            if not refs:
                checks[check] = False
                gaps.append(f"步骤 {label} 未引用{'调查证据' if key == 'evidence_ids' else '行情指标'}。")
            for ref in refs if isinstance(refs, list) else []:
                item = next((entry for entry in entries if _identifier(entry, names) == ref), None)
                if item is None or not any(_contains(tool["result"], ref) for tool in successful):
                    checks[check] = False
                    gaps.append(f"步骤 {label} 的 {ref} 无法对应本轮实际工具结果。")
                    continue
                if key == "metric_refs" and ("value" not in item or not any(
                        item["value"] in _metric_values(tool["result"], ref) for tool in successful)):
                    checks["metrics_traceable"] = False
                    gaps.append(f"步骤 {label} 的 {ref} 数值与工具原返回未绑定或不一致。")
                stamp = _when(item.get("available_at", item.get("as_of", item.get("published_at"))))
                if stamp is None or as_of is None or stamp > as_of:
                    checks["time_isolated"] = False
                    gaps.append(f"步骤 {label} 的 {ref} 缺少可得时间或在决策之后才可得。")
        generation = row.get("generation", trajectory.get("generation", {}))
        if not isinstance(generation, dict) or not generation.get("run_id") or not generation.get("model"):
            checks["generation_recorded"] = False
        symbol = decision.get("symbol")
        before_quantity, _ = _position(row.get("portfolio_before"), symbol)
        if entry_time is not None and as_of is not None and as_of >= entry_time and before_quantity and action in ("hold", "increase", "reduce"):
            checks["position_managed"] = True
        fills = row.get("fills", [])
        for fill in fills if isinstance(fills, list) else []:
            if not isinstance(fill, dict) or fill.get("symbol") != symbol:
                continue
            try:
                valid_fill = (float(fill.get("quantity", 0)) > 0 and math.isfinite(float(fill.get("quantity", 0)))
                              and float(fill.get("price", 0)) > 0 and math.isfinite(float(fill.get("price", 0))))
            except (TypeError, ValueError):
                valid_fill = False
            if not valid_fill:
                continue
            execution = _when(fill.get("execution_date", row.get("execution_date")))
            if execution is None or as_of is None or execution <= as_of:
                checks["time_isolated"] = False
                gaps.append(f"步骤 {label} 的成交缺少晚于决策的执行时间。")
            if fill.get("side") == "buy":
                checks["entry_filled"] = True
                entry_time = entry_time or execution
            if fill.get("side") == "sell" and checks["entry_filled"]:
                exited = True
        final_portfolio = row.get("portfolio_after", final_portfolio)
    if isinstance(final_portfolio, dict) and symbols:
        positions = final_portfolio.get("positions", {})
        portfolio_symbols = (set(positions) if isinstance(positions, dict) else
                             {row.get("symbol") for row in positions if isinstance(row, dict)}
                             if isinstance(positions, list) else set())
        checks["final_position_flat"] = all(_position(final_portfolio, symbol)[0] == 0
                                             for symbol in symbols | portfolio_symbols)
    checks["exit_filled"] = exited and checks["final_position_flat"]
    checks["review_recorded"], checks["counterfactual_recorded"] = _review_present(final_review)
    if isinstance(program_result, dict) and program_result.get("counterfactuals"):
        checks["counterfactual_recorded"] = True
    lifecycle = all(checks[key] for key in ("entry_filled", "position_managed", "exit_filled", "final_position_flat"))
    if lifecycle:
        kind = "closed_trade_episode"
    elif all_declined and not checks["entry_filled"]:
        kind = "declined_opportunity"
    elif checks["entry_filled"]:
        kind = "open_trade_episode"
    else:
        kind = "incomplete_episode"
    base_keys = ("opportunity_recorded", "decisions_valid", "tool_traceable", "source_traceable", "metrics_traceable",
                 "time_isolated", "outcome_recorded", "review_recorded", "counterfactual_recorded")
    complete = (origin in ORIGINS and all(checks[key] for key in base_keys)
                and (lifecycle or kind == "declined_opportunity"))
    labels = {"opportunity_recorded": "缺少机会发现记录。", "entry_filled": "没有实际模拟买入成交。",
              "position_managed": "没有入场后下一时点的持仓观察或增减仓管理。", "exit_filled": "没有完成清仓退出。",
              "outcome_recorded": "缺少程序记录的结果。", "review_recorded": "缺少对决策与假设的事后复盘。",
              "counterfactual_recorded": "缺少显式反事实比较。"}
    for key, label in labels.items():
        if not checks[key] and not (kind == "declined_opportunity" and key in ("entry_filled", "position_managed", "exit_filled")):
            gaps.append(label)
    if origin not in ORIGINS:
        gaps.append("样本来源类型未登记，不能归为真实模型运行或历史重建。")
    if origin == "model_run" and not checks["generation_recorded"]:
        gaps.append("缺少实际模型运行 ID 或模型标识。")
    return {"episode_id": trajectory.get("episode_id"), "sample_origin": origin, "sample_kind": kind,
            "research_chain_complete": complete, "structurally_complete": complete, "lifecycle_complete": lifecycle,
            "countable_model_episode": complete and lifecycle and origin == "model_run" and checks["generation_recorded"],
            "checks": checks, "gaps": list(dict.fromkeys(gaps)),
            "domain_quality_review": {"status": "pending_human", "scope": "证据解释、假设合理性、交易取舍与反事实质量须人工审阅；收益不作为正确性或能力证明。"}}


def _json(value):
    return json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False)


def render_episode(trajectory, review=None):
    """Render decisions in historical order, with ex-post outcomes kept last."""
    assessment = assess_episode(trajectory, review)
    origins = {"model_run": "实际模型运行记录", "historical_reconstruction": "事后历史重建", "synthetic_test": "合成测试记录"}
    lines = ["# 完整交易研究轨迹", "", f"Episode：{trajectory.get('episode_id', '未登记')}",
             f"样本来源：{origins.get(assessment['sample_origin'], '未登记')}；类型：{assessment['sample_kind']}", "",
             "公开判断记录包括假设、证据联系、备选方案和修订；不记录模型私有思维链。", "",
             "## 机会发现", "", _json(trajectory.get("opportunity", {})), "", "## 决策当时的调查与执行", ""]
    for number, row in enumerate(trajectory.get("steps", trajectory.get("items", [])), 1):
        if not isinstance(row, dict):
            continue
        decision = row.get("decision", {})
        if not isinstance(decision, dict):
            decision = {}
        lines.extend([f"### {number}. {row.get('as_of', '时点未登记')} · {decision.get('action', '动作未登记')}", "",
                      f"假设：{decision.get('hypothesis', '未记录')}", "",
                      f"公开判断依据：{decision.get('reasoning_summary', '未记录')}", "",
                      f"证据引用：{', '.join(decision.get('evidence_ids', [])) or '未记录'}", "",
                      f"指标引用：{', '.join(decision.get('metric_refs', [])) or '未记录'}", "",
                      "**备选行动及取舍**", ""])
        for alternative in decision.get("alternatives", []):
            if isinstance(alternative, dict):
                lines.append(f"- {alternative.get('action')}：{alternative.get('reason', '')}")
        lines.extend(["", "**持仓管理与假设修订**", "", "```json", _json(decision.get("management", {})), "```", "",
                      "**风险、退出条件与再检查触发器**", "", "```json", _json(decision.get("risk_plan", {})), "```", "",
                      "**未知项**", "", _json(decision.get("uncertainties", [])), "",
                      "**当时可见的来源与精确指标**", "", "```json",
                      _json({"evidence": row.get("evidence", []), "metrics": row.get("metrics", {})}), "```", "",
                      "**程序账本：决策目标、前后持仓及实际模拟成交**", "", "```json",
                      _json({"symbol": decision.get("symbol"), "target_weight": decision.get("target_weight"),
                             "execution_date": row.get("execution_date"), "portfolio_before": row.get("portfolio_before"),
                             "portfolio_after": row.get("portfolio_after"), "fills": row.get("fills", [])}), "```", "",
                      "**实际工具调用与返回**", "", "```json", _json(row.get("tools", [])), "```", "",
                      "**运行标识**", "", "```json", _json(row.get("generation", {})), "```", ""])
    final_review = review if review is not None else trajectory.get("review")
    lines.extend(["## 事后结果", "", "以下结果和反事实不属于前述决策当时的信息。", "", "```json",
                  _json(trajectory.get("result", {})), "```", "", "## 程序计算的反事实比较", "", "```json",
                  _json(trajectory.get("program_result", {})), "```", "", "## 公开复盘与反事实解释", "", "```json",
                  _json(final_review), "```", "", "## 完整性验收", "",
                  f"结构闭环：{'通过' if assessment['structurally_complete'] else '未通过'}；完整买入、管理、退出生命周期：{'是' if assessment['lifecycle_complete'] else '否'}。", "",
                  "领域质量：待人工审阅。结构检查不会自动判定投资判断正确或批准学习。", ""])
    lines.extend("- " + gap for gap in assessment["gaps"])
    return "\n".join(lines).rstrip() + "\n"
