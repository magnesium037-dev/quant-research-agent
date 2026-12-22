"""Generate synthetic episode scenarios for the Python<->Rust differential harness.

Mirrors tests/test_episode.py, test_episode_runtime.py, test_episode_runner.py and the
episode parts of test_episode_integration.py with synthetic business-day bars and no
network or real model. Run with the repository .venv Python:

    .venv\\Scripts\\python.exe rust\\qagent-episode\\tests\\make_fixtures.py
"""
import json
from pathlib import Path

import pandas as pd

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
OUT = HERE / "fixtures" / "scenarios.json"


def frame(symbol, dates, close, source="synthetic_fixture", adjust="hfq", fetched_at=None):
    rows = []
    for value in close:
        rows.append([value, value + .1, value - .1, value, 1000 + len(rows)])
    return {"dates": [d.date().isoformat() for d in dates], "rows": rows,
            "adjust": adjust, "source": source, "fetched_at": fetched_at}


def build_fixtures():
    days = pd.bdate_range("2024-01-01", periods=90)
    fixtures = {}

    def plain(symbols):
        frames = {}
        for number, symbol in enumerate(symbols):
            close = [10 + i * .02 + number for i in range(90)]
            frames[symbol] = frame(symbol, days, close)
        return {"calendar": [d.date().isoformat() for d in days], "symbols": list(symbols), "frames": frames}

    fixtures["base1"] = plain(("510300",))
    fixtures["base2"] = plain(("510300", "510500"))
    fixtures["five"] = plain(("510300", "510500", "159915", "159901", "510050"))

    gap = plain(("510300",))
    rows = gap["frames"]["510300"]["rows"]
    rows[66] = [value * 10 for value in rows[66]]
    fixtures["gap"] = gap

    altered = plain(("510300",))
    for row in altered["frames"]["510300"]["rows"][69:]:
        row[0] *= 3
        row[1] *= 3
        row[2] *= 3
        row[3] *= 3
    fixtures["altered"] = altered

    missing = plain(("510300",))
    missing["frames"]["510300"]["dates"].pop(67)
    missing["frames"]["510300"]["rows"].pop(67)
    fixtures["missing"] = missing

    real = plain(("510300",))
    real["frames"]["510300"]["source"] = "archived_market_source"
    fixtures["real"] = real

    probe = plain(("510300",))
    probe["frames"]["510300"]["source"] = "probe_source"
    fixtures["probe"] = probe

    integration = plain(("510300",))
    rows = integration["frames"]["510300"]["rows"]
    closes = [11.6, 11.9, 11.7, 11.2, 11.0, 10.9]
    for offset, close in enumerate(closes):
        index = 66 + offset
        opening = rows[index][0]
        rows[index] = [opening, max(opening, close) + .1, min(opening, close) - .1, close, rows[index][4]]
    fixtures["integration"] = integration
    return days, fixtures


AS_OF = None


def short_decision(action="wait", weight=None, symbol="510300", **extra):
    base = {
        "action": action, "symbol": symbol, "target_weight": weight,
        "reasoning_summary": "成交量变化与趋势仍需交叉核对，按当前证据比较仓位。",
        "hypothesis": "趋势延续但保留反向证据检查。", "evidence_ids": [], "metric_refs": [],
        "alternatives": [{"action": "buy", "reason": "趋势有待确认。"},
                         {"action": "hold", "reason": "维持现有仓位等待新证据。"},
                         {"action": "wait", "reason": "可以推迟承担风险。"}],
        "risk_plan": {"exit_condition": "若趋势证据逆转则退出。", "max_loss_pct": 5},
        "management": {"change": "依据本时点新证据调整。"},
        "uncertainties": ["未来成交存在跳空。"],
    }
    base.update(extra)
    return base


CREATE = {"op": "create", "fixture": "base1", "sessions": 6}
AUDIT = {"run_id": "trusted-run", "model": "synthetic-model"}


def create(**kw):
    return {**CREATE, **kw}


def decide(decision, expected="@current", audit=AUDIT, **kw):
    return {"op": "decide", "decision": decision, "expected_as_of": expected, "audit": audit, **kw}


def case(name, ops):
    return {"name": name, "ops": ops}


