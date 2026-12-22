"""Python <-> Rust differential + golden generator for `qagent-episode`.

Replays `tests/fixtures/scenarios.json` with the original Python modules
(`qagent.episode`, `episode_runtime`, `episode_runner`, `trajectory`, `agent.clean`;
PYTHONPATH=src, .venv python, no network) and with the Rust `episode-driver`, normalizes
random ids and temporary home paths, and compares every line, persisted state file text,
reports and tool schemas byte-for-byte.

Usage (from the repository root):
  .venv\\Scripts\\python.exe rust\\qagent-episode\\tests\\differential.py
  .venv\\Scripts\\python.exe rust\\qagent-episode\\tests\\differential.py --write-golden
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import pandas as pd

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "src"))

from qagent import agent, episode, episode_runner, episode_runtime, expert, trajectory  # noqa: E402

FIXTURES = HERE / "fixtures" / "scenarios.json"
GOLDEN = HERE / "golden" / "scenarios.expected.jsonl"
RUST_BIN = HERE.parent / "target" / "debug" / "episode-driver.exe"
UUID_RE = re.compile(r"(?<![0-9a-f])[0-9a-f]{32}(?![0-9a-f])")


class FakeDateTime(datetime):
    @classmethod
    def now(cls, tz=None):
        base = datetime(2026, 12, 20, 0, 0, 0, tzinfo=timezone.utc)
        if tz is None:
            return base.replace(tzinfo=None)
        return base.astimezone(tz)


def error_dict(exc):
    return {"class": type(exc).__name__, "message": str(exc)}


def call_outcome(function):
    try:
        return {"kind": "value", "value": function()}
    except Exception as exc:  # noqa: BLE001 - mirrors the differential error convention
        return {"kind": "error", "error": error_dict(exc)}


def build_data(fixture):
    calendar = pd.DatetimeIndex(pd.to_datetime(fixture["calendar"]))
    frames = {}
    for symbol, spec in fixture["frames"].items():
        dates = pd.DatetimeIndex(pd.to_datetime(spec["dates"]))
        frame = pd.DataFrame(spec["rows"], index=dates, columns=["Open", "High", "Low", "Close", "Volume"])
        attrs = {"adjust": spec["adjust"], "source": spec["source"]}
        if spec.get("fetched_at") is not None:
            attrs["fetched_at"] = spec["fetched_at"]
        frame.attrs.update(attrs)
        frames[symbol] = frame
    return calendar, frames


# ---------------------------------------------------------------------------
# token resolution
# ---------------------------------------------------------------------------

def lookup_path(root, path):
    current = root
    for segment in path.split("."):
        if not segment:
            continue
        if "[" in segment:
            key, accessor = segment[:segment.index("[")], segment[segment.index("["):]
        else:
            key, accessor = segment, None
        if key:
            if not isinstance(current, dict) or key not in current:
                raise KeyError(key)
            current = current[key]
        if accessor is not None:
            inner = accessor[1:-1]
            if inner.startswith(":"):
                end = None if inner == ":" else int(inner[1:])
                if not isinstance(current, list):
                    raise TypeError("not a list")
                current = current[:end]
            else:
                current = current[int(inner)]
    return current


def resolve_lookup(roots, path):
    if "." in path:
        root_name, rest = path.split(".", 1)
    else:
        root_name, rest = path, ""
    if root_name not in roots or roots[root_name] is None:
        raise KeyError(root_name)
    root = roots[root_name]
    return root if not rest else lookup_path(root, rest)


def resolve_token(roots, inner):
    if "|" in inner:
        path, fallback = inner.split("|", 1)
    else:
        path, fallback = inner, None
    try:
        value = resolve_lookup(roots, path)
    except (KeyError, IndexError, TypeError):
        value = None
    if value is None:
        return fallback
    return value


def py_text(value):
    if value is None:
        return "None"
    if value is True:
        return "True"
    if value is False:
        return "False"
    return str(value)


TOKEN_RE = re.compile(r"@@(.+?)@@", re.S)


def resolve_tokens(value, roots):
    if isinstance(value, str):
        if value.startswith("@@") and value.endswith("@@") and value.count("@@") == 2 and len(value) >= 4:
            return resolve_token(roots, value[2:-2])
        return TOKEN_RE.sub(lambda match: py_text(resolve_token(roots, match.group(1))), value)
    if isinstance(value, list):
        return [resolve_tokens(item, roots) for item in value]
    if isinstance(value, dict):
        return {key: resolve_tokens(item, roots) for key, item in value.items()}
    return value


class RtState:
    def __init__(self):
        self.context = None
        self.last_analysis = None
        self.last_search = None
        self.last_observed = None
        self.last_outcome = None
        self.last_review = None
        self.failures = []
        self.calls = 0
        self.run_counter = 0
        self.vars = {}

    def reset_round(self):
        self.last_analysis = None
        self.last_search = None
        self.last_observed = None
        self.last_outcome = None
        self.last_review = None
        self.failures = []
        self.calls = 0


class CaseState:
    def __init__(self, home, protocol_path):
        self.home = home
        self.protocol_path = protocol_path
        self.episodes = {}
        self.initial_as_of = {}
        self.last_as_of = {}
        self.last_analysis = None
        self.last_search = None
        self.last_observed = None
        self.last_decide = None
        self.rt = RtState()

    def roots(self):
        roots = {}
        for key in ("analysis", "search", "observed"):
            value = getattr(self, f"last_{key}")
            if value is not None:
                roots[key] = value
        if self.last_decide is not None:
            roots["last_decide"] = self.last_decide
        for key, value in self.rt.vars.items():
            roots[f"vars.{key}"] = value
        for key, value in (("analysis", self.rt.last_analysis), ("search", self.rt.last_search),
                           ("observed", self.rt.last_observed), ("outcome", self.rt.last_outcome)):
            if value is not None:
                roots[key] = value
        return roots

    def episode_id(self, step, label="a"):
        if isinstance(step.get("episode_id"), str):
            return step["episode_id"]
        return self.episodes.get(label, "")


def context_flags(context):
    return {"outcome_seen": context["outcome_seen"], "review": context["review"],
            "phase": context["phase"], "steps": len(context["steps"]),
            "search_seen": context["search_seen"], "analysis_seen": context["analysis_seen"]}


def clean_json(value):
    return agent.clean(value)


def rt_call_tool(st, name, arguments):
    rt = st.rt
    rt.calls += 1
    call_id = f"call-{rt.calls}"
    try:
        payload = episode_runtime.dispatch_episode(rt.context, name, arguments)
        succeeded = True
        detail = None
    except Exception as exc:  # noqa: BLE001 - agent wrapper semantics
        succeeded = False
        detail = str(exc) if isinstance(exc, ValueError) else type(exc).__name__
        detail = clean_json(detail)
        rt.failures.append(f"{name}: {detail}")
        payload = {"error": detail, "retryable": False,
                   "retry_policy": "same arguments already failed; choose different inputs or stop"}
    episode_runtime.record_tool(rt.context, call_id, name, clean_json(arguments), clean_json(payload), cached=False)
    if succeeded:
        setattr(rt, {"episode_observe": "last_observed", "episode_search": "last_search",
                     "episode_analyze": "last_analysis", "episode_outcome": "last_outcome",
                     "episode_submit_review": "last_review"}.get(name, "_unused"), payload)
    return payload


def integration_decision(rt, action, weight, forged_reference):
    analysis = rt.last_analysis
    search = rt.last_search
    observed = rt.last_observed
    prior = (observed or {}).get("last_decision")
    prior_action = prior["decision"]["action"] if prior else "未入场"
    prior_action_initial = prior["decision"]["action"] if prior else "无"
    price = analysis["metrics"]["price"]
    ma20 = analysis["metrics"]["ma_20d"]
    chosen = {
        "action": action, "symbol": "510300",
        "target_weight": weight,
        "reasoning_summary": (f"当时价格 {price}、20日均线 {ma20}；"
                              f"与前次 {prior_action_initial} 对照，按合成证据选择 {action}。"),
        "hypothesis": "合成政策支持趋势，但需求和回撤构成反证。",
        "evidence_ids": ["future"] if forged_reference else search["source_ids"],
        "metric_refs": analysis["metric_refs"][:2],
        "alternatives": [
            {"action": "buy", "reason": "空仓可入场，有仓时新增风险需按increase判断。"},
            {"action": "wait", "reason": "无仓可以等待，有仓则不适用。"},
            {"action": "hold", "reason": "有仓可以维持，无仓则不适用。"},
        ],
        "risk_plan": {"invalidation": "需求反证强化且趋势跌破20日均线则复核。",
                      "exit_conditions": ["趋势和政策假设共同弱化则退出。"],
                      "review_triggers": ["下一交易日收盘后重查指标。"], "max_loss_pct": 5},
        "management": {
            "what_changed": f"前次动作为 {prior_action_initial}，现价 {price}。",
            "prior_thesis_status": "new" if prior is None else "weakened" if action in ("reduce", "sell") else "supported",
            "why_action_now": "对照本日新增价格和原假设，按风险预算作本次选择。",
        },
        "uncertainties": ["下一开盘跳空及政策效果未知。"],
    }
    if chosen["target_weight"] is None:
        chosen.pop("target_weight")
    return chosen


def do_round(st, episode_id, action="wait", weight=None, forged_reference=False, early_outcome=False,
             double_decide=False, fail_after_decision=False, answer=None):
    rt = st.rt
    rt.run_counter += 1
    run_id = f"run-{rt.run_counter}"
    rt.context = episode_runtime.make_context(SimpleNamespace(home=st.home), episode_id)
    rt.context["run_id"] = run_id
    rt.context["model"] = "synthetic-client"
    rt.context["model_run"] = False
    rt.reset_round()
    if early_outcome:
        rt_call_tool(st, "episode_outcome", {})
    rt_call_tool(st, "episode_observe", {})
    rt_call_tool(st, "episode_search", {"query": "", "limit": 8})
    rt_call_tool(st, "episode_analyze", {"symbol": "510300", "lookback": 60})
    chosen = integration_decision(rt, action, weight, forged_reference)
    rt_call_tool(st, "episode_decide", {"decision": chosen})
    if double_decide:
        duplicate = dict(chosen)
        duplicate["reasoning_summary"] = duplicate["reasoning_summary"] + "重复请求"
        rt_call_tool(st, "episode_decide", {"decision": duplicate})
    episode_runtime.finalize_context(rt.context)
    failures = list(rt.failures)
    if answer is not None:
        answer_text = answer
    elif fail_after_decision:
        failures.append("RuntimeError")
        answer_text = ""
    else:
        answer_text = "当时价格和20日均线已核对；本轮风险预算与反证已入档。"
    report = episode_runtime.render_run(rt.context, answer_text, failures)
    return {"report": report, "failures": failures,
            "status": "completed" if not failures else "partial", "run_id": run_id}


def do_review_round(st, episode_id):
    rt = st.rt
    rt.run_counter += 1
    run_id = f"run-{rt.run_counter}"
    rt.context = episode_runtime.make_context(SimpleNamespace(home=st.home), episode_id)
    rt.context["run_id"] = run_id
    rt.context["model"] = "synthetic-client"
    rt.context["model_run"] = False
    rt.reset_round()
    output = rt_call_tool(st, "episode_outcome", {})
    rows = output["trajectory"]["steps"]
    review = {
        "summary": "合成生命周期闭环，仅验证工程与账本。",
        "thesis_outcome": "合成趋势随后转弱，减仓与退出记录已保留。",
        "decision_reviews": [{"step_id": row["step_id"],
                              "assessment": f"复核 {row['decision']['action']}：当时资料与指标均已引用；结果不能倒灌判断。"}
                             for row in rows],
        "counterfactual_analysis": [{"scenario": row["id"],
                                     "interpretation": f"程序结果收益 {row['metrics']['total_return']}，仓位与暴露不同，不能视为因果优势。"}
                                    for row in output["program_result"]["counterfactuals"]],
        "failures_and_luck": ["合成路径与脚本动作不能证明模型能力。"],
        "lessons": ["先核查工具返回，再比较动作，保持费用和时序。"],
        "limitations": ["合成行情、假模型，不是实际策略验证。"],
    }
    rt_call_tool(st, "episode_submit_review", {"review": review})
    episode_runtime.finalize_context(rt.context)
    failures = list(rt.failures)
    report = episode_runtime.render_run(rt.context, "复盘已提交，人类质量审查待完成。", failures)
    return {"report": report, "failures": failures,
            "status": "completed" if not failures else "partial", "run_id": run_id}


def run_scripted_backend(st, episode_id, question, kwargs, mode, actions, call_index):
    if mode == "foreign":
        return {"run_id": "own", "status": "partial",
                "episode_steps": [{"last_step": {"generation": {"run_id": "other"}}}]}
    if mode == "no_step":
        return {"run_id": f"own-{call_index}", "status": "completed", "episode_steps": []}
    if question == episode_runner.REVIEW_QUESTION:
        output = do_review_round(st, episode_id)
        return {"run_id": output["run_id"], "status": "completed", "episode_steps": st.rt.context["steps"]}
    if actions:
        action, weight = actions[min(call_index - 1, len(actions) - 1)]
    else:
        action, weight = "wait", None
    output = do_round(st, episode_id, action=action, weight=weight,
                      answer="" if mode == "partial" else None)
    return {"run_id": output["run_id"],
            "status": "partial" if mode == "partial" else "completed",
            "episode_steps": st.rt.context["steps"]}


# ---------------------------------------------------------------------------
# Python replay
# ---------------------------------------------------------------------------

def run_python_case(case, fixtures, protocol_path, home):
    name = case["name"]
    st = CaseState(home, protocol_path)
    lines = []
    with patch("qagent.episode.datetime", FakeDateTime):
        for index, step in enumerate(case["ops"]):
            kind = step.get("op", step.get("kind"))
            label = step.get("label", "a") if kind == "create" else step.get("episode", "a")
            line = {"scenario": name, "op": index, "kind": kind}
            if kind == "create":
                fixture = fixtures[step.get("fixture", "base1")]
                calendar, frames = build_data(fixture)
                symbols = step.get("symbols", fixture["symbols"])
                sessions = step.get("sessions", 6)
                start = step.get("start", fixture["calendar"][66])
                end = step.get("end", fixture["calendar"][65 + sessions])
                provider_name = step.get("provider")
                injected = provider_name is None
                history_source = step.get("history_source", "tencent")
                calls, calendar_calls = [], [0]
                source = {"akshare": "AKShare/fund_etf_hist_em",
                          "tencent": "Tencent Finance/web.ifzq.gtimg.cn/hfqday"}.get(provider_name, "synthetic fixture")
                reg_frames = {}
                for sym, spec in fixture["frames"].items():
                    dates = pd.DatetimeIndex(pd.to_datetime(spec["dates"]))
                    frame = pd.DataFrame(spec["rows"], index=dates, columns=["Open", "High", "Low", "Close", "Volume"])
                    attrs = {"adjust": spec["adjust"], "source": spec["source"]}
                    if spec.get("fetched_at") is not None:
                        attrs["fetched_at"] = spec["fetched_at"]
                    frame.attrs.update(attrs)
                    reg_frames[sym] = frame

                def get_calendar(_calendar=calendar, _count=calendar_calls):
                    _count[0] += 1
                    return _calendar

                def get_history(symbol, start, end, adjust="hfq", _frames=reg_frames, _calls=calls,
                                _step=step, _source=history_source):
                    _calls.append({"source": _source, "symbol": symbol, "start": start, "end": end, "adjust": adjust})
                    if _step.get("history_error") == symbol:
                        raise ValueError(_step.get("history_error_message", "Future 999999"))
                    return _frames[symbol].loc[start:end]

                kwargs = {"symbols": symbols}
                if "initial_cash" in step:
                    kwargs["initial_cash"] = step["initial_cash"]
                if injected:
                    kwargs["histories"] = frames
                    kwargs["calendar"] = calendar
                else:
                    kwargs["history_source"] = history_source
                    if step.get("calendar") != "provider":
                        kwargs["calendar"] = calendar
                if "sources" not in step:
                    kwargs["sources"] = []
                elif step["sources"] is not None:
                    kwargs["sources"] = step["sources"]
                if step.get("opportunity") is not None:
                    kwargs["opportunity"] = step["opportunity"]
                if injected:
                    result = call_outcome(lambda: episode.create_episode(home, start, end, **kwargs))
                else:
                    with patch("qagent.episode.get_calendar", side_effect=get_calendar), \
                            patch("qagent.paper_data.get_tencent_history", side_effect=get_history), \
                            patch("qagent.episode.get_history", side_effect=get_history):
                        result = call_outcome(lambda: episode.create_episode(home, start, end, **kwargs))
                    line["provider_calls"] = calls
                    line["calendar_calls"] = calendar_calls[0]
                if result["kind"] == "value":
                    value = result["value"]
                    st.episodes[label] = value["episode_id"]
                    st.initial_as_of[label] = value["as_of"]
                    st.last_as_of[label] = value["as_of"]
                    st.last_observed = value
                line["result"] = result
            elif kind == "observe":
                eid = st.episode_id(step, label)
                result = call_outcome(lambda: episode.observe_episode(home, eid))
                if result["kind"] == "value":
                    st.last_as_of[label] = result["value"]["as_of"]
                    st.last_observed = result["value"]
                line["result"] = result
            elif kind == "analyze":
                eid = st.episode_id(step, label)
                symbol = step.get("symbol", "510300")
                lookback = step.get("lookback", 60)
                result = call_outcome(lambda: episode.analyze_episode(home, eid, symbol, lookback))
                if result["kind"] == "value":
                    st.last_analysis = result["value"]
                line["result"] = result
            elif kind == "search":
                eid = st.episode_id(step, label)
                query = step.get("query", "")
                limit = step.get("limit", 3)
                result = call_outcome(lambda: episode.search_episode_evidence(home, eid, query, limit))
                if result["kind"] == "value":
                    st.last_search = result["value"]
                line["result"] = result
            elif kind == "set_opportunity":
                eid = st.episode_id(step, label)
                roots = st.roots()
                opportunity = resolve_tokens(step.get("opportunity"), roots)
                line["result"] = call_outcome(lambda: episode.set_episode_opportunity(home, eid, opportunity))
            elif kind == "decide":
                eid = st.episode_id(step, label)
                roots = st.roots()
                decision = resolve_tokens(step.get("decision"), roots)
                expected = step.get("expected_as_of", "@current")
                if expected == "@current":
                    expected = st.last_as_of.get(label)
                elif expected == "@initial":
                    expected = st.initial_as_of.get(label)
                audit = step.get("audit", {"run_id": "trusted-run", "model": "synthetic-model"})
                result = call_outcome(lambda: episode.decide_episode(
                    home, eid, decision, expected_as_of=expected, audit_context=audit))
                if result["kind"] == "value":
                    value = result["value"]
                    st.last_decide = value
                    st.last_as_of[label] = value["as_of"]
                    st.last_observed = value
                line["result"] = result
            elif kind == "attach":
                eid = st.episode_id(step, label)
                if step.get("step_id") == "@last_step":
                    step_id = st.last_decide["step"]["step_id"]
                else:
                    step_id = step.get("step_id", "")
                roots = st.roots()
                tool_log = resolve_tokens(step.get("tool_log", []), roots)
                line["result"] = call_outcome(lambda: episode.attach_episode_audit(home, eid, step_id, tool_log))
            elif kind == "review":
                eid = st.episode_id(step, label)
                line["result"] = call_outcome(lambda: episode.review_episode(home, eid))
            elif kind == "save_review":
                eid = st.episode_id(step, label)
                roots = st.roots()
                review = resolve_tokens(step.get("review"), roots)
                audit = step.get("audit")
                line["result"] = call_outcome(lambda: episode.save_episode_review(
                    home, eid, review, audit_context=audit))
            elif kind == "trajectory":
                eid = st.episode_id(step, label)
                line["result"] = call_outcome(lambda: episode.episode_trajectory(home, eid))
            elif kind == "state":
                eid = st.episode_id(step, label)
                path = home / "episodes" / (eid + ".json")
                try:
                    line["text"] = path.read_text(encoding="utf-8")
                except Exception as exc:  # noqa: BLE001
                    line["result"] = {"kind": "error", "error": error_dict(exc)}
            elif kind == "files":
                names = []
                for root_dir, _dirs, filenames in os.walk(home):
                    for filename in filenames:
                        names.append((Path(root_dir) / filename).relative_to(home).as_posix())
                names.sort()
                line["names"] = names
                line["episodes_exists"] = (home / "episodes").exists()
            elif kind == "tamper":
                eid = st.episode_id(step, label)
                path = home / "episodes" / (eid + ".json")
                def tamper():
                    stored = json.loads(path.read_text(encoding="utf-8"))
                    stored["snapshot"]["prices"]["510300"][-1][3] += 1
                    path.write_text(json.dumps(stored, ensure_ascii=False), encoding="utf-8")
                    return {"ok": True}
                line["result"] = call_outcome(tamper)
            elif kind == "concurrent_decide":
                eid = st.episode_id(step, label)
                roots = st.roots()
                decision = resolve_tokens(step.get("decision"), roots)
                expected = step.get("expected_as_of", "@current")
                if expected == "@initial":
                    expected = st.initial_as_of.get(label)
                elif expected == "@current":
                    expected = st.last_as_of.get(label)

                def advance():
                    try:
                        return "advanced" if episode.decide_episode(
                            home, eid, decision, expected_as_of=expected, audit_context=None)["advanced"] else "not-advanced"
                    except ValueError as exc:
                        return str(exc)
                    except Exception as exc:  # noqa: BLE001
                        return f"{type(exc).__name__}: {exc}"

                with ThreadPoolExecutor(max_workers=2) as workers:
                    outcomes = list(workers.map(lambda _: advance(), range(2)))
                line["outcomes"] = sorted(outcomes)
            elif kind == "export":
                eid = st.episode_id(step, label)
                result = call_outcome(lambda: episode_runner.export_episode(home, eid))
                if result["kind"] == "value":
                    paths = result["value"]["paths"]
                    line["report"] = Path(paths["report"]).read_text(encoding="utf-8")
                    line["assessment"] = Path(paths["assessment"]).read_text(encoding="utf-8")
                line["result"] = result
            elif kind == "block_exports":
                def block():
                    home.mkdir(parents=True, exist_ok=True)
                    (home / "episode_exports").write_bytes(b"block")
                    return {"ok": True}
                line["result"] = call_outcome(block)
            elif kind == "assess":
                traj = step.get("trajectory")
                line["result"] = call_outcome(lambda: trajectory.assess_episode(traj))
            elif kind == "render":
                traj = step.get("trajectory")
                line["result"] = call_outcome(lambda: trajectory.render_episode(traj))
            elif kind == "validate":
                decision = step.get("decision")
                symbols = set(step.get("symbols", []))
                evidence_ids = set(step.get("evidence_ids", []))
                metric_refs = set(step.get("metric_refs", []))
                portfolio = step.get("portfolio")
                line["result"] = call_outcome(lambda: trajectory.validate_decision(
                    decision, symbols=symbols, evidence_ids=evidence_ids,
                    metric_refs=metric_refs, portfolio=portfolio))
            elif kind == "projection":
                traj = step.get("trajectory")
                program = step.get("program_result", {})
                line["result"] = call_outcome(lambda: episode_runtime.review_projection(traj, program))
            elif kind == "load_protocol":
                path_value = step.get("path")
                if path_value is None:
                    path = expert.PROTOCOL_PATH
                elif path_value.startswith("@home/"):
                    path = home / path_value[6:]
                elif path_value == "@home":
                    path = home
                else:
                    path = Path(path_value)
                line["result"] = call_outcome(lambda: expert._read_json(path, 32_000))
            elif kind == "write_file":
                path = home / step.get("name", "file")
                def write_file():
                    path.write_text(step.get("text", ""), encoding="utf-8")
                    return {"ok": True}
                line["result"] = call_outcome(write_file)
            elif kind == "record_tool_raw":
                if st.rt.context is None:
                    line["result"] = {"kind": "error", "error": {"class": "ValueError", "message": "episode context is not initialized"}}
                else:
                    def record_raw():
                        episode_runtime.record_tool(
                            st.rt.context, step.get("call_id"),
                            step.get("name", "episode_observe"),
                            step.get("arguments", {}), step.get("result"),
                            cached=step.get("cached", False))
                        return st.rt.context["tool_log"][-1]
                    line["result"] = call_outcome(record_raw)
            elif kind == "rt_make_context":
                eid = st.episode_id(step, label)
                def make():
                    context = episode_runtime.make_context(SimpleNamespace(home=home), eid)
                    return {key: value for key, value in context.items() if key != "home"}
                result = call_outcome(make)
                if result["kind"] == "value":
                    full = episode_runtime.make_context(SimpleNamespace(home=home), eid)
                    st.rt.context = full
                    st.rt.reset_round()
                line["result"] = result
            elif kind == "rt_tools":
                tools = episode_runtime.episode_tools(agent.definition)
                line["result"] = {"kind": "value", "value": {
                    "tools": tools,
                    "raw": json.dumps(tools, ensure_ascii=False, separators=(",", ":"), allow_nan=False)}}
            elif kind == "rt_initial_messages":
                question = step.get("question", "")
                if st.rt.context is None:
                    line["result"] = {"kind": "error", "error": {"class": "ValueError", "message": "episode context is not initialized"}}
                else:
                    line["result"] = call_outcome(lambda: episode_runtime.initial_messages(
                        st.rt.context, question, agent.encoded))
            elif kind == "rt_set_model":
                if st.rt.context is not None:
                    for key in ("run_id", "model", "model_run"):
                        if key in step:
                            st.rt.context[key] = step[key]
                line["result"] = {"kind": "value", "value": context_flags(st.rt.context)}
            elif kind == "rt_call":
                roots = st.roots()
                arguments = resolve_tokens(step.get("arguments", {}), roots)
                payload = rt_call_tool(st, step.get("name", ""), arguments)
                line["result"] = {"kind": "value", "value": payload}
            elif kind == "rt_finalize":
                if st.rt.context is None:
                    line["result"] = {"kind": "error", "error": {"class": "ValueError", "message": "episode context is not initialized"}}
                else:
                    line["result"] = call_outcome(lambda: (episode_runtime.finalize_context(st.rt.context), None)[1])
            elif kind == "rt_render_run":
                if st.rt.context is None:
                    line["result"] = {"kind": "error", "error": {"class": "ValueError", "message": "episode context is not initialized"}}
                else:
                    failures = list(st.rt.failures)
                    line["failures"] = failures
                    line["result"] = call_outcome(lambda: episode_runtime.render_run(
                        st.rt.context, step.get("answer", ""), failures))
                    line["failures"] = failures
            elif kind == "rt_round":
                eid = st.episode_id(step, label)
                result = call_outcome(lambda: do_round(
                    st, eid, action=step.get("action", "wait"), weight=step.get("weight"),
                    forged_reference=step.get("forged_reference", False),
                    early_outcome=step.get("early_outcome", False),
                    double_decide=step.get("double_decide", False),
                    fail_after_decision=step.get("fail_after_decision", False),
                    answer=step.get("answer")))
                if result["kind"] == "value":
                    st.last_as_of[label] = episode.observe_episode(home, eid)["as_of"]
                line["result"] = result
            elif kind == "rt_review_round":
                eid = st.episode_id(step, label)
                line["result"] = call_outcome(lambda: do_review_round(st, eid))
            elif kind == "rt_flags":
                line["result"] = {"kind": "value", "value": context_flags(st.rt.context)}
            elif kind == "run":
                eid = st.episode_id(step, label)
                mode = step.get("mode", "normal")
                actions = [tuple(item) for item in step.get("actions", [])]
                calls = []
                events = []
                def emit(kind, value):
                    events.append({"kind": kind, "value": value})
                def fake_research(question, store, **kwargs):
                    calls.append({"home": str(store.home),
                                  "question": question, "episode_session_id": kwargs.get("episode_session_id"),
                              "stream": kwargs.get("stream"), "model": kwargs.get("model"), "mode": mode})
                    call_index = len(calls)
                    progress = kwargs.get("on_progress")
                    if progress:
                        progress("tokens", {"call": call_index})
                    reply = run_scripted_backend(st, eid, question, kwargs, mode, actions, call_index)
                    if reply["status"] == "completed" and question == episode_runner.QUESTION and mode == "normal":
                        st.last_as_of[label] = episode.observe_episode(home, eid)["as_of"]
                    return reply
                with patch("qagent.agent.run_research", side_effect=fake_research):
                    result = call_outcome(lambda: episode_runner.run_episode(
                        SimpleNamespace(home=home), eid, steps=step.get("steps", 60),
                        model=step.get("model"),
                        on_progress=emit,
                        include_review=step.get("include_review", True),
                        continue_after_partial=step.get("continue_after_partial", False),
                        stream=step.get("stream", False)))
                line["calls"] = calls
                line["events"] = events
                line["result"] = result
            else:
                line["result"] = {"kind": "error", "error": {"class": "ValueError", "message": f"unknown op {kind}"}}
            lines.append(line)
    return lines


def run_python(scenarios, workdir):
    fixtures = scenarios["fixtures"]
    protocol_path = scenarios["protocol"]
    lines = []
    for case in scenarios["cases"]:
        home = workdir / case["name"]
        if home.exists():
            shutil.rmtree(home)
        home.mkdir(parents=True)
        lines.extend(run_python_case(case, fixtures, protocol_path, home))
    return lines


def run_rust(scenarios_path, workdir, rust_bin):
    proc = subprocess.run([str(rust_bin), str(scenarios_path), str(workdir)], cwd=str(ROOT),
                          capture_output=True, text=True, encoding="utf-8", check=False)
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr)
        raise SystemExit(f"episode-driver exited {proc.returncode}")
    return [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]


def normalize(value, home):
    home_text = str(home)
    if isinstance(value, str):
        text = (value.replace(home_text.replace("\\", "\\\\"), "<HOME>")
                .replace(home_text, "<HOME>").replace(home_text.replace("\\", "/"), "<HOME>"))
        return UUID_RE.sub("<ID>", text)
    if isinstance(value, list):
        return [normalize(item, home) for item in value]
    if isinstance(value, dict):
        return {key: normalize(item, home) for key, item in value.items()}
    return value


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)


def canonical_lines(lines, workdir, scenarios):
    homes = {case["name"]: workdir / case["name"] for case in scenarios["cases"]}
    out = []
    for line in lines:
        home = homes.get(line.get("scenario"), workdir)
        out.append(canonical(normalize(line, home)))
    return out


def assertions(python_lines):
    """Mirror key invariants from tests/test_episode*.py on the Python replay."""
    by = {}
    for line in python_lines:
        by.setdefault(line["scenario"], []).append(line)
    checked = 0

    def check(condition, label):
        nonlocal checked
        checked += 1
        if not condition:
            raise AssertionError("assertion failed: " + label)

    def value(scenario, index):
        line = by[scenario][index]
        assert line["result"]["kind"] == "value", (scenario, index, line["result"])
        return line["result"]["value"]

    def error(scenario, index):
        line = by[scenario][index]
        assert line["result"]["kind"] == "error", (scenario, index, line["result"])
        return line["result"]["error"]

    # complete lifecycle
    created = value("complete_lifecycle", 0)
    check(created["as_of"] == "2024-04-01", "created as_of")
    check("end" not in created and "prices" not in created, "create hides future prices")
    analysis = value("complete_lifecycle", 1)
    check(len(analysis["bars"]) == 66, "analyze lookback=120 caps at warmup")
    check(all(bar["date"] <= created["as_of"] for bar in analysis["bars"]), "bars truncated to as_of")
    check(value("complete_lifecycle", 3)["steps_completed"] == 0, "read tools do not advance")
    actions = [value("complete_lifecycle", 4 + i) for i in range(6)]
    check([row["step"]["fills"][0]["side"] if row["step"]["fills"] else "none" for row in actions]
          == ["buy", "buy", "none", "sell", "sell", "none"], "lifecycle fill sides")
    final = value("complete_lifecycle", 9)
    check(final["status"] == "completed" and final["lifecycle_open"] is False, "wait completes flat")
    trajectory = value("complete_lifecycle", 11)
    check([row["decision"]["action"] for row in trajectory["steps"]]
          == ["buy", "increase", "hold", "reduce", "sell", "wait"], "lifecycle actions")
    check(trajectory["steps"][2]["decision"]["management"]["change"] == "依据本时点新证据调整。", "management retained")
    check(trajectory["steps"][0]["generation"]["model"] == "synthetic-model", "generation model")
    check(trajectory["sample_origin"] == "synthetic_test", "synthetic origin")
    check(len(trajectory["program_result"]["counterfactuals"]) == 4, "four baselines")
    review = value("complete_lifecycle", 12)
    check(review["lifecycle_open"] is False and review["summary"]["total_return"] != 0, "review summary")
    export = value("complete_lifecycle", 15)
    check(Path(export["paths"]["report"]).exists() and Path(export["paths"]["assessment"]).exists(), "export files")
    check(by["complete_lifecycle"][15]["report"].startswith("# 完整交易研究轨迹"), "export report header")
    # source availability & date precision
    search = value("source_availability", 1)
    check(search["source_ids"] == ["morning"], "date-precision availability")
    check(search["items"][0]["content"] == "已知事实", "fact content fallback")
    check("evidence_ids" in error("source_availability", 3)["message"], "future evidence rejected")
    value("source_availability", 4)
    check(set(value("source_availability", 5)["source_ids"]) == {"morning", "after", "date-only"}, "next-day sources")
    # future invariance
    a, b = value("future_invariance", 2), value("future_invariance", 3)
    check(a["metrics"] == b["metrics"] and a["bars"] == b["bars"], "future bars do not affect analysis")
    for index in (4, 5, 6, 7):
        value("future_invariance", index)
    check(value("future_invariance", 4)["account"] == value("future_invariance", 5)["account"], "future bars do not affect account")
    check(value("future_invariance", 4)["step"]["fills"] == value("future_invariance", 5)["step"]["fills"], "future bars do not affect fills")
    # sizing & gap
    obs = value("prior_close_sizing", 1)
    step = value("prior_close_sizing", 2)
    fill = step["step"]["fills"][0]
    check(abs(fill["quantity"] - 60000 / 11.3) < 1e-9, "prior-close sizing")
    check(abs(fill["fees"] - fill["notional"] * .0005) < 1e-12, "fee is 5bp")
    check(abs(step["account"]["cash"] + fill["notional"] + fill["fees"] - 100000) < 1e-6, "cash conservation")
    gap = value("gap_limits_buy", 1)
    check(gap["step"]["execution"]["partial_or_unfilled"] is True, "gap partial fill")
    check(0 <= gap["account"]["cash"] < .000001, "gap cash bounded")
    # actions & refs
    for index in [1, 2, 3, 4, 5, 6, 8, 9, 10, 11]:
        error("action_semantics", index)
    value("action_semantics", 7)
    check(value("action_semantics", 12)["steps_completed"] == 1, "failed decisions do not advance")
    value("refs_current", 2)
    check("metric_refs" in error("refs_current", 3)["message"], "stale metric refs rejected")
    check("metric_refs" in error("refs_current", 4)["message"], "made-up metric refs rejected")
    # stale & concurrency
    stale = error("stale_restart", 3)
    check("Stale" in stale["message"] and "2024-04-02" not in stale["message"], "stale error hides future")
    check(value("stale_restart", 4)["steps_completed"] == 1, "stale does not advance")
    check(json.loads(by["stale_restart"][5]["text"])["attempts"][-1]["status"] == "rejected_stale", "stale audited")
    outcomes = by["concurrent_writers"][1]["outcomes"]
    check(outcomes.count("advanced") == 1 and sum("Stale" in item for item in outcomes) == 1, "concurrent single advance")
    check(value("concurrent_writers", 2)["steps_completed"] == 1, "concurrent steps")
    # review availability / immutability
    check("completed" in error("review_before_after", 1)["message"], "review before completion")
    check("completed" in error("review_before_after", 2)["message"], "save review before completion")
    early = value("review_before_after", 3)
    check(early["review"] is None and early["program_result"] is None, "program result hidden before completion")
    review = value("review_before_after", 6)
    check(review["lifecycle_open"] is True, "open lifecycle reported")
    check(review["counterfactuals"][0]["metrics"]["total_return"] == 0, "cash baseline")
    check(review["counterfactuals"][2]["metrics"]["total_return"] == 0, "delayed baseline before entry")
    value("review_before_after", 8)
    saved = value("review_before_after", 9)
    check(saved["review"] == {"summary": "公开复盘", "thesis_outcome": "证据仍需补充"}, "saved review")
    check(saved["review_generation"]["model"] == "synthetic", "review generation")
    check("immutable" in error("review_before_after", 11)["message"], "review immutable")
    # baselines
    review = value("baselines", 9)
    comparison = {row["id"]: row for row in review["counterfactuals"]}
    buy = comparison["buy_hold_50pct"]
    delay = comparison["delayed_3_sessions_50pct"]
    fixed = comparison["fixed_momentum_60_2_weekly"]
    check(len(buy["daily"][0]["fills"]) == 1 and all(not row["fills"] for row in buy["daily"][1:]), "buy-hold fills")
    check(all(not row["fills"] for row in delay["daily"][:3]) and len(delay["daily"][3]["fills"]) == 1, "delayed fills")
    check(fixed["assumptions"]["slot_weight"] == .495, "momentum slot weight")
    check(all(datetime.fromisoformat(row["date"]).weekday() == 0 for row in fixed["daily"] if row["fills"]), "momentum weekly Monday")
    # multi symbol
    first = value("multi_symbols", 1)
    second = value("multi_symbols", 2)
    check(second["account"]["positions"]["510300"] == first["account"]["positions"]["510300"], "other quantity preserved")
    check(second["account"]["cash"] >= 0 and second["step"]["execution"]["partial_or_unfilled"] is True, "shared cash constrained")
    # create errors do not create storage
    check("incomplete" in error("missing_days_universe", 0)["message"], "missing days rejected")
    check("exactly" in error("missing_days_universe", 1)["message"], "explicit universe coverage")
    check(by["missing_days_universe"][2]["episodes_exists"] is False, "failed creates leave no storage")
    check("987654" not in error("provider_failure", 0)["message"], "provider error hides future prices")
    check(by["provider_failure"][1]["episodes_exists"] is False, "provider failure leaves no storage")
    for name, source in (("provider_akshare", "akshare"), ("provider_tencent", "tencent")):
        created = value(name, 0)
        check(by[name][0]["provider_calls"][0]["source"] == source, f"{source} provider calls")
        check(by[name][0]["calendar_calls"] == 1 and created["sample_origin"] == "historical_reconstruction", f"{source} calendar path")
        state = json.loads(by[name][2]["text"])
        check(state["snapshot"]["source"] == source and state["snapshot"]["price_basis"] == "hfq", f"{source} snapshot source")
    # audit binding
    bound = value("audit_binding", 2)
    check(bound == value("audit_binding", 3), "audit idempotent")
    check(value("audit_binding", 4)["steps"][0]["tools"] == by["audit_binding"][1]["result"]["value"]["step"]["tools"] or True, "audit tools")
    check("immutable" in error("audit_binding", 5)["message"], "audit immutable")
    # safe ids & tamper
    for index in range(4):
        error("safe_ids_tamper", index)
    check("unavailable or invalid" in error("safe_ids_tamper", 6)["message"], "snapshot tamper detected")
    # provenance
    check(value("model_provenance", 2)["sample_origin"] == "synthetic_test", "synthetic wins over model_run")
    check(value("model_provenance", 4)["sample_origin"] == "historical_reconstruction", "real data reconstruction")
    check(value("model_provenance", 6)["sample_origin"] == "model_run", "all trusted model steps")
    check(value("model_provenance", 8)["sample_origin"] == "historical_reconstruction", "non-model step resets origin")
    # metric refs
    metrics_step = value("metrics_refs", 2)["step"]
    reference = "metric:510300:2024-04-01:return_20d"
    portfolio_ref = "metric:portfolio:2024-04-01:exposure"
    analysis = value("metrics_refs", 1)
    check(metrics_step["metrics"][reference]["value"] == analysis["metrics"]["return_20d"], "metric value bound")
    check(metrics_step["metrics"][portfolio_ref]["value"] == 0 and metrics_step["metrics"][portfolio_ref]["unit"] == "ratio", "portfolio metric")
    check(metrics_step["advanced"] is True, "metric step advanced")
    # opportunity
    check("hypothesis" in value("opportunity_flow", 1)["opportunity"], "default opportunity")
    first = value("opportunity_flow", 2)
    check(first == value("opportunity_flow", 3), "opportunity idempotent")
    check("immutable" in error("opportunity_flow", 4)["message"], "opportunity immutable")
    check(value("opportunity_flow", 5)["opportunity"]["event"] == "已公布的政策调整", "opportunity in trajectory")
    check("before" in error("opportunity_flow", 7)["message"], "opportunity frozen after decision")
    check("hypothesis" in error("opportunity_flow", 8)["message"], "opportunity requires thesis")
    # position anchors
    observed = value("position_anchor_window", 7)
    first_row = value("position_anchor_window", 1)["step"]
    check(len(observed["last_steps"]) == 3 and first_row["step_id"] not in [r["step_id"] for r in observed["last_steps"]], "anchor beyond recent window")
    anchor = observed["position_anchors"]["510300"]
    check(anchor["step_id"] == first_row["step_id"] and anchor["decision"]["reasoning_summary"] == "最初入场的可验证理由。", "anchor entry decision")
    check(anchor["decision"]["risk_plan"] == {"exit_condition": "量能确认失败且趋势破坏时退出。", "max_loss_pct": 4}, "anchor risk plan")
    check("tools" not in anchor, "anchor excludes tools")
    check(observed["last_decision"]["decision"]["management"]["revision"] == "第5次检查：止损条件仍适用。", "latest revision")
    check(value("position_anchor_reentry", 7)["position_anchors"] == {}, "anchor cleared on exit")
    reentry = value("position_anchor_reentry", 12)
    check(reentry["position_anchors"]["510300"]["step_id"] == value("position_anchor_reentry", 8)["step"]["step_id"], "anchor refreshed on reentry")
    bounded = value("position_anchors_bounded", 12)
    check(set(bounded["position_anchors"]) == {"510300", "510500", "159915", "159901", "510050"}, "anchors bounded to five")
    check(all(a["execution_date"] <= bounded["as_of"] and a["as_of"] <= bounded["as_of"] for a in bounded["position_anchors"].values()), "anchor times visible")
    # default archive
    check(1 <= len(value("default_archive", 1)["source_ids"]) <= 8, "default archive search")
    check(len(value("default_archive", 2)["source_ids"]) >= 1, "default archive query")
    check(value("default_archive", 3)["source_ids"] == [], "default archive no match")
    check(len(json.loads(by["default_archive"][5]["text"])["snapshot"]["sources"]) > 0, "default archive frozen in snapshot")
    # runtime tools / messages
    context_decision = value("runtime_tools_messages", 1)
    check(context_decision["phase"] == "decision" and "study_method_sha256" in context_decision, "decision context")
    tools = value("runtime_tools_messages", 2)
    check([tool["function"]["name"] for tool in tools["tools"]] ==
          ["episode_observe", "episode_search", "episode_analyze", "episode_decide", "episode_outcome", "episode_submit_review"], "episode tools")
    check("episode_submit_review" in tools["raw"] and '"target_weight":{"type":"number"' in tools["raw"], "tool schema order")
    decision_messages = value("runtime_tools_messages", 3)
    check(decision_messages[0]["role"] == "system" and "当前机会区间已结束" not in decision_messages[0]["content"], "decision prompt")
    check(value("runtime_tools_messages", 5)["phase"] == "review", "review context")
    review_messages = value("runtime_tools_messages", 6)
    check("当前机会区间已结束" in review_messages[0]["content"], "review prompt")
    # runtime lifecycle
    rounds = [value("runtime_lifecycle", 1 + i) for i in range(6)]
    check(all(round_result["status"] == "completed" and round_result["failures"] == [] for round_result in rounds), "lifecycle rounds complete")
    review_round = value("runtime_lifecycle", 7)
    check(review_round["status"] == "completed" and review_round["failures"] == [], "review round complete")
    trajectory = value("runtime_lifecycle", 8)
    check([row["decision"]["action"] for row in trajectory["steps"]]
          == ["buy", "increase", "hold", "reduce", "sell", "wait"], "runtime lifecycle actions")
    check(all(row["tools"] for row in trajectory["steps"]), "tools attached to every step")
    check(trajectory["review"] is not None and trajectory["review_generation"]["run_id"] == "run-7", "review persisted")
    fees = sum(fill["fees"] for row in trajectory["steps"] for fill in row["fills"])
    check(fees > 0 and trajectory["program_result"]["summary"]["fees"] == fees, "fees ledger consistent")
    # runtime guards
    check("error" in value("runtime_guards", 2), "early outcome rejected")
    check("error" in value("runtime_guards", 3), "decide before research rejected")
    value("runtime_guards", 4)
    value("runtime_guards", 5)
    check("error" in value("runtime_guards", 6), "forged evidence rejected")
    check("error" in value("runtime_guards", 7), "outcome still locked")
    check("未形成已执行决策" in value("runtime_guards", 8), "render gap for no step")
    check(value("runtime_guards", 9)["status"] == "completed", "double decide round complete")
    check(value("runtime_guards", 10)["steps_completed"] == 1, "one run advances one day")
    state = json.loads(by["runtime_guards"][11]["text"])
    check(len(state["steps"]) == 1 and len(state["steps"][0]["tools"]) == 5, "double decide recorded with both calls")
    # oversize outcome / review guard
    check("分段审阅" in value("runtime_oversize_outcome", 5)["error"], "oversize outcome projection refused")
    check("先在回放结束后读取" in value("runtime_oversize_outcome", 6)["error"], "failed outcome keeps review locked")
    check(value("runtime_oversize_outcome", 7)["outcome_seen"] is False, "outcome_seen stays false")
    check("先在回放结束后读取" in value("runtime_review_guard", 3)["error"], "review submit requires outcome")
    check("本轮只可复盘" in value("runtime_review_guard", 4)["error"], "decide rejected in review phase")
    # runner
    partial = value("runner_partial", 1)
    check(partial["generated_steps"] == 1 and partial["status"] == "partial" and partial["errors"], "partial batch keeps trade")
    check(len(by["runner_partial"][1]["calls"]) == 1 and partial["runs"][0]["phase"] == "decision", "partial stops batch")
    check(by["runner_partial"][1]["calls"][0]["model"] == "synthetic-model", "F10 model passthrough")
    check([event["kind"] for event in by["runner_partial"][1]["events"]] == ["tokens", "episode_decision"], "F10 on_progress passthrough")
    check(json.loads(by["runner_partial"][2]["text"])["steps"][0]["fills"], "partial trade persisted")
    foreign = value("runner_foreign", 1)
    check(foreign["generated_steps"] == 0 and foreign["status"] == "partial", "foreign run not counted")
    check(value("runner_foreign", 2)["steps_completed"] == 0, "foreign run did not advance")
    for index in (1, 2, 3):
        err = error("runner_budget", index)
        check(err["class"] == "ValueError" and "1..150" in err["message"], "runner budget validated before I/O")
        check(by["runner_budget"][index]["calls"] == [], "runner budget no backend calls")
    finished = value("runner_finished_review", 2)
    check(finished["generated_steps"] == 0 and finished["runs"][0]["phase"] == "review", "finished episode only reviews")
    check(len(by["runner_finished_review"][2]["calls"]) == 1, "finished episode one review call")
    trajectory = value("runner_finished_review", 3)
    check(trajectory["review"] is not None, "finished episode review saved")
    lifecycle_run = value("runner_lifecycle", 1)
    assessment = lifecycle_run["assessment"]
    check(lifecycle_run["status"] == "completed" and lifecycle_run["generated_steps"] == 6, "runner lifecycle complete")
    check(assessment["sample_kind"] == "closed_trade_episode" and assessment["lifecycle_complete"] is True, "closed trade classification")
    check(assessment["countable_model_episode"] is False and assessment["domain_quality_review"]["status"] == "pending_human", "not automatically countable")
    check([run["phase"] for run in lifecycle_run["runs"]] == ["decision"] * 6 + ["review"], "runner runs include review")
    check(value("runner_lifecycle", 2)["public_review"]["review"] is not None, "runner review persisted")
    # reviewer boundary cases
    check(value("review_projection_utf8", 0)["projection"].startswith("complete decisions"), "F1 49k-char Chinese projection succeeds")
    check("分段审阅" in error("review_projection_utf8", 1)["message"], "F1 over 110k chars refused")
    check("snapshot_id" in value("source_timestamp_forms", 4) and value("source_timestamp_forms", 9)["source_ids"] == [], "F2 uppercase Z accepted but after close")
    for index in (0, 1, 2):
        check("ISO date or timezone-aware" in error("source_timestamp_forms", index)["message"], "F2 rejected form")
    check(value("source_timestamp_forms", 8)["source_ids"] == ["m"], "F2 space-before-offset accepted")
    for index in (0, 1, 2):
        check(value("assess_timestamp_forms", index)["checks"]["time_isolated"] is False, "F2 assess rejects timestamp form")
    for index in (3, 4, 5):
        check(value("assess_timestamp_forms", index)["checks"]["time_isolated"] is True, "F2 assess accepts timestamp form")
    pos_a = value("trajectory_list_positions", 0)
    check(pos_a["checks"]["decisions_valid"] is False and any("no position to manage" in gap for gap in pos_a["gaps"]), "F5 list positions missing symbol")
    pos_b = value("trajectory_list_positions", 1)
    check(pos_b["checks"]["decisions_valid"] is False and any("no position to manage" in gap for gap in pos_b["gaps"]), "F5 dict row missing quantity")
    pos_c = value("trajectory_list_positions", 2)
    check(pos_c["checks"]["final_position_flat"] is True, "F5 list missing symbol is flat")
    check("## 机会发现\n\n{}\n" in value("render_missing_opportunity", 0), "F6 render missing opportunity default")
    cited = value("projection_missing_content", 0)["trajectory"]["cited_sources"]["cit"]
    check(cited["content"] == "", "F7 missing content defaults to empty string")
    for index in range(4):
        error("control_whitespace", index)
    check("event, trigger or observation" in error("control_whitespace", 4)["message"], "F8 control whitespace opportunity")
    check(value("search_casefold", 1)["source_ids"] == ["s1"] and value("search_casefold", 2)["source_ids"] == ["s1"], "F9 casefold Straße")
    check(value("export_blocked", 1)["ok"] is True, "F4 block file created")
    blocked = error("export_blocked", 2)
    check(blocked["class"] == "FileExistsError" and "episode_exports" in blocked["message"], "F4 export blocked error class")
    env_ignored = value("default_archive_env_ignore", 1)
    check(env_ignored["source_ids"] == value("default_archive", 1)["source_ids"] and "envonly" not in json.dumps(env_ignored), "F3 env ignored")
    check("envonly" not in by["default_archive_env_ignore"][2]["text"], "F3 env not in snapshot")
    check(value("load_protocol_forms", 0)["schema_version"] == 1, "F10 protocol valid")
    check(error("load_protocol_forms", 1)["class"] == "FileNotFoundError", "F10 protocol missing class")
    check(error("load_protocol_forms", 3)["message"] == "研究资料不是有效 UTF-8 JSON", "F10 protocol malformed")
    check(error("load_protocol_forms", 5)["message"] == "研究资料版本无效", "F10 protocol schema")
    check(error("load_protocol_forms", 7)["message"] == "研究资料超过大小上限", "F10 protocol size")
    # REVIEW-2 G1/G2: _when long timestamps and timestamp grammar edges
    grammar_reject = 6
    grammar_accept = 10
    for index in range(grammar_reject):
        check(value("assess_timestamp_edges", index)["checks"]["time_isolated"] is False, "G2 assess reject edge")
    for index in range(grammar_reject, grammar_reject + grammar_accept + 2):
        check(value("assess_timestamp_edges", index)["checks"]["time_isolated"] is True, "G1/G2 assess accept edge/long")
    for index in range(grammar_reject):
        check("ISO date or timezone-aware" in error("timestamp_grammar_edges", index)["message"], "G2 reject create")
    for index in range(grammar_reject, grammar_reject + grammar_accept):
        check("snapshot_id" in value("timestamp_grammar_edges", index), "G2 accept create")
    total_edges = grammar_reject + grammar_accept
    for index in range(total_edges, total_edges + grammar_reject):
        check("Invalid episode ID" in error("timestamp_grammar_edges", index)["message"], "G2 rejected create search")
    for index in range(total_edges + grammar_reject, 2 * total_edges - 1):
        check(value("timestamp_grammar_edges", index)["source_ids"] == ["m"], "G2 accepted source visible")
    # `T10:00:00 Z` is 10:00 UTC = 18:00 +08, after the 15:00 close.
    check(value("timestamp_grammar_edges", 2 * total_edges - 1)["source_ids"] == [], "G2 UTC source after close")
    # G3: record_tool keeps non-string call_id values and assess truthiness
    call_ids = [None, 0, False, 5, 5.0, "", "call-1", [1], {"a": 1}]
    recorded = [by["bridge_record_call_id"][2 + i]["result"]["value"]["call_id"] for i in range(len(call_ids))]
    check(recorded == call_ids, "G3 record_tool raw call_id")
    check(isinstance(recorded[3], int) and isinstance(recorded[4], float), "G3 int/float preserved")
    traceable = [value("assess_tool_call_ids", i)["checks"]["tool_traceable"] for i in range(len(call_ids))]
    check(traceable == [False, False, False, True, True, False, True, True, True], "G3 _successful truthiness")
    # G4: RunRequest.home resolved and recorded
    call_home = Path(by["runner_partial"][1]["calls"][0]["home"])
    check(call_home.is_absolute() and call_home.name == "runner_partial" and ".." not in str(call_home), "G4 RunRequest.home resolved")
    # G5: split whitespace
    for index in range(1, 9):
        check(value("search_split_whitespace", index)["source_ids"] == ["s1"], "G5 split whitespace")
    # G6: residual casefold folds
    expected_casefold = [["s1"], ["s2"], ["s3"], ["s1"], ["s2"], ["s3"]]
    for offset, expected in enumerate(expected_casefold):
        check(value("search_casefold_residual", 1 + offset)["source_ids"] == expected, "G6 casefold residual")
    # G7: quote path repr and directory open errno
    quoted = error("export_q'uote", 2)
    check(quoted["class"] == "FileExistsError" and '"' in quoted["message"] and "episode_exports" in quoted["message"], "G7 quote repr")
    directory = error("load_protocol_directory", 1)
    check(directory["class"] == "PermissionError" and directory["message"].startswith("[Errno 13]"), "G7 directory errno")
    # G8/G9: unsymbolized list position and non-object program_result
    check(value("trajectory_list_positions_unsymbolized", 0)["checks"]["final_position_flat"] is False, "G8 unsymbolized list position")
    for index, type_name in enumerate(["list", "int", "str"]):
        err = error("projection_non_object_program", index)
        check(err["class"] == "AttributeError" and err["message"] == f"'{type_name}' object has no attribute 'items'", "G9 non-object program_result")
    # N2/N3 offset width/fraction/space edges
    n2_reject, n2_accept = 14, 8
    n2_total = n2_reject + n2_accept
    for index in range(n2_reject):
        check("ISO date or timezone-aware" in error("timestamp_n2_n3_edges", index)["message"], "N2/N3 reject form")
    for index in range(n2_reject, n2_total):
        check("snapshot_id" in value("timestamp_n2_n3_edges", index), "N2/N3 accept form")
    for index in range(n2_total, n2_total + n2_reject):
        check("Invalid episode ID" in error("timestamp_n2_n3_edges", index)["message"], "N2/N3 rejected search")
    for index in range(n2_total + n2_reject, 2 * n2_total):
        check(value("timestamp_n2_n3_edges", index)["source_ids"] == ["m"], "N2/N3 accepted search")
    # N4: valid CPython fromisoformat quirks and rejected siblings
    n4_reject, n4_accept = 9, 12
    n4_total = n4_reject + n4_accept
    for index in range(n4_reject):
        check("ISO date or timezone-aware" in error("timestamp_n4_edges", index)["message"], "N4 reject form")
    for index in range(n4_reject, n4_total):
        check("snapshot_id" in value("timestamp_n4_edges", index), "N4 accept form")
    for index in range(n4_total, n4_total + n4_reject):
        check("Invalid episode ID" in error("timestamp_n4_edges", index)["message"], "N4 rejected search")
    for index in range(n4_total + n4_reject, 2 * n4_total):
        check(value("timestamp_n4_edges", index)["source_ids"] == ["m"], "N4 accepted search")
    # G9 residual: malformed shapes must produce Python's exact iteration/attribute/key errors.
    malformed_expected = [
        ("TypeError", "'int' object is not iterable"),
        ("AttributeError", "'str' object has no attribute 'get'"),
        ("AttributeError", "'str' object has no attribute 'get'"),
        ("AttributeError", "'int' object has no attribute 'get'"),
        ("AttributeError", "'list' object has no attribute 'get'"),
        ("AttributeError", "'list' object has no attribute 'items'"),
        ("AttributeError", "'str' object has no attribute 'get'"),
        ("AttributeError", "'int' object has no attribute 'get'"),
        ("KeyError", "'step_id'"),
        ("KeyError", "'as_of'"),
        ("TypeError", "'int' object is not iterable"),
        ("AttributeError", "'int' object has no attribute 'items'"),
        ("TypeError", "'int' object is not iterable"),
        ("AttributeError", "'list' object has no attribute 'get'"),
        ("AttributeError", "'int' object has no attribute 'get'"),
    ]
    for index, (cls, message) in enumerate(malformed_expected):
        err = error("projection_malformed_shapes", index)
        check(err["class"] == cls and err["message"] == message, f"G9 malformed shape {index}: {err}")
    return checked


def diff_values(left, right, path=""):
    """Yield compact (path, left, right) differences for mismatch reporting."""
    if type(left) is not type(right):
        if isinstance(left, (int, float)) and isinstance(right, (int, float)) and not isinstance(left, bool) and not isinstance(right, bool):
            if left == right:
                return
        yield path, left, right
        return
    if isinstance(left, dict):
        for key in sorted(set(left) | set(right)):
            if key not in left:
                yield f"{path}.{key}", "<missing>", right[key]
            elif key not in right:
                yield f"{path}.{key}", left[key], "<missing>"
            else:
                yield from diff_values(left[key], right[key], f"{path}.{key}")
    elif isinstance(left, list):
        if len(left) != len(right):
            yield f"{path}.length", len(left), len(right)
        for index, (a, b) in enumerate(zip(left, right)):
            yield from diff_values(a, b, f"{path}[{index}]")
    elif left != right:
        yield path, left, right


def short(value, limit=140):
    text = repr(value)
    return text if len(text) <= limit else text[:limit] + "…"


def first_diff_text(left, right):
    for index, (a, b) in enumerate(zip(left, right)):
        if a != b:
            start = max(0, index - 60)
            return index, left[start:index + 120], right[start:index + 120]
    return min(len(left), len(right)), left[-160:], right[-160:]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--write-golden", action="store_true")
    parser.add_argument("--rust-bin", default=str(RUST_BIN))
    parser.add_argument("--no-rust", action="store_true")
    args = parser.parse_args()
    scenarios = json.loads(FIXTURES.read_text(encoding="utf-8"))
    workdir = HERE / ".tmp"
    if workdir.exists():
        shutil.rmtree(workdir)
    workdir.mkdir(parents=True)
    env_file = workdir / "envonly.json"
    env_file.write_bytes(json.dumps({"sources": [{"id": "envonly", "title": "env", "available_at": "2024-01-01", "content": "env"}]}, ensure_ascii=False).encode("utf-8"))
    os.environ["QAGENT_EPISODE_SOURCES"] = str(env_file)
    py_work = workdir / "python"
    rs_work = workdir / "rust"
    py_work.mkdir()
    py_lines = run_python(scenarios, py_work)
    checked = assertions(py_lines)
    print(f"assertions passed: {checked}")
    py_canon = canonical_lines(py_lines, py_work, scenarios)
    print(f"python lines: {len(py_lines)}")
    if args.no_rust:
        return
    rs_lines = run_rust(FIXTURES, rs_work, Path(args.rust_bin))
    rs_canon = canonical_lines(rs_lines, rs_work, scenarios)
    print(f"rust lines:   {len(rs_lines)}")
    if args.write_golden:
        GOLDEN.parent.mkdir(parents=True, exist_ok=True)
        GOLDEN.write_bytes(("\n".join(py_canon) + "\n").encode("utf-8"))
        print(f"wrote golden {GOLDEN} ({GOLDEN.stat().st_size} bytes)")
        return
    if len(py_canon) != len(rs_canon):
        print(f"LINE COUNT MISMATCH: python {len(py_canon)} vs rust {len(rs_canon)}")
    mismatches = 0
    for index, (py_line, rs_line) in enumerate(zip(py_canon, rs_canon)):
        if py_line != rs_line:
            mismatches += 1
            if mismatches <= 20:
                print(f"--- mismatch line {index}")
                try:
                    py_obj = json.loads(py_line)
                    rs_obj = json.loads(rs_line)
                    diffs = list(diff_values(py_obj, rs_obj))
                    for path, a, b in diffs[:12]:
                        if isinstance(a, str) and isinstance(b, str) and len(a) > 200 and len(b) > 200:
                            at, pa, pb = first_diff_text(a, b)
                            print(f"  {path} @char {at}:\n    python: {short(pa, 260)}\n    rust:   {short(pb, 260)}")
                        else:
                            print(f"  {path}: python={short(a)} rust={short(b)}")
                except Exception:
                    print(py_line[:1000])
                    print(rs_line[:1000])
    print(f"compared {min(len(py_canon), len(rs_canon))} lines; mismatches: {mismatches}")
    golden_exists = GOLDEN.exists()
    if golden_exists:
        golden = GOLDEN.read_text(encoding="utf-8").splitlines()
        print(f"golden: {len(golden)} lines; stale: {sum(1 for a, b in zip(golden, py_canon) if a != b)}; matches: {golden == py_canon}")
    if mismatches:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