def scenarios(days, fixtures):
    global AS_OF
    AS_OF = days[65].date().isoformat()
    base = fixtures["base1"]
    low_cal = base["calendar"]
    sources_time = [
        {"id": "morning", "title": "已公布", "available_at": AS_OF + "T10:00:00+08:00",
         "facts": [{"id": "f1", "statement": "已知事实", "locator": "p1"}]},
        {"id": "after", "title": "盘后资料", "available_at": AS_OF + "T16:00:00+08:00", "content": "盘后"},
        {"id": "date-only", "title": "未知发布时间", "available_at": AS_OF, "content": "当日日末"},
        {"id": "future", "title": "未来资料", "available_at": "2025-01-01", "content": "未来"},
    ]
    integration_sources = [
        {"id": "policy", "title": "合成政策事实", "available_at": "2024-01-01T10:00:00+08:00",
         "content": "合成政策工具已公布。", "url": "https://example.org/policy"},
        {"id": "risk", "title": "合成风险事实", "available_at": "2024-01-01T11:00:00+08:00",
         "content": "合成经济需求仍偏弱。", "url": "https://example.org/risk"},
        {"id": "future", "title": "未来禁止资料", "available_at": "2025-01-01T11:00:00+08:00",
         "content": "此后价格结果，不应提前出现。"},
    ]
    big_sources = [
        {"id": f"big{index}", "title": f"长文{index}", "available_at": AS_OF + "T10:00:00+08:00",
         "content": "x" * 48000} for index in range(3)
    ]
    cases = []

    # Complete lifecycle: buy/increase/hold/reduce/sell/wait + review + export + state.
    cases.append(case("complete_lifecycle", [
        create(sessions=6, sources=[]),
        {"op": "analyze", "symbol": "510300", "lookback": 120},
        {"op": "search", "query": "", "limit": 8},
        {"op": "observe"},
        decide(short_decision("buy", .2)),
        decide(short_decision("increase", .5)),
        decide(short_decision("hold", None)),
        decide(short_decision("reduce", .1)),
        decide(short_decision("sell", 0)),
        decide(short_decision("wait", None)),
        {"op": "observe"},
        {"op": "trajectory"},
        {"op": "review"},
        {"op": "state"},
        {"op": "files"},
        {"op": "export"},
    ]))

    # Source availability, date precision, evidence whitelist.
    cases.append(case("source_availability", [
        create(sessions=6, sources=sources_time),
        {"op": "search"},
        {"op": "observe"},
        decide(short_decision(evidence_ids=["future"])),
        decide(short_decision(evidence_ids=["morning"])),
        {"op": "search"},
        {"op": "state"},
    ]))

    # Future changes do not affect current analysis or execution.
    cases.append(case("future_invariance", [
        create(label="a", sessions=6),
        create(label="b", fixture="altered", sessions=6),
        {"op": "analyze", "episode": "a", "symbol": "510300"},
        {"op": "analyze", "episode": "b", "symbol": "510300"},
        decide(short_decision("buy", .4), episode="a"),
        decide(short_decision("buy", .4), episode="b"),
        decide(short_decision("hold", None), episode="a"),
        decide(short_decision("hold", None), episode="b"),
    ]))

    # Prior-close sizing and cash conservation.
    cases.append(case("prior_close_sizing", [
        create(sessions=6),
        {"op": "observe"},
        decide(short_decision("buy", .6)),
        {"op": "state"},
        {"op": "observe"},
    ]))

    # Gap limits buy to available cash without a negative balance.
    cases.append(case("gap_limits_buy", [
        create(fixture="gap", sessions=6),
        decide(short_decision("buy", .6)),
        {"op": "state"},
        {"op": "observe"},
    ]))

    # Action semantics and weight cap.
    cases.append(case("action_semantics", [
        create(sessions=6),
        decide(short_decision("buy", .61)),
        decide(short_decision("sell", 0)),
        decide(short_decision("increase", .5)),
        decide(short_decision("reduce", .1)),
        decide(short_decision("hold", .4)),
        decide(short_decision("buy", -1)),
        decide(short_decision("buy", .3)),
        decide(short_decision("buy", .2)),
        decide(short_decision("increase", .1)),
        decide(short_decision("reduce", .5)),
        decide(short_decision("sell", .1)),
        {"op": "observe"},
        {"op": "state"},
    ]))

    # References must be current and known.
    cases.append(case("refs_current", [
        create(sessions=6),
        {"op": "analyze", "symbol": "510300"},
        decide(short_decision(metric_refs="@@analysis.metric_refs[:2]@@")),
        decide(short_decision(metric_refs="@@analysis.metric_refs[:2]@@")),
        decide(short_decision(metric_refs=["metric:made-up"])),
        {"op": "state"},
    ]))

    # Restart and stale decision rejection without future details.
    cases.append(case("stale_restart", [
        create(sessions=6),
        decide(short_decision("buy", .2), expected="@initial"),
        {"op": "observe"},
        decide(short_decision("sell", 0), expected="@initial"),
        {"op": "observe"},
        {"op": "state"},
    ]))

    # Two concurrent writers can advance one frozen observation only once.
    cases.append(case("concurrent_writers", [
        create(sessions=6),
        {"op": "concurrent_decide", "decision": short_decision(), "expected_as_of": "@initial"},
        {"op": "observe"},
        {"op": "state"},
    ]))

    # Counterfactuals and review availability before/after completion, immutability.
    cases.append(case("review_before_after", [
        create(sessions=2),
        {"op": "review"},
        {"op": "save_review", "review": {"summary": "premature"}},
        {"op": "trajectory"},
        decide(short_decision("buy", .3)),
        decide(short_decision("hold", None)),
        {"op": "review"},
        {"op": "observe"},
        {"op": "save_review", "review": {"summary": "公开复盘", "thesis_outcome": "证据仍需补充"},
         "audit": {"model": "synthetic"}},
        {"op": "trajectory"},
        {"op": "export"},
        {"op": "save_review", "review": {"summary": "changed"}},
        {"op": "state"},
    ]))

    # Baselines: buy-hold, delayed, weekly fixed momentum; never auto-liquidated.
    cases.append(case("baselines", [
        create(sessions=8),
        *[decide(short_decision()) for _ in range(8)],
        {"op": "review"},
        {"op": "state"},
    ]))

    # Multiple symbols share cash and preserve other quantities.
    cases.append(case("multi_symbols", [
        create(fixture="base2", symbols=["510300", "510500"], sessions=6),
        decide(short_decision("buy", .6, "510300")),
        decide(short_decision("buy", .6, "510500")),
        {"op": "observe"},
        {"op": "state"},
    ]))

    # Missing days and explicit universe failure do not shrink or create storage.
    cases.append(case("missing_days_universe", [
        create(fixture="missing", sessions=6),
        create(label="b", fixture="base1", symbols=["510300", "510500"], sessions=6),
        {"op": "files"},
    ]))

    # Provider failure does not echo future prices; akshare/tencent success paths.
    cases.append(case("provider_failure", [
        create(sessions=4, provider="tencent", history_error="510300",
               history_error_message="Future price 987654"),
        {"op": "files"},
    ]))
    cases.append(case("provider_akshare", [
        create(sessions=4, fixture="probe", provider="akshare", history_source="akshare", calendar="provider"),
        {"op": "observe"},
        {"op": "state"},
    ]))
    cases.append(case("provider_tencent", [
        create(sessions=4, fixture="probe", provider="tencent", history_source="tencent", calendar="provider"),
        {"op": "observe"},
        {"op": "state"},
    ]))

    # Tool audit bound once, idempotent and hash reproducible.
    tool_log = [{"name": "analyze_episode", "arguments": {"symbol": "510300"},
                 "result_hash": "synthetic-hash", "as_of": "2024-04-08"}]
    cases.append(case("audit_binding", [
        create(sessions=6),
        decide(short_decision("buy", .2)),
        {"op": "attach", "step_id": "@last_step", "tool_log": tool_log},
        {"op": "attach", "step_id": "@last_step", "tool_log": tool_log},
        {"op": "trajectory"},
        {"op": "attach", "step_id": "@last_step", "tool_log": []},
        {"op": "observe"},
        {"op": "state"},
    ]))

    # Safe IDs and snapshot integrity.
    cases.append(case("safe_ids_tamper", [
        {"op": "observe", "episode_id": "../bad"},
        {"op": "observe", "episode_id": "A" * 32},
        {"op": "observe", "episode_id": "1" * 31},
        {"op": "observe", "episode_id": ""},
        create(sessions=6),
        {"op": "tamper"},
        {"op": "observe"},
    ]))

    # Sample origin provenance requires all trusted steps and real data.
    cases.append(case("model_provenance", [
        create(sessions=1),
        {"op": "decide", "decision": short_decision(), "expected_as_of": "@current",
         "audit": {"model_run": True}},
        {"op": "trajectory"},
        create(label="b", fixture="real", sessions=2),
        {"op": "trajectory", "episode": "b"},
        {"op": "decide", "episode": "b", "decision": short_decision(), "expected_as_of": "@current",
         "audit": {"model_run": True, "model": "verified"}},
        {"op": "trajectory", "episode": "b"},
        {"op": "decide", "episode": "b", "decision": short_decision(), "expected_as_of": "@current",
         "audit": {"model_run": False, "model": "fake"}},
        {"op": "trajectory", "episode": "b"},
    ]))

    # Metrics are canonical refs with prior-close portfolio values.
    cases.append(case("metrics_refs", [
        create(sessions=6),
        {"op": "analyze", "symbol": "510300"},
        decide(short_decision("buy", .3, metric_refs=[
            f"metric:510300:{AS_OF}:return_20d",
            f"metric:portfolio:{AS_OF}:exposure"])),
        {"op": "state"},
        {"op": "observe"},
        {"op": "trajectory"},
    ]))

    # Opportunity explicit, bounded and frozen before decisions.
    opportunity = {"event": "已公布的政策调整", "hypothesis": "量能确认后可能出现趋势持续。"}
    cases.append(case("opportunity_flow", [
        create(sessions=6),
        {"op": "observe"},
        {"op": "set_opportunity", "opportunity": opportunity},
        {"op": "set_opportunity", "opportunity": opportunity},
        {"op": "set_opportunity", "opportunity": {"event": "新事件", "thesis": "新假设"}},
        {"op": "trajectory"},
        decide(short_decision()),
        {"op": "set_opportunity", "opportunity": opportunity},
        {"op": "set_opportunity", "opportunity": {"event": "只有事件"}},
        {"op": "observe"},
        {"op": "state"},
    ]))

    # Position anchor survives beyond the three-step window.
    risk = {"exit_condition": "量能确认失败且趋势破坏时退出。", "max_loss_pct": 4}
    cases.append(case("position_anchor_window", [
        create(sessions=8),
        decide(short_decision("buy", .2, reasoning_summary="最初入场的可验证理由。", risk_plan=risk)),
        *[decide(short_decision("hold", None, management={"revision": f"第{n + 1}次检查：止损条件仍适用。"}))
          for n in range(5)],
        {"op": "observe"},
        {"op": "trajectory"},
        {"op": "state"},
    ]))

    # Anchor cleared on exit and refreshed on reentry.
    cases.append(case("position_anchor_reentry", [
        create(sessions=10),
        decide(short_decision("buy", .3)),
        *[decide(short_decision("hold", None)) for _ in range(4)],
        decide(short_decision("sell", 0)),
        {"op": "observe"},
        decide(short_decision("buy", .1, reasoning_summary="重新入场的新事件理由。")),
        *[decide(short_decision("hold", None)) for _ in range(3)],
        {"op": "observe"},
        {"op": "state"},
    ]))

    # Anchors are bounded to declared symbols and ignore injected metadata.
    five_symbols = ["510300", "510500", "159915", "159901", "510050"]
    cases.append(case("position_anchors_bounded", [
        create(fixture="five", symbols=five_symbols, sessions=9),
        {"op": "set_opportunity", "opportunity": {
            "event": "候选事件", "hypothesis": "待验证趋势",
            "position_anchors": {"510300": {"as_of": "2099-01-01", "decision": {"reasoning_summary": "未来入场"}}}}},
        {"op": "observe"},
        *[decide(short_decision("buy", .1, symbol)) for symbol in five_symbols],
        *[decide(short_decision("hold", None)) for _ in range(4)],
        {"op": "observe"},
        {"op": "trajectory"},
        {"op": "state"},
    ]))

    # Default evidence archive (sources=None) and bounded search.
    cases.append(case("default_archive", [
        create(sessions=6, sources=None),
        {"op": "search", "query": "", "limit": 8},
        {"op": "search", "query": "休市", "limit": 3},
        {"op": "search", "query": "zzzz-no-match", "limit": 3},
        {"op": "observe"},
        {"op": "state"},
    ]))

    # Runtime: tool schemas and prompt messages in both phases.
    cases.append(case("runtime_tools_messages", [
        create(fixture="integration", sessions=1, sources=integration_sources),
        {"op": "rt_make_context"},
        {"op": "rt_tools"},
        {"op": "rt_initial_messages", "question": "调查机会、比较动作并管理已有仓位，只依当时证据。"},
        decide(short_decision("wait", None, evidence_ids=[], metric_refs=[])),
        {"op": "rt_make_context"},
        {"op": "rt_initial_messages", "question": "调查机会、比较动作并管理已有仓位，只依当时证据。"},
    ]))

    # Runtime lifecycle through dispatch/record/finalize/render: integration flow.
    lifecycle = [("buy", .2), ("increase", .5), ("hold", None), ("reduce", .1), ("sell", 0), ("wait", None)]
    cases.append(case("runtime_lifecycle", [
        create(fixture="integration", sessions=6, sources=integration_sources),
        *[{"op": "rt_round", "action": action, "weight": weight} for action, weight in lifecycle],
        {"op": "rt_review_round"},
        {"op": "trajectory"},
        {"op": "review"},
        {"op": "state"},
    ]))

    # Runtime guards: early outcome, forged references, missing research, double decide.
    cases.append(case("runtime_guards", [
        create(fixture="integration", sessions=2, sources=integration_sources),
        {"op": "rt_make_context"},
        {"op": "rt_call", "name": "episode_outcome", "arguments": {}},
        {"op": "rt_call", "name": "episode_decide", "arguments": {"decision": short_decision()}},
        {"op": "rt_call", "name": "episode_search", "arguments": {"query": "", "limit": 8}},
        {"op": "rt_call", "name": "episode_analyze", "arguments": {"symbol": "510300", "lookback": 60}},
        {"op": "rt_call", "name": "episode_decide", "arguments": {"decision": short_decision(
            "buy", .2, evidence_ids=["future"])}},
        {"op": "rt_call", "name": "episode_outcome", "arguments": {}},
        {"op": "rt_render_run"},
        {"op": "rt_round", "action": "buy", "weight": .2, "double_decide": True},
        {"op": "observe"},
        {"op": "state"},
    ]))

    # Runtime: failed outcome projection keeps outcome_seen false and review locked.
    big_review_decision = short_decision("wait", None, evidence_ids=["big0", "big1", "big2"])
    cases.append(case("runtime_oversize_outcome", [
        create(fixture="integration", sessions=1, sources=big_sources),
        decide(big_review_decision),
        {"op": "rt_make_context"},
        {"op": "rt_call", "name": "episode_search", "arguments": {"query": "", "limit": 8}},
        {"op": "rt_call", "name": "episode_analyze", "arguments": {"symbol": "510300", "lookback": 60}},
        {"op": "rt_call", "name": "episode_outcome", "arguments": {}},
        {"op": "rt_call", "name": "episode_submit_review", "arguments": {"review": {"summary": "未见结果"}}},
        {"op": "rt_flags"},
    ]))

    # Runner: scripted model advances a partial batch, foreign run not counted, no step.
    cases.append(case("runner_partial", [
        create(fixture="integration", sessions=2, sources=integration_sources),
        {"op": "run", "steps": 60, "mode": "partial", "actions": [["buy", .2]], "model": "synthetic-model",
         "include_review": False},
        {"op": "state"},
    ]))
    cases.append(case("runner_foreign", [
        create(fixture="integration", sessions=2, sources=integration_sources),
        {"op": "run", "steps": 60, "mode": "foreign", "include_review": False},
        {"op": "observe"},
    ]))
    cases.append(case("runner_budget", [
        create(fixture="integration", sessions=2, sources=integration_sources),
        *[{"op": "run", "steps": steps, "mode": "normal", "actions": [["wait", None]]}
          for steps in [True, 0, 151]],
    ]))
    cases.append(case("runner_finished_review", [
        create(fixture="integration", sessions=1, sources=integration_sources),
        decide(short_decision("wait", None)),
        {"op": "run", "steps": 60, "mode": "normal", "actions": [["wait", None]]},
        {"op": "trajectory"},
        {"op": "state"},
    ]))
    cases.append(case("runner_lifecycle", [
        create(fixture="integration", sessions=6, sources=integration_sources),
        {"op": "run", "steps": 60, "mode": "normal", "actions": lifecycle},
        {"op": "review"},
    ]))

    # Empty / resumed review context: review phase submit without outcome.
    cases.append(case("runtime_review_guard", [
        create(fixture="integration", sessions=1, sources=integration_sources),
        decide(short_decision("wait", None)),
        {"op": "rt_make_context"},
        {"op": "rt_call", "name": "episode_submit_review", "arguments": {"review": {"summary": "未见结果"}}},
        {"op": "rt_call", "name": "episode_decide", "arguments": {"decision": short_decision()}},
        {"op": "rt_call", "name": "episode_search", "arguments": {"query": ""}},
        {"op": "rt_flags"},
    ]))

    # --- reviewer (REVIEW.md) boundary cases -----------------------------------------
    # F1: review_projection bound is Python characters, not UTF-8 bytes.
    def projection_traj(reasoning=None, evidence=None):
        decision = {"evidence_ids": [], "metric_refs": []}
        if reasoning is not None:
            decision["reasoning_summary"] = reasoning
        step = {"step_id": "s1", "as_of": "2024-04-01", "decision": decision,
                "metrics": {}, "evidence": evidence or []}
        return {"episode_id": "e" * 32, "sample_origin": "synthetic_test",
                "steps": [step], "result": {"status": "completed"}, "program_result": None}

    cases.append(case("review_projection_utf8", [
        {"op": "projection", "trajectory": projection_traj("决策依据" * 12000), "program_result": {"counterfactuals": []}},
        {"op": "projection", "trajectory": projection_traj("决策依据" * 30000), "program_result": {"counterfactuals": []}},
        {"op": "projection", "trajectory": projection_traj("x" * 109_500), "program_result": {"counterfactuals": []}},
        {"op": "projection", "trajectory": projection_traj("x" * 110_500), "program_result": {"counterfactuals": []}},
    ]))
    # F2: timestamp forms (evidence availability + trajectory clocks).
    ts_forms = ["2024-04-01T10:00:00z", "2024-04-01Z", "2024-04-01+08:00",
                "2024-04-01 10:00:00 +08:00", "2024-04-01T10:00:00Z"]
    ts_ops = []
    for index, available in enumerate(ts_forms):
        label = "abcdef"[index]
        ts_ops.append(create(label=label, sessions=2, sources=[{
            "id": "m", "title": "资料", "available_at": available, "content": "正文"}]))
    for index in range(len(ts_forms)):
        ts_ops.append({"op": "search", "episode": "abcdef"[index], "query": "", "limit": 8})
    cases.append(case("source_timestamp_forms", ts_ops))

    def full_decision(action="buy", symbol="510300", weight=0.2, evidence=(), metrics=()):
        return {
            "action": action, "symbol": symbol, "target_weight": weight,
            "reasoning_summary": "理由", "hypothesis": "假设",
            "evidence_ids": list(evidence), "metric_refs": list(metrics),
            "alternatives": [{"action": "buy", "reason": "买"}, {"action": "hold", "reason": "持"},
                             {"action": "wait", "reason": "等"}],
            "risk_plan": {"invalidation": "反证", "exit_conditions": ["退出"], "review_triggers": ["重查"]},
            "management": {"what_changed": "变化", "prior_thesis_status": "new", "why_action_now": "现在"},
            "uncertainties": [],
        }

    def timestamp_traj(form):
        ref = "metric:510300:2024-04-01:return_20d"
        metric_map = {ref: {"value": 1.0, "as_of": form}}
        decision = full_decision(evidence=["m"], metrics=[ref])
        return {
            "episode_id": "e" * 32, "sample_origin": "synthetic_test",
            "opportunity": {"trigger": "事件", "hypothesis": "假设"},
            "steps": [{
                "step_id": "s1", "as_of": form, "execution_date": "2024-04-02",
                "decision": decision,
                "portfolio_before": {"positions": {"510300": 0.0}},
                "portfolio_after": {"positions": {"510300": 1.0}},
                "fills": [{"symbol": "510300", "side": "buy", "quantity": 1.0, "price": 10.0}],
                "tools": [{"call_id": "c1", "name": "episode_analyze", "status": "success",
                           "as_of": form,
                           "result": {"source_id": "m", "metric_refs": [ref],
                                      "metrics": {"return_20d": 1.0}}}],
                "evidence": [{"source_id": "m", "title": "资料", "available_at": form,
                              "facts": [{"statement": "事实"}]}],
                "metrics": metric_map,
                "generation": {"run_id": "r", "model": "m"},
            }],
            "result": {"status": "active"},
            "program_result": None, "review": None,
        }

    cases.append(case("assess_timestamp_forms", [
        {"op": "assess", "trajectory": timestamp_traj(form)} for form in ts_forms
    ] + [
        {"op": "assess", "trajectory": timestamp_traj("2024-04-01")},
    ]))
    # F5: list positions and dict rows missing quantity.
    def position_traj(portfolio_before, action, symbol, symbols):
        base = timestamp_traj("2024-04-01")
        base["steps"][0]["portfolio_before"] = portfolio_before
        base["steps"][0]["decision"] = full_decision(action, symbol, 0, evidence=["m"], metrics=[])
        base["symbols"] = symbols
        base["steps"][0]["portfolio_after"] = {"positions": []}
        return base

    cases.append(case("trajectory_list_positions", [
        {"op": "assess", "trajectory": position_traj(
            {"positions": [{"symbol": "510300", "quantity": 100}], "actual_weights": {"510300": 0.5}},
            "sell", "159915", ["510300", "159915"])},
        {"op": "assess", "trajectory": position_traj(
            {"positions": {"510300": {"symbol": "510300", "weight": 0.5}}},
            "sell", "510300", ["510300"])},
        {"op": "assess", "trajectory": position_traj(
            {"positions": [{"symbol": "510300", "quantity": 100}]},
            "sell", "510300", ["510300", "159915"])},
    ]))
    # F6/F7: render defaults and projection evidence defaults.
    cases.append(case("render_missing_opportunity", [
        {"op": "render", "trajectory": {"episode_id": "e" * 32, "sample_origin": "synthetic_test", "steps": []}},
    ]))
    cases.append(case("projection_missing_content", [
        {"op": "projection",
         "trajectory": {"episode_id": "e" * 32, "steps": [{
             "step_id": "s1", "as_of": "2024-04-01",
             "decision": {"evidence_ids": ["cit"], "metric_refs": []},
             "metrics": {}, "evidence": [{"source_id": "cit", "title": "t", "available_at": "2024-04-01", "url": "u"}]}]},
         "program_result": {"counterfactuals": []}},
    ]))
    # F8: Python str.strip control whitespace + opportunity event.
    ctrl = full_decision()
    ctrl["reasoning_summary"] = "\x1c"
    ctrl2 = full_decision()
    ctrl2["hypothesis"] = "\x1c"
    ctrl3 = full_decision()
    ctrl3["hypothesis"] = "\u0085"
    ctrl4 = full_decision()
    ctrl4["reasoning_summary"] = "\u00a0"
    validate_base = {"symbols": ["510300"], "evidence_ids": [], "metric_refs": [],
                     "portfolio": {"positions": {"510300": 0}}}
    cases.append(case("control_whitespace", [
        {"op": "validate", "decision": ctrl, **validate_base},
        {"op": "validate", "decision": ctrl2, **validate_base},
        {"op": "validate", "decision": ctrl3, **validate_base},
        {"op": "validate", "decision": ctrl4, **validate_base},
        {"op": "create", "fixture": "base1", "sessions": 2, "sources": [],
         "opportunity": {"event": "\x1c", "hypothesis": "h"}},
    ]))
    # F9: casefold search.
    cases.append(case("search_casefold", [
        create(sessions=2, sources=[{"id": "s1", "title": "Straße", "available_at": "2024-04-01T10:00:00+08:00",
                                     "content": "die Straße ist lang"}]),
        {"op": "search", "query": "STRASSE", "limit": 8},
        {"op": "search", "query": "ss", "limit": 8},
    ]))
    # F4: export blocked by a regular file at episode_exports.
    cases.append(case("export_blocked", [
        create(sessions=1),
        {"op": "block_exports"},
        {"op": "export"},
    ]))
    # F3: default archive ignores the Rust-only env variable (differential sets it for both).
    cases.append(case("default_archive_env_ignore", [
        create(sessions=6, sources=None),
        {"op": "search", "query": "", "limit": 8},
        {"op": "state"},
    ]))
    # F10: protocol read/validation and bad inputs.
    cases.append(case("load_protocol_forms", [
        {"op": "load_protocol"},
        {"op": "load_protocol", "path": "@home/missing.json"},
        {"op": "write_file", "name": "bad.json", "text": "{bad"},
        {"op": "load_protocol", "path": "@home/bad.json"},
        {"op": "write_file", "name": "schema.json", "text": "{\"schema_version\": 2}"},
        {"op": "load_protocol", "path": "@home/schema.json"},
        {"op": "write_file", "name": "big.json", "text": "{\"schema_version\": 1, \"x\": \"" + "y" * 33000 + "\"}"},
        {"op": "load_protocol", "path": "@home/big.json"},
    ]))

    # --- REVIEW-2 boundary cases -------------------------------------------------------
    # G1/G2: `_when` has no 80-char bound; timestamp grammar edges.
    long_ts = ["2024-04-01T10:00:00." + "0" * 60 + "+08:00", "2024-04-01T10:00:00." + "1" * 60 + "+08:00"]
    grammar_reject = ["2024-04-01Z10:00:00+08:00", "20240401Z10:00:00+08:00",
                      "2024-W01-1Z10:00:00+08:00", "2024-04-01T10:00:00  +08:00",
                      "2024-04-01T10:00:00  Z", "2024-04-01T10:00:00 \t+08:00"]
    grammar_accept = ["2024W011T10:00:00+08:00", "2024-04-01T10+08:00",
                      "2024-04-01T10:00:00.+08:00", "2024-04-01T10:00:00+08:00:00.5",
                      "2024-04-01T10:00:00+08:60", "2024-04-01T10:00:00+0860",
                      "2024-04-01T10:00:00+08:00:00:00", "2024-04-01T10:00:00z+08:00",
                      "2024-04-01T10:00:00\t+08:00", "2024-04-01T10:00:00 Z"]
    cases.append(case("assess_timestamp_edges", [
        {"op": "assess", "trajectory": timestamp_traj(form)}
        for form in grammar_reject + grammar_accept + long_ts
    ]))
    ts_edge_ops = []
    all_edge_forms = grammar_reject + grammar_accept
    for index, available in enumerate(all_edge_forms):
        ts_edge_ops.append(create(label="abcdefghijklmnop"[index], sessions=2, sources=[{
            "id": "m", "title": "资料", "available_at": available, "content": "正文"}]))
    for index in range(len(all_edge_forms)):
        ts_edge_ops.append({"op": "search", "episode": "abcdefghijklmnop"[index], "query": "", "limit": 8})
    cases.append(case("timestamp_grammar_edges", ts_edge_ops))
    # G5: Python str.split() treats U+001C..U+001F as whitespace.
    cases.append(case("search_split_whitespace", [
        create(sessions=2, sources=[{"id": "s1", "title": "ab", "available_at": "2024-04-01T10:00:00+08:00",
                                     "content": "a b"}]),
        *[{"op": "search", "query": query, "limit": 8}
          for query in ["\x1c", "\x1f", "a\x1cb", "\x1c ", " ", "\t", "\u3000", "a b"]],
    ]))
    # G6: full Python casefold table (residual Greek/combining/ligature folds).
    cases.append(case("search_casefold_residual", [
        create(sessions=2, sources=[
            {"id": "s1", "title": "beta", "available_at": "2024-04-01T10:00:00+08:00", "content": "beta β"},
            {"id": "s2", "title": "n", "available_at": "2024-04-01T10:00:00+08:00", "content": "n \u02bcn"},
            {"id": "s3", "title": "iota", "available_at": "2024-04-01T10:00:00+08:00",
             "content": "iota \u03b9\u0308\u0301"},
        ]),
        *[{"op": "search", "query": query, "limit": 8}
          for query in ["\u03d0", "\u0149", "\u0390", "\u03b2", "\u02bcn", "\u03b9\u0308\u0301"]],
    ]))
    # G7: exported error path containing a single quote (Python repr chooses double quotes).
    cases.append(case("export_q'uote", [
        create(sessions=1),
        {"op": "block_exports"},
        {"op": "export"},
    ]))
    cases.append(case("load_protocol_directory", [
        {"op": "create", "fixture": "base1", "sessions": 2},
        {"op": "load_protocol", "path": "@home"},
    ]))
    # G3: record_tool preserves non-string call_id JSON values; assess truthiness.
    call_ids = [None, 0, False, 5, 5.0, "", "call-1", [1], {"a": 1}]
    cases.append(case("bridge_record_call_id", [
        create(sessions=1, sources=[]),
        {"op": "rt_make_context"},
        *[{"op": "record_tool_raw", "call_id": call_id, "name": "episode_observe",
           "arguments": {}, "result": {"ok": True}, "cached": False} for call_id in call_ids],
    ]))
    tool_traj_ops = []
    for call_id in call_ids:
        traj = timestamp_traj("2024-04-01")
        traj["steps"][0]["tools"][0]["call_id"] = call_id
        tool_traj_ops.append({"op": "assess", "trajectory": traj})
    cases.append(case("assess_tool_call_ids", tool_traj_ops))
    # G8: list position row without a symbol and non-zero quantity counts for flatness.
    unsymbolized = timestamp_traj("2024-04-01")
    unsymbolized["symbols"] = ["510300"]
    unsymbolized["steps"][0]["portfolio_after"] = {"positions": [{"quantity": 5}]}
    cases.append(case("trajectory_list_positions_unsymbolized", [
        {"op": "assess", "trajectory": unsymbolized},
    ]))
    # G9: non-object program_result raises AttributeError like Python `.items()`.
    cases.append(case("projection_non_object_program", [
        {"op": "projection", "trajectory": {"episode_id": "e" * 32, "steps": []}, "program_result": value}
        for value in ([], 5, "x")
    ]))
    # N2/N3: offset colon-segment widths, 4th :FF fraction, fraction followed by space/Z.
    n2_reject = [
        "2024-04-01T10:00:00+8:00", "2024-04-01T10:00:00+08:0",
        "2024-04-01T10:00:00+008:00", "2024-04-01T10:00:00+08:000",
        "2024-04-01T10:00:00+08:0:0", "2024-04-01T10:00:00+08:00:0",
        "2024-04-01T10:00:00+08:00:000", "2024-04-01T10:00:00+08:000:00",
        "2024-04-01T10:00:00+08:00:00:00.5", "2024-04-01T10:00:00+08:00:00:50.5",
        "2024-04-01T10:00:00.5 +08:00", "2024-04-01T10:00:00.5 Z",
        "2024-04-01T10:00:00z +08:00", "2024-04-01T10:00:00.5 \t+08:00",
    ]
    n2_accept = [
        "2024-04-01T10:00:00+08:00:00:0", "2024-04-01T10:00:00+08:00:00:000",
        "2024-04-01T10:00:00+08:00:00:500", "2024-04-01T10:00:00+08:00:00:509",
        "2024-04-01T10:00:00+08:00:00.5", "2024-04-01T10:00:00+08:00,5",
        "2024-04-01T06:00:00 Z", "2024-04-01T10:00:00z+08:00",
    ]
    n2_all = n2_reject + n2_accept
    n2_ops = []
    for index, available in enumerate(n2_all):
        n2_ops.append(create(label="abcdefghijklmnopqrstuv"[index], sessions=2, sources=[{
            "id": "m", "title": "资料", "available_at": available, "content": "正文"}]))
    for index in range(len(n2_all)):
        n2_ops.append({"op": "search", "episode": "abcdefghijklmnopqrstuv"[index], "query": "", "limit": 8})
    cases.append(case("timestamp_n2_n3_edges", n2_ops))
    # N4: CPython fromisoformat quirks that are valid (lowercase z separator, truncated/basic
    # times, 4-part time fraction, no-separator basic date-time) and their rejected siblings.
    n4_reject = [
        "2024-01-01Z10:00:00+08:00", "2024-01-01T1+08:00", "2024-01-01T10:0+08:00",
        "2024-01-01T10:00:00:5.5+08:00", "2024-01-010910:00:00+08:00",
        "2024-01-01T100:00+08:00", "2024-01-01T100:000+08:00",
        "2024-W01-110:00:00+08:00", "2024010110:00:00+08:00",
    ]
    n4_accept = [
        "2024-01-01z10:00:00+08:00", "2024-01-01T100+08:00",
        "2024-01-01T10:00:00:5+08:00", "2024-01-01T10:00:00:50+08:00",
        "2024-01-01T10:00:00:500+08:00", "20240101100000+08:00",
        "2024-01-01010:00:00+08:00", "2024-01-01910:00:00+08:00",
        "2024W01110:00:00+08:00", "2024-01-01T1000+08:00",
        "2024-01-01T1234567+08:00", "2024-01-01T12:34:56+08:00",
    ]
    n4_all = n4_reject + n4_accept
    n4_ops = []
    for index, available in enumerate(n4_all):
        n4_ops.append(create(label="abcdefghijklmnopqrstu"[index], sessions=2, sources=[{
            "id": "m", "title": "资料", "available_at": available, "content": "正文"}]))
    for index in range(len(n4_all)):
        n4_ops.append({"op": "search", "episode": "abcdefghijklmnopqrstu"[index], "query": "", "limit": 8})
    cases.append(case("timestamp_n4_edges", n4_ops))
    # G9 residual: malformed trajectory/program/row/decision/metrics/evidence shapes must
    # raise the same Python iteration/attribute/key errors (not be silently ignored).
    def base_row():
        return {"step_id": "s1", "as_of": "2024-04-01",
                "decision": {"evidence_ids": [], "metric_refs": []},
                "metrics": {}, "evidence": []}

    def base_traj():
        return {"episode_id": "e" * 32, "steps": [base_row()]}

    malformed = []
    for steps in (5, "ab", {"a": 1}, [5]):
        t = base_traj(); t["steps"] = steps; malformed.append({"op": "projection", "trajectory": t, "program_result": {}})
    row = base_row(); row["decision"] = []; malformed.append({"op": "projection", "trajectory": {"episode_id": "e" * 32, "steps": [row]}, "program_result": {}})
    row = base_row(); row["metrics"] = []; malformed.append({"op": "projection", "trajectory": {"episode_id": "e" * 32, "steps": [row]}, "program_result": {}})
    for evidence in ({"a": 1}, [5]):
        row = base_row(); row["evidence"] = evidence; malformed.append({"op": "projection", "trajectory": {"episode_id": "e" * 32, "steps": [row]}, "program_result": {}})
    row = base_row(); del row["step_id"]; malformed.append({"op": "projection", "trajectory": {"episode_id": "e" * 32, "steps": [row]}, "program_result": {}})
    row = base_row(); del row["as_of"]; malformed.append({"op": "projection", "trajectory": {"episode_id": "e" * 32, "steps": [row]}, "program_result": {}})
    for cfs in (5, [5]):
        malformed.append({"op": "projection", "trajectory": base_traj(), "program_result": {"counterfactuals": cfs}})
    row = base_row(); row["decision"] = {"evidence_ids": [], "metric_refs": 5}
    malformed.append({"op": "projection", "trajectory": {"episode_id": "e" * 32, "steps": [row]}, "program_result": {}})
    for traj in ([], 5):
        malformed.append({"op": "projection", "trajectory": traj, "program_result": {}})
    cases.append(case("projection_malformed_shapes", malformed))

    return {"protocol": "src/qagent/knowledge/expert_protocol.json",
            "fixtures": fixtures, "cases": cases}


def main():
    days, fixtures = build_fixtures()
    payload = scenarios(days, fixtures)
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(payload, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    print(f"wrote {OUT} ({OUT.stat().st_size} bytes, {len(payload['cases'])} cases)")


if __name__ == "__main__":
    main()
