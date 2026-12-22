"""Offline Python↔Rust differential for the qagent-agent direct port.

Runs `agent.run_research` from the original Python source against the same scenarios as
the Rust `agent-driver` (FakeClient / FakeStore / patched data fixtures, no network, no
real model) and compares the compact JSON observations byte for byte.

Usage (from the repository root):
    .venv\\Scripts\\python.exe rust\\qagent-agent\\tests\\differential.py
    .venv\\Scripts\\python.exe rust\\qagent-agent\\tests\\differential.py --write-golden

`--write-golden` writes `tests/golden/scenarios.json` and `tests/golden/expected.jsonl`
(the Python observations) so `cargo test --test golden` replays them without Python.
"""

import contextlib
import copy
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import SimpleNamespace as NS
from unittest import mock

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "src"))

from qagent import agent, data as qagent_data, expert as qagent_expert, planning  # noqa: E402

HERE = Path(__file__).resolve().parent
SCENARIOS_PATH = HERE / "scenarios.json"
GOLDEN_DIR = HERE / "golden"
GOLDEN_EXPECTED = GOLDEN_DIR / "expected.jsonl"
GOLDEN_SCENARIOS = GOLDEN_DIR / "scenarios.json"
DRIVER = HERE.parent / "target" / "debug" / "agent-driver.exe"

ENV_KEYS = (
    "LLM_API_KEY", "FEISHU_APP_SECRET", "QAGENT_CONFIG", "LLM_MODEL", "LLM_BASE_URL",
    "SSL_CERT_FILE", "SSL_CERT_DIR", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY",
    "http_proxy", "https_proxy", "all_proxy", "no_proxy",
)
ISO_UTC = __import__("re").compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?\+00:00$")
ISO_UTC_ANY = __import__("re").compile(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?\+00:00")
FETCHED_EMBEDDED = __import__("re").compile(r'("fetched_at":\s*")\d{4}-\d{2}-\d{2}T[^"]*?\+00:00"')

# ---------------------------------------------------------------------------
# Fixtures (synthetic, like tests/test_planning.py)
# ---------------------------------------------------------------------------

NOW = datetime(2026, 9, 21, 10, 0, tzinfo=planning.MARKET_TZ)
LAST_CLOSE = NOW.replace(day=25, hour=15)
WEEKEND = NOW.replace(day=26, hour=18)


def allocation(**changes):
    value = {
        "strategy_id": "etf_momentum_60_2_weekly", "strategy_version": 1, "universe_version": 1,
        "price_basis": "hfq", "status": "success", "signal_date": "2026-09-18",
        "execution_date": "2026-09-21", "next_execution_date": "2026-09-28",
        "action": "rebalance", "snapshot_id": "fixture",
        "target_weights": {"510300": .495, "510500": .495, "518880": 0}, "cash_weight": .01,
        "source": "synthetic daily bars",
        "data": [{"symbol": "510300", "rank": 1}, {"symbol": "510500", "rank": 2}],
        "warnings": [],
    }
    value.update(changes)
    return value


def portfolio(cash=10000, positions=None, **changes):
    return dict({"cash": cash, "positions": positions or [], "as_of": NOW.isoformat()}, **changes)


def quotes(stamp=NOW, **prices):
    prices = prices or {"510300": 10, "510500": 10, "518880": 10}
    return {"source": "synthetic raw quotes", "fetched_at": stamp.isoformat(), "data": [
        {"symbol": s, "latest_price": p, "quote_time": stamp.isoformat()} for s, p in prices.items()]}


def allocation_with_snapshot():
    value = allocation()
    value["_snapshot"] = {
        "strategy_id": "etf_momentum_60_2_weekly",
        "price_basis": "hfq",
        "dates": ["2026-09-17", "2026-09-18"],
        "prices": {"510300": [9.9, 10.0], "510500": [9.8, 9.9]},
        "source": "synthetic daily bars",
    }
    return value


# ---------------------------------------------------------------------------
# Model response helpers (raw OpenAI-ish response bodies)
# ---------------------------------------------------------------------------


def resp_tool(call_id, name, arguments, reasoning="reasoning roundtrip"):
    return {"message": {"choices": [{"message": {
        "content": None,
        "reasoning_content": reasoning,
        "tool_calls": [{"id": call_id, "type": "function",
                        "function": {"name": name,
                                     "arguments": json.dumps(arguments, ensure_ascii=False)}}],
    }}]}}


def resp_tools(calls, reasoning="reasoning roundtrip"):
    return {"message": {"choices": [{"message": {
        "content": None,
        "reasoning_content": reasoning,
        "tool_calls": [{"id": call_id, "type": "function",
                        "function": {"name": name,
                                     "arguments": json.dumps(arguments, ensure_ascii=False)}}
                       for call_id, name, arguments in calls],
    }}]}}


def resp_raw_call(call, reasoning="reasoning roundtrip"):
    """A tool call whose function object is scripted verbatim (missing/non-string name)."""
    return {"message": {"choices": [{"message": {
        "content": None,
        "reasoning_content": reasoning,
        "tool_calls": [call],
    }}]}}


def resp_raw_arguments(call_id, name, raw_arguments, reasoning="reasoning roundtrip"):
    """A tool call carrying a raw JSON argument string (NaN/Infinity/malformed JSON)."""
    return resp_raw_call(
        {"id": call_id, "type": "function",
         "function": {"name": name, "arguments": raw_arguments}},
        reasoning=reasoning,
    )


def resp_text_finish(content, finish_reason=None, present=False, tool_calls=None):
    """Text response with an explicit/absent `finish_reason` and optional tool_calls."""
    message = {"content": content}
    if tool_calls is not None:
        message["tool_calls"] = tool_calls
    choice = {"message": message}
    if present or finish_reason is not None:
        choice["finish_reason"] = finish_reason
    return {"message": {"choices": [choice]}}

def resp_text(content):
    return {"message": {"choices": [{"message": {"content": content}}]}}


def resp_reply(text, reasoning=None):
    message = {"content": json.dumps({"reply": text}, ensure_ascii=False)}
    if reasoning is not None:
        message["reasoning_content"] = reasoning
    return {"message": {"choices": [{"message": message}]}}


def sections_text(evidence="未知", reasoning_unknown=None):
    values = {key: ("待验证" if key != "证据" else evidence) for key in agent.SECTIONS}
    return json.dumps(values, ensure_ascii=False)


def resp_sections(evidence="未知"):
    return resp_text(sections_text(evidence))


def resp_error(cls, message):
    return {"error": {"class": cls, "message": message}}


def resp_cancelled():
    return {"cancelled": True}


# ---------------------------------------------------------------------------
# Fake doubles mirroring `src/testing.rs`
# ---------------------------------------------------------------------------


class FakeStore:
    def __init__(self, run_id="test-run"):
        self.events = []
        self.finished = None
        self.create_calls = []
        self.finish_calls = []
        self.memories = []
        self.runs = {}
        self.run_order = []
        self.snapshots = {}
        self.run_id = run_id

    def _add_run(self, run):
        self.runs[run["id"]] = run
        self.run_order.append(run["id"])

    def with_run(self, id, question, status, result):
        self._add_run({"id": id, "question": question, "kind": "research", "status": status,
                       "result": copy.deepcopy(result), "events": []})
        return self

    def with_memory(self, id, text, category, status, updated_at=None):
        memory = {"id": id, "text": text, "source": "user", "category": category,
                  "pending": status == "pending", "status": status}
        if updated_at is not None:
            memory["updated_at"] = updated_at
            memory["created_at"] = updated_at
        self.memories.append(memory)
        return self

    def create_run(self, question, kind="research"):
        self.create_calls.append((question, kind))
        run_id = self.run_id
        if run_id in self.runs:
            run_id += "-2"
        self._add_run({"id": run_id, "question": question, "kind": kind, "status": "running",
                       "result": None, "events": []})
        return run_id

    def event(self, run_id, kind, payload):
        record = {"kind": kind, "payload": copy.deepcopy(payload)}
        self.events.append(record)
        if run_id in self.runs and isinstance(self.runs[run_id].get("events"), list):
            self.runs[run_id]["events"].append(copy.deepcopy(record))

    def finish_run(self, run_id, result, status="completed"):
        self.finish_calls.append((run_id, copy.deepcopy(result), status))
        self.finished = copy.deepcopy(result)
        if run_id in self.runs:
            self.runs[run_id]["result"] = copy.deepcopy(result)
            self.runs[run_id]["status"] = status
            self.runs[run_id].setdefault("question", "")
        else:
            self._add_run({"id": run_id, "question": "", "kind": "research", "status": status,
                           "result": copy.deepcopy(result), "events": []})

    def get_run(self, run_id):
        if not isinstance(run_id, str) or run_id not in self.runs:
            raise ValueError("运行不存在")
        return copy.deepcopy(self.runs[run_id])

    def list_runs(self):
        return [{"id": self.runs[id]["id"], "question": self.runs[id]["question"],
                 "kind": self.runs[id]["kind"], "status": self.runs[id]["status"]}
                for id in self.run_order]

    def memory_list(self, status="approved"):
        if status not in ("approved", "pending", "rejected"):
            raise ValueError("无效记忆状态")
        return [copy.deepcopy(m) for m in self.memories if m.get("status") == status]

    def memory_add(self, text, source="user", pending=False, category="general"):
        memory = {"id": f"memory-{len(self.memories) + 1}", "text": text, "source": source,
                  "category": category, "pending": pending,
                  "status": "pending" if pending else "approved"}
        self.memories.append(memory)
        return copy.deepcopy(memory)

    def save_snapshot(self, payload):
        canonical = json.dumps(payload, ensure_ascii=False, sort_keys=True,
                               separators=(",", ":"), allow_nan=False)
        snapshot_id = hashlib.sha256(canonical.encode("utf-8")).hexdigest()
        self.snapshots[snapshot_id] = copy.deepcopy(payload)
        return snapshot_id

    def record_experiment(self, run_id, params, snapshot_id, result):
        stored = dict(result)
        stored["holdout_previously_viewed"] = False
        row = {"id": f"experiment-{len(self.runs) + 1}", "run_id": run_id, "params": copy.deepcopy(params),
               "snapshot_id": snapshot_id, "result": copy.deepcopy(stored),
               "status": result.get("status", "completed")}
        return copy.deepcopy(row)


class FakeStoreWithHome(FakeStore):
    def __init__(self, home, run_id="test-run"):
        super().__init__(run_id)
        self.home = home


def make_exception(cls, message):
    if cls == "KeyboardInterrupt":
        return KeyboardInterrupt()
    builtins = {
        "ValueError": ValueError, "TypeError": TypeError, "KeyError": KeyError,
        "TimeoutError": TimeoutError, "OSError": OSError, "AttributeError": AttributeError,
        "RuntimeError": RuntimeError, "OverflowError": OverflowError,
        "ArithmeticError": ArithmeticError, "StopIteration": StopIteration,
        "IndexError": IndexError, "FileNotFoundError": FileNotFoundError,
    }
    if cls in builtins:
        return builtins[cls](message)
    if cls == "JSONDecodeError":
        return json.JSONDecodeError(message, "", 0)
    return type(cls, (Exception,), {})(message)


class FakeClient:
    def __init__(self, responses, cancel_event=None, cancel_after_first=False):
        self.responses = iter(responses)
        self.requests = []
        self.cancel_event = cancel_event
        self.cancel_after_first = cancel_after_first
        self.chat = NS(completions=NS(create=self.create))

    def _response_object(self, raw):
        if "error" in raw:
            error = raw["error"]
            raise make_exception(error.get("class", "ValueError"), error.get("message", ""))
        if raw.get("cancelled"):
            raise KeyboardInterrupt()
        body = raw["message"]
        if "choices" in body:
            choice_raw = body["choices"][0]
            message = choice_raw["message"]
            usage = body.get("usage")
        else:
            choice_raw = {}
            message = body
            usage = body.get("usage")
        content = message.get("content")
        raw_tool_calls = message.get("tool_calls")
        if raw_tool_calls is None:
            tool_calls = []
        elif isinstance(raw_tool_calls, list):
            tool_calls = []
            for call in raw_tool_calls:
                if isinstance(call, dict):
                    if "function" in call:
                        function = call["function"]
                        if isinstance(function, dict):
                            function = NS(name=function.get("name"),
                                          arguments=function.get("arguments"))
                        tool_calls.append(NS(id=call.get("id"), function=function))
                    else:
                        tool_calls.append(NS(id=call.get("id")))
                else:
                    # Non-object array items stay raw (agent attribute access fails).
                    tool_calls.append(call)
        else:
            # Truthy non-list tool_calls are preserved for the agent's `or []` path.
            tool_calls = raw_tool_calls
        choice = NS(message=NS(
            content=content,
            reasoning_content=message.get("reasoning_content"),
            tool_calls=tool_calls,
        ))
        # Keep `finish_reason` present (even null) when scripted; absent otherwise.
        if "finish_reason" in choice_raw:
            choice.finish_reason = choice_raw["finish_reason"]
        response = NS(choices=[choice])
        if usage is not None:
            response.usage = NS(model_dump=lambda exclude_none=True, _u=usage: copy.deepcopy(_u))
        return response

    def create(self, **kwargs):
        self.requests.append(json.loads(json.dumps(kwargs, ensure_ascii=False)))
        try:
            raw = next(self.responses)
        except StopIteration:
            raise StopIteration()
        response = self._response_object(raw)
        if self.cancel_after_first and self.cancel_event is not None:
            self.cancel_event.set()
        return response


# ---------------------------------------------------------------------------
# Observation normalization (identical to the Rust driver)
# ---------------------------------------------------------------------------


def normalize(value, home, root):
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if key == "updated_at" and isinstance(item, str):
                out[key] = "<TS>"
            elif key == "seconds" and isinstance(item, (int, float)) and not isinstance(item, bool):
                out[key] = 0
            elif key == "fetched_at" and isinstance(item, str) and ISO_UTC.match(item):
                out[key] = "<TS>"
            else:
                out[key] = normalize(item, home, root)
        return out
    if isinstance(value, list):
        return [normalize(item, home, root) for item in value]
    if isinstance(value, str):
        if home:
            value = value.replace(home, "<HOME>")
        if root:
            value = value.replace(root, "<ROOT>")
        if 'fetched_at' in value:
            value = FETCHED_EMBEDDED.sub(r'\1<TS>"', value)
        return value
    return value


def normalize_text(text, home, root):
    text = ISO_UTC_ANY.sub("<TS>", text)
    if home:
        text = text.replace(home, "<HOME>")
    if root:
        text = text.replace(root, "<ROOT>")
    return text


def request_observation(client):
    return client.requests


def run_python(scenario):
    env_snapshot = {key: os.environ.get(key) for key in ENV_KEYS}
    for key in ENV_KEYS:
        os.environ.pop(key, None)
    for key, value in (scenario.get("env") or {}).items():
        os.environ[key] = value
    home = ""
    stack = contextlib.ExitStack()
    try:
        options = scenario.get("options") or {}
        store = FakeStore()
        if options.get("home"):
            home = tempfile.mkdtemp(prefix="qagent-agent-py-")
            store = FakeStoreWithHome(home)
            if options.get("paper_fixture"):
                source = Path(options["paper_fixture"])
                shutil.copytree(source, Path(home), dirs_exist_ok=True)
        for run in scenario.get("runs", []):
            store.with_run(run["id"], run.get("question", ""), run.get("status", "completed"),
                           run.get("result", None))
        for memory in scenario.get("memories", []):
            store.with_memory(memory.get("id", "memory-1"), memory.get("text", ""),
                              memory.get("category", "general"), memory.get("status", "approved"),
                              memory.get("updated_at"))
        cancel_event = threading.Event()
        cancel_mode = options.get("cancel", "")
        if cancel_mode == "before":
            cancel_event.set()
        client = None
        if options.get("client") != "env":
            responses = [copy.deepcopy(item) for item in scenario.get("responses", [])]
            client = FakeClient(responses, cancel_event=cancel_event,
                                cancel_after_first=cancel_mode == "after_first_response")

        dispatcher_cfg = scenario.get("dispatcher") or {}
        data_cfg = dispatcher_cfg.get("data")
        if data_cfg:
            for name, result in (data_cfg.get("results") or {}).items():
                stack.enter_context(mock.patch.object(
                    qagent_data, name,
                    new=lambda *args, _r=copy.deepcopy(result), **kwargs: copy.deepcopy(_r)))
            for name, error in (data_cfg.get("errors") or {}).items():
                def raiser(*args, _e=copy.deepcopy(error), **kwargs):
                    raise make_exception(_e.get("class", "ValueError"), _e.get("message", ""))
                stack.enter_context(mock.patch.object(qagent_data, name, new=raiser))
        if options.get("planning_now"):
            fixed = datetime.fromisoformat(options["planning_now"])
            stack.enter_context(mock.patch.object(planning, "_now", return_value=fixed))
        if options.get("expert_paths"):
            paths = options["expert_paths"]
            stack.enter_context(mock.patch.object(agent, "FRAMEWORK_PATH", Path(paths["framework"])))
            knowledge = Path(paths["knowledge"])
            stack.enter_context(mock.patch.object(qagent_expert, "KNOWLEDGE", knowledge))
            stack.enter_context(mock.patch.object(qagent_expert, "PROTOCOL_PATH", knowledge / "expert_protocol.json"))
            stack.enter_context(mock.patch.object(qagent_expert, "CASES_PATH", knowledge / "historical_cases.json"))

        overrides = dispatcher_cfg.get("overrides") or {}
        default = dispatcher_cfg.get("default")
        if overrides or default is not None:
            original = agent.dispatch

            def outcome(spec):
                if "error" in spec:
                    error = spec["error"]
                    raise make_exception(error.get("class", "ValueError"), error.get("message", ""))
                return copy.deepcopy(spec.get("result", None))

            def patched_dispatch(name, arguments, run_store, run_id, allowed_files,
                                 portfolio=None, working_memory=None, recall_ids=None,
                                 paper_context=None):
                if default is not None:
                    return outcome(default)
                if name in overrides:
                    return outcome(overrides[name])
                return original(name, arguments, run_store, run_id, allowed_files,
                                portfolio=portfolio, working_memory=working_memory,
                                recall_ids=recall_ids, paper_context=paper_context)

            stack.enter_context(mock.patch.object(agent, "dispatch", new=patched_dispatch))

        if options.get("client_failure"):
            error = options["client_failure"]
            stack.enter_context(mock.patch.object(
                agent, "client_from_env",
                side_effect=make_exception(error.get("class", "ValueError"),
                                           error.get("message", ""))))
        if options.get("export_failure"):
            error = options["export_failure"]
            stack.enter_context(mock.patch.object(
                agent, "export_memory",
                side_effect=make_exception(error.get("class", "OSError"),
                                           error.get("message", ""))))

        progress = []
        kwargs = {}
        if "previous" in options and options["previous"] is not None:
            kwargs["previous"] = copy.deepcopy(options["previous"])
        if options.get("allowed_files") is not None:
            kwargs["allowed_files"] = list(options["allowed_files"])
        if options.get("parent_run_id") is not None:
            kwargs["parent_run_id"] = options["parent_run_id"]
        if options.get("portfolio") is not None:
            kwargs["portfolio"] = copy.deepcopy(options["portfolio"])
        if "local_context" in options:
            kwargs["local_context"] = options["local_context"]
        if options.get("paper_session_id") is not None:
            kwargs["paper_session_id"] = options["paper_session_id"]
        if options.get("episode_session_id") is not None:
            kwargs["episode_session_id"] = options["episode_session_id"]
        if options.get("stream"):
            kwargs["stream"] = True
        kwargs["cancel_event"] = cancel_event
        progress_raise = options.get("progress_raise")
        if isinstance(progress_raise, dict):
            _kind = progress_raise.get("kind")
            _message = progress_raise.get("message", "progress boom")
            def on_progress(*event, _k=_kind, _m=_message):
                if _k is None or event[0] == _k:
                    raise ValueError(_m)
                progress.append(event)
        elif progress_raise is not None:
            def on_progress(*event, _m=progress_raise):
                raise ValueError(_m)
        else:
            on_progress = lambda *event: progress.append(event)
        kwargs["on_progress"] = on_progress

        observation = {"name": scenario["name"]}
        try:
            result = agent.run_research(scenario.get("question", ""), store, client,
                                        options.get("model", "fake"), **kwargs)
        except BaseException as error:  # noqa: BLE001 - report the original failure class
            observation["error"] = {"class": type(error).__name__, "message": str(error)}
        else:
            observation["result"] = result
            observation["events"] = copy.deepcopy(store.events)
            observation["requests"] = request_observation(client) if client is not None else []
            observation["progress"] = [[kind, value] for kind, value in progress]
            observation["finished"] = copy.deepcopy(store.finished) if store.finished is not None else None
            observation["finish_calls"] = [
                {"run_id": run_id, "status": status, "result": copy.deepcopy(result)}
                for run_id, result, status in store.finish_calls
            ]
            observation["create_calls"] = [
                {"question": question, "kind": kind} for question, kind in store.create_calls
            ]
            observation["memories"] = copy.deepcopy(store.memories)
            observation["snapshots"] = {
                key: copy.deepcopy(store.snapshots[key]) for key in sorted(store.snapshots)
            }
            exports = result.get("memory_exports") if isinstance(result, dict) else None
            if exports:
                exported = {}
                json_path = exports.get("json")
                text_path = exports.get("text")
                if json_path and os.path.isfile(json_path):
                    exported["json"] = json.loads(Path(json_path).read_text(encoding="utf-8"))
                if text_path and os.path.isfile(text_path):
                    exported["text"] = Path(text_path).read_text(encoding="utf-8")
                observation["memory_export_files"] = exported
        observation = normalize(observation, home, str(ROOT))
        # Normalize exported file contents (not already reached by the recursive walk).
        if "memory_export_files" in observation:
            files = observation["memory_export_files"]
            if "json" in files:
                files["json"] = normalize(files["json"], home, str(ROOT))
            if "text" in files:
                files["text"] = normalize_text(files["text"], home, str(ROOT))
        return observation
    finally:
        stack.close()
        for key, value in env_snapshot.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        if home:
            shutil.rmtree(home, ignore_errors=True)


# ---------------------------------------------------------------------------
# Scenarios
# ---------------------------------------------------------------------------

LONG_HISTORY = [
    {"run_id": "old-goal", "question": "早期约束：仅处理用户授权的材料", "answer": "早期结论" + "甲" * 7000},
    {"run_id": "new-turn", "question": "最近一步", "answer": "最近回答" + "乙" * 7000},
]

QUOTES_FIXTURE = {
    "source": "synthetic raw quotes",
    "fetched_at": "2026-09-21T09:59:30+08:00",
    "data": [{"symbol": "513100", "name": "纳指ETF", "latest_price": 1.234, "change_pct": 0.5,
              "quote_time": "2026-09-21T09:59:00+08:00", "extra": "drop"},
             {"symbol": "518880", "name": "黄金ETF", "latest_price": 2.5,
              "quote_time": "2026-09-21T09:59:00+08:00", "extra": "drop"}],
    "items": [{"symbol": "513100", "name": "纳指ETF", "latest_price": 1.234, "change_pct": 0.5,
               "quote_time": "2026-09-21T09:59:00+08:00", "extra": "drop"},
              {"symbol": "518880", "name": "黄金ETF", "latest_price": 2.5,
               "quote_time": "2026-09-21T09:59:00+08:00", "extra": "drop"}],
    "status": "success",
    "warnings": [],
}

NEWS_FIXTURE = {
    "items": [{"title": "公告", "content_status": "directory", "page": 2,
               "url": "https://example.test/a", "published_at": "2026-09-20T08:00:00+08:00"}],
    "source": "test",
    "fetched_at": "now",
    "warnings": [],
}

SCREEN_FIXTURE = {
    "status": "success",
    "strategy_id": "etf_momentum_60_2_weekly", "strategy_version": 1, "universe_version": 1,
    "price_basis": "hfq", "signal_date": "2026-09-18", "execution_date": "2026-09-21",
    "next_execution_date": "2026-09-28", "action": "rebalance", "snapshot_id": "fixture",
    "target_weights": {"510300": 0.495, "510500": 0.495}, "cash_weight": 0.01,
    "source": "synthetic",
    "data": [{"symbol": "510300", "rank": 1, "score": 0.12},
             {"symbol": "510500", "rank": 2, "score": 0.1}],
    "warnings": [],
    "_snapshot": {"dates": ["2026-09-17", "2026-09-18"], "prices": {"510300": [9.9, 10.0]}},
}


def scenarios():
    cases = []

    def add(name, question, responses, **extra):
        case = {"name": name, "question": question, "responses": responses}
        case.update(extra)
        cases.append(case)

    # 1. plain reply, reasoning, previous context
    add("plain_reply", "你可以做什么",
        [resp_reply("你好！我能查询资料和运行固定 ETF 轮动回测。", reasoning="reasoning roundtrip")],
        options={"previous": {"answer": "旧回答"}})

    # 2. plain reply cannot bypass citation/URL validation
    add("plain_reply_forged_citation", "研究", [resp_reply("伪造 [S9]")])
    add("plain_reply_url", "研究", [resp_reply("https://fake.test")])

    # 3. five-section report with a fetched source and an invalid citation
    add("research_sources_and_rejected_fabrication", "测试",
        [resp_tool("call-0", "get_news", {}),
         resp_sections("目录 [S1]，不存在的 [S9]")],
        dispatcher={"data": {"results": {"get_news": NEWS_FIXTURE}}})

    # 4. heading drift: decorated heading, all sections present
    add("research_heading_drift", "研究",
        [resp_text("# 研究问题\n\n## 证据\n\n甲\n\n## 影响推理\n\n乙\n\n## 反证\n\n丙\n\n"
                   "## 未知项（暂缺）\n\n丁\n\n## 下一步验证\n\n戊\n")])

    # 5. missing sections and unrecognised heading kept
    add("research_missing_sections_extra_kept", "研究",
        [resp_tool("call-0", "get_news", {}),
         resp_text("## 证据\n\n甲 [S1]\n\n## 结论\n\n模型多写的一节\n")],
        dispatcher={"data": {"results": {"get_news": NEWS_FIXTURE}}})

    # 6. schema rejects bool as integer / unknown properties in whitelisted tools
    add("schema_rejects_bool_and_unknown_props", "测试",
        [resp_tools([("call-0", "get_news", {"limit": True}),
                     ("call-1", "plan_rebalance", {"cash": 999999})]),
         resp_sections()])

    # 7. no approval tool; propose_memory pending schema rejected; usage counts both
    add("no_approval_tool_and_schema", "测试",
        [resp_tools([("call-0", "memory_approve", {"id": "1"}),
                     ("call-1", "propose_memory", {"text": "x", "pending": False})]),
         resp_sections()])

    # 8. identical failed tool call is not retried (failure cache)
    add("failed_tool_cache", "测试",
        [resp_tool("call-0", "get_quotes", {"symbols": ["510300", "510500"]}),
         resp_tool("call-1", "get_quotes", {"symbols": ["510300", "510500"]}),
         resp_sections()],
        dispatcher={"overrides": {"get_quotes": {"error": {"class": "ValueError", "message": "provider timeout"}}}})

    # 9. identical successful tool call is served from cache (raw payload re-cited)
    add("success_tool_cache", "测试",
        [resp_tool("call-0", "get_news", {}),
         resp_tool("call-1", "get_news", {}),
         resp_sections("目录 [S1][S2][S3][S4]")],
        dispatcher={"data": {"results": {"get_news": NEWS_FIXTURE}}})

    # 10. tool budget includes invalid calls; a 25th call gets the exhausted payload
    calls = [(f"call-{i}", "missing", {}) for i in range(25)]
    add("tool_budget_includes_invalid_calls", "测试", [resp_tools(calls)])

    # 11. model budget: 12 rounds of propose_memory, no final answer
    add("model_budget", "测试",
        [resp_tool(f"call-{i}", "propose_memory", {"text": f"x{i}"}) for i in range(12)])

    # 12. experiment details saved but not sent to the model; report keeps summary
    run_backtest_payload = {"summary": {"return": 0.1}, "details": {"orders": "FULL_DETAIL"},
                            "limitations": ["研究模拟"]}
    add("experiment_details_not_sent_to_model", "测试",
        [resp_tool("call-0", "run_backtest", {}), resp_sections()],
        dispatcher={"default": {"result": run_backtest_payload}})

    # 13. experiment budget: the 12th experiment triggers the budget failure and break
    add("experiment_budget", "研究",
        [resp_tool(f"call-{i}", "run_backtest", {}) for i in range(12)],
        dispatcher={"default": {"result": run_backtest_payload}})

    # 14. action mode: program plan kept, fabricated prose dropped
    plan_fixture = planning.build_plan(allocation(), portfolio(), quotes(NOW), NOW)
    add("action_table_survives_fabricated_prose", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("推荐依据 [S999]")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": plan_fixture}})

    # 15. action mode: prose with extra quantity instructions removed
    add("action_model_cannot_replace_quantity_table", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("建议买入510300共999999份")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": plan_fixture}})

    # 16. real plan_rebalance through planning + data fixtures + snapshot persistence
    add("plan_rebalance_real_with_snapshot", "我的持仓怎么调仓",
        [resp_tool("call-0", "plan_rebalance", {}),
         resp_text("依据固定策略形成目标组合 [S1]。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"data": {"results": {
            "get_etf_allocation": allocation_with_snapshot(),
            "get_quotes": quotes(NOW, **{"510300": 10, "510500": 10, "518880": 10}),
        }}})

    # 17. real plan_rebalance on a wait day: quotes provider is never called
    wait_allocation = allocation(action="wait", execution_date="2026-09-22")
    add("plan_rebalance_wait_day_no_quotes", "我的持仓怎么调仓",
        [resp_tool("call-0", "plan_rebalance", {}),
         resp_text("等待下次调仓。")],
        options={"planning_now": (NOW + timedelta(days=1)).isoformat(), "portfolio": portfolio()},
        dispatcher={"data": {"results": {"get_etf_allocation": wait_allocation},
                             "errors": {"get_quotes": {"class": "ValueError", "message": "no network"}}}})

    # 18. real plan_rebalance data_blocked appends the program reason to failures
    blocked_allocation = allocation(status="data_blocked", target_weights={}, cash_weight=None)
    add("plan_rebalance_data_blocked", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_sections()],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"data": {"results": {"get_etf_allocation": blocked_allocation}}})

    # 19. real review_plan over an archived plan and a later quote batch
    old_plan = planning.build_plan(allocation(), portfolio(), quotes(NOW), NOW)
    add("review_plan_real", "上次方案怎么样了",
        [resp_tool("call-0", "review_plan", {"run_id": "old-run"}),
         resp_text("原方案价格核对。")],
        runs=[{"id": "old-run", "question": "旧问题", "status": "completed",
               "result": {"action_plans": [old_plan]}}],
        options={"planning_now": WEEKEND.isoformat()},
        dispatcher={"data": {"results": {
            "get_quotes": quotes(LAST_CLOSE, **{"510300": 11, "510500": 4}),
        }}})

    # 20. working-state updates + propose_memory pending + redaction of state limits
    add("state_updates_and_pending_memory", "继续这个任务",
        [resp_tools([("call-0", "update_working_state", {"goal": "核对授权材料", "constraints": ["仅授权材料"]}),
                     ("call-1", "propose_memory", {"text": "关注回撤", "category": "preference"})]),
         resp_reply("已更新任务笔记。")])

    add("state_limits_and_redaction", "测试",
        [resp_tools([("call-0", "update_working_state",
                      {"constraints": ["memory-test-key", "channel-test-secret"]}),
                     ("call-1", "update_working_state", {"approved": "true"}),
                     ("call-2", "update_working_state", {"decisions": ["x"] * 9})]),
         resp_reply("已保存。")],
        env={"LLM_API_KEY": "memory-test-key", "FEISHU_APP_SECRET": "channel-test-secret"})

    # 21. memory truncation + reasoning redaction + model summary
    long_memory = "m" * 9000
    add("context_truncation_and_reasoning_redaction", "继续",
        [resp_text(json.dumps({"summary": "此前长回答的摘要"}, ensure_ascii=False)),
         resp_reply("收到")],
        options={"previous": {"answer": "p" * 13000}},
        memories=[{"id": "m1", "text": long_memory, "category": "general", "status": "approved"}],
        env={"LLM_API_KEY": "reasoning roundtrip"})

    # 22. invalid compression output falls back to extractive summary (completed)
    add("compression_invalid_fallback", "继续这个任务",
        [resp_text("非JSON"), resp_reply("可以继续。")],
        options={"previous": copy.deepcopy(LONG_HISTORY)})

    # 23. valid model compression then state update and plain reply
    add("compression_model_ok", "这是本轮原样问题：如何继续？",
        [resp_text(json.dumps({"summary": "old-goal：用户限定仅处理授权材料，早期结论待验证"},
                              ensure_ascii=False)),
         resp_tool("call-0", "update_working_state",
                   {"goal": "核对授权材料", "constraints": ["仅授权材料"],
                    "open_questions": ["来源是否完整"], "next_steps": ["补齐来源"]}),
         resp_text("先补齐材料的来源。")],
        options={"previous": copy.deepcopy(LONG_HISTORY)})

    # 24. cancellation after the summary response: model summary never used
    add("compression_cancel_after_summary", "当前问题",
        [resp_text(json.dumps({"summary": "收到后取消，不能使用此摘要"}, ensure_ascii=False))],
        options={"previous": copy.deepcopy(LONG_HISTORY), "cancel": "after_first_response"})

    # 25. cancellation before the run with overflow: extractive fallback, no requests
    add("cancel_before_with_overflow", "继续这个任务", [],
        options={"previous": copy.deepcopy(LONG_HISTORY), "cancel": "before"})

    # 26. client_from_env failure inside the try: extractive fallback, partial result
    add("client_from_env_failure", "继续任务",
        [],
        options={"previous": copy.deepcopy(LONG_HISTORY), "client": "env",
                 "client_failure": {"class": "ValueError", "message": "缺少配置"}})

    # 27. remote scope: no local memory/files/history; lineage boundary and recall filter
    remote_first = {"local_context": False, "parent_run_id": None, "report": "远程第一轮。"}
    add("remote_scope_isolation", "远程任务。",
        [resp_tools([("call-0", "get_run", {"id": "test-run"}),
                     ("call-1", "list_runs", {}),
                     ("call-2", "propose_memory", {"text": "不应创建"})]),
         resp_reply("继续远程任务。")],
        options={"local_context": False, "parent_run_id": "first-run",
                 "allowed_files": ["LOCAL_PATH_SECRET"],
                 "previous": {"answer": "LOCAL_HISTORY_SECRET"}},
        memories=[{"id": "m1", "text": "LOCAL_MEMORY_SECRET", "category": "general",
                   "status": "approved"}],
        runs=[{"id": "first-run", "question": "远程第一轮？", "status": "completed",
               "result": remote_first}])

    # 28. memory export success through a home-backed store
    add("memory_export_success", "继续任务", [resp_reply("已保留记录。")],
        options={"home": True})

    # 29. memory export failure is a warning; canonical state still persisted twice
    add("memory_export_failure", "继续任务", [resp_reply("已保留记录。")],
        options={"home": True,
                 "export_failure": {"class": "OSError", "message": "private detail"}})

    # 30. read_material authorized local file + citation + full/compact payloads
    evidence_path = "rust/qagent-agent/tests/fixtures/evidence.md"
    add("read_material_local", "分析授权材料",
        [resp_tool("call-0", "read_material", {"location": evidence_path}),
         resp_sections("现金流改善 [S1]。")],
        options={"allowed_files": [evidence_path]})

    # 31. read_material without authorization fails as ValueError
    add("read_material_unauthorized", "分析材料",
        [resp_tool("call-0", "read_material", {"location": evidence_path}),
         resp_sections()],
        options={"allowed_files": []})

    # 32. expert study tools (trading framework + historical cases)
    add("expert_study_tools", "研究案例",
        [resp_tool("call-0", "get_trading_framework", {}),
         resp_tool("call-1", "get_historical_cases",
                   {"query": "现金流", "as_of": "2026-10-01T00:00:00+00:00", "limit": 2}),
         resp_sections("方法 [S1]，案例 [S2]。")])

    # 33. opportunity framework section (no items -> no citation)
    add("opportunity_framework_section", "我想做个副业",
        [resp_tool("call-0", "get_opportunity_framework", {"section": "需求"}),
         resp_sections()])

    # 34. quotes payload compaction + per-item citations naming the producing tool
    add("quotes_compaction_and_citations", "测试",
        [resp_tool("call-0", "get_quotes", {"symbols": ["513100", "518880"]}),
         resp_sections("报价 [S1][S2]。")],
        dispatcher={"data": {"results": {"get_quotes": QUOTES_FIXTURE}}})

    # 35. screen_etfs with a snapshot: snapshot_id replaced by store hash, rows cited
    add("screen_etfs_snapshot", "测试",
        [resp_tool("call-0", "screen_etfs", {"limit": 2}),
         resp_sections("观察 [S1][S2]。")],
        dispatcher={"data": {"results": {"screen_etfs": SCREEN_FIXTURE}}})

    # 36. get_quotes and screen_etfs both back the same provider: tool names recorded
    add("citations_name_the_producing_tool", "测试",
        [resp_tool("call-0", "get_quotes", {"symbols": ["513100", "518880"]}),
         resp_tool("call-1", "screen_etfs", {"limit": 3}),
         resp_sections("报价 [S1][S2]，观察 [S3][S4]。")],
        dispatcher={"data": {"results": {
            "get_quotes": QUOTES_FIXTURE, "screen_etfs": SCREEN_FIXTURE,
        }}})

    # 37. local list_runs / get_run see the run being created and earlier runs
    add("list_runs_and_get_run_local", "测试",
        [resp_tools([("call-0", "list_runs", {}),
                     ("call-1", "get_run", {"id": "old-run"})]),
         resp_reply("好的。")],
        runs=[{"id": "old-run", "question": "旧问题", "status": "completed",
               "result": {"report": "旧报告"}}])

    # 38. get_run on a missing id reports the store ValueError
    add("get_run_missing", "测试",
        [resp_tool("call-0", "get_run", {"id": "nope"}), resp_reply("好的。")])

    # 39. question validation (pre-try errors)
    add("question_empty", "   ", [])
    add("question_too_long", "q" * 12001, [])
    add("both_simulation_accounts", "测试", [],
        options={"paper_session_id": "s1", "episode_session_id": "e1"})

    # 40. timeout and cancellation persist
    add("timeout_persists", "测试", [resp_error("TimeoutError", "secret")])
    add("cancel_persists", "测试", [resp_cancelled()])

    # ---- F1/F2/F4/F6/F7/F8/F9/F10 review regressions -------------------------

    # F1: Unicode digits in a date must be a tool ValueError, never a panic.
    for label, start in [
        ("date_unicode_month", "2024-٠١-01"),
        ("date_unicode_day", "2024-01-0١"),
        ("date_unicode_year", "٢٠٢٤-01-01"),
    ]:
        add(label, "测试",
            [resp_tool("call-0", "get_disclosures", {"symbol": "510300", "start": start}),
             resp_sections()])

    # F2: Python datetime.fromisoformat forms for `as_of`.
    add("ge_asof_comma_frac", "研究案例",
        [resp_tool("call-0", "get_historical_cases",
                   {"as_of": "2026-10-01T00:00:00,5Z", "limit": 1}), resp_sections("案例 [S1]。")])
    add("ge_asof_offset_secs", "研究案例",
        [resp_tool("call-0", "get_historical_cases",
                   {"as_of": "2026-10-01T00:00:00+00:00:00", "limit": 1}), resp_sections("案例 [S1]。")])
    add("ge_asof_basic_date", "研究案例",
        [resp_tool("call-0", "get_historical_cases", {"as_of": "20261001", "limit": 1}),
         resp_sections()])
    add("ge_asof_week_date", "研究案例",
        [resp_tool("call-0", "get_historical_cases", {"as_of": "2026-W40-4", "limit": 1}),
         resp_sections()])

    # F4: malformed tool-call names keep the original control flow (AttributeError abort).
    add("tool_missing_name", "测试",
        [resp_raw_call({"id": "call-0", "type": "function", "function": {"arguments": "{}"}}),
         resp_sections()])
    add("tool_name_int", "测试",
        [resp_raw_call({"id": "call-0", "type": "function",
                        "function": {"name": 123, "arguments": "{}"}}),
         resp_sections()])
    add("tool_name_null", "测试",
        [resp_raw_call({"id": "call-0", "type": "function",
                        "function": {"name": None, "arguments": "{}"}}),
         resp_sections()])
    add("tool_missing_id", "测试",
        [resp_raw_call({"type": "function", "function": {"name": "get_news", "arguments": "{}"}}),
         resp_sections()],
        dispatcher={"data": {"results": {"get_news": NEWS_FIXTURE}}})

    # F6: NaN/Infinity literals and malformed JSON argument text.
    add("args_nan", "测试",
        [resp_raw_arguments("call-0", "get_quotes", '{"symbols": [NaN, "510500"]}'),
         resp_sections()])
    add("args_infinity", "测试",
        [resp_raw_arguments("call-0", "get_news", '{"days": Infinity}'),
         resp_sections()])
    add("args_bad_json", "测试",
        [resp_raw_arguments("call-0", "get_news", '{"days": 1,'),
         resp_sections()])

    # F7: Python strip() whitespace (C0 separators) on question / answer.
    add("question_ctrl_1c", "\u001c", [])
    add("question_ctrl_1f", "\u001f", [])
    add("reply_ctrl_1c", "测试", [resp_text("\u001c")])
    add("reply_ws_then_ctrl", "测试", [resp_text("  \u001c  ")])

    # F8: payload shapes for add_sources / _snapshot / non-dict data payloads.
    add("news_items_dict", "测试",
        [resp_tool("call-0", "get_news", {}), resp_sections()],
        dispatcher={"data": {"results": {"get_news": {
            "items": {"a": {"title": "x", "url": "https://example.test/a"}},
            "source": "test", "fetched_at": "now", "warnings": []}}}})
    add("news_items_string", "测试",
        [resp_tool("call-0", "get_news", {}), resp_sections()],
        dispatcher={"data": {"results": {"get_news": {
            "items": "abc", "source": "test", "fetched_at": "now", "warnings": []}}}})
    quotes_snapshot_fixture = copy.deepcopy(QUOTES_FIXTURE)
    quotes_snapshot_fixture["_snapshot"] = {"dates": ["2026-09-18"], "prices": {"513100": [1.0]}}
    add("quotes_snapshot", "测试",
        [resp_tool("call-0", "get_quotes", {"symbols": ["513100", "518880"]}),
         resp_sections("报价 [S1][S2]。")],
        dispatcher={"data": {"results": {"get_quotes": quotes_snapshot_fixture}}})
    add("news_payload_list", "测试",
        [resp_tool("call-0", "get_news", {}), resp_sections()],
        dispatcher={"data": {"results": {"get_news": [{"title": "x"}]}}})

    # F9: finish_reason absent vs explicit null/length/tool_calls in compression.
    add("compress_finish_absent", "继续这个任务",
        [resp_text_finish(json.dumps({"summary": "模型摘要：继续任务"}, ensure_ascii=False)),
         resp_reply("继续。")],
        options={"previous": copy.deepcopy(LONG_HISTORY)})
    for label, finish in [("compress_finish_null", None), ("compress_finish_length", "length")]:
        add(label, "继续这个任务",
            [resp_text_finish(json.dumps({"summary": "不能使用的摘要"}, ensure_ascii=False),
                              finish_reason=finish, present=True),
             resp_reply("可以继续。")],
            options={"previous": copy.deepcopy(LONG_HISTORY)})
    add("compress_finish_tool_calls", "继续这个任务",
        [resp_text_finish(json.dumps({"summary": "不能使用的摘要"}, ensure_ascii=False),
                          finish_reason="stop", present=True,
                          tool_calls=[{"id": "call-0", "type": "function",
                                       "function": {"name": "get_news", "arguments": "{}"}}]),
         resp_reply("可以继续。")],
        options={"previous": copy.deepcopy(LONG_HISTORY)})

    # F10: malformed plan/review/answer field types (typed boundaries).
    float_plan = copy.deepcopy(plan_fixture)
    float_plan["status"] = "plan_ready"
    float_plan["action"] = "rebalance"
    float_plan["rows"] = [{"symbol": "510300", "current_quantity": 100, "target_quantity": 500,
                           "planned_quantity": 500, "difference": 1000.0,
                           "reference_price": 10.0}]
    add("action_plan_float_difference", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": float_plan}})
    warnings_plan = copy.deepcopy(plan_fixture)
    warnings_plan["warnings"] = "abc"
    add("action_plan_warnings_string", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": warnings_plan}})
    for label, plans_value in [("review_plan_plans_string", "abc"),
                               ("review_plan_plans_int", 123)]:
        add(label, "上次方案怎么样了",
            [resp_tool("call-0", "review_plan", {"run_id": "old-run"}), resp_reply("好的。")],
            runs=[{"id": "old-run", "question": "旧问题", "status": "completed",
                   "result": {"action_plans": plans_value}}],
            options={"planning_now": WEEKEND.isoformat()})
    add("answer_content_int", "测试",
        [{"message": {"choices": [{"message": {"content": 123}}]}}])

    # ---- REVIEW-2 regressions: G2/G3/G4/G5 ------------------------------------

    # G2: remaining `datetime.fromisoformat` forms, offsets and UTC overflow.
    for label, as_of in [
        ("ge_asof_date_z", "2026-10-01Z"),
        ("ge_asof_date_offset", "2026-10-01+08:00"),
        ("ge_asof_short_hour", "2026-10-01T00:00:00+8:00"),
        ("ge_asof_short_minute", "2026-10-01T00:00:00+08:0"),
        ("ge_asof_offset_frac_s", "2026-10-01T00:00:00+08:00:00.5"),
        ("ge_asof_offset_frac_ms", "2026-10-01T00:00:00+08:00:00.123"),
        ("ge_asof_offset_60s", "2026-10-01T00:00:00+08:00:60"),
        ("ge_asof_offset_60m", "2026-10-01T00:00:00+08:60"),
        ("ge_asof_offset_0860", "2026-10-01T00:00:00+0860"),
        ("ge_asof_space_before_offset", "2026-10-01T00:00:00 +08:00"),
        ("ge_asof_week_space_offset", "2026-W40-4T00:00:00 +08:00"),
        ("ge_asof_utc_overflow_upper", "9999-12-31T23:59:59-01:00"),
        ("ge_asof_utc_overflow_lower", "0001-01-01T00:00:00+01:00"),
    ]:
        add(label, "研究案例",
            [resp_tool("call-0", "get_historical_cases", {"as_of": as_of, "limit": 1}),
             resp_sections("案例 [S1]。")])

    # G3: malformed plan / review / override fields and numeric types.
    def plan_variant(base=None, **changes):
        value = copy.deepcopy(plan_fixture if base is None else base)
        value.update(changes)
        return value

    ready_plan = planning.build_plan(allocation(), portfolio(), quotes(NOW), NOW)

    def row_plan(difference=1000, reference_price=10.0, **extra):
        value = plan_variant(status="plan_ready", action="rebalance")
        row = {"symbol": "510300", "current_quantity": 100, "target_quantity": 500,
               "planned_quantity": 500, "difference": difference, "reference_price": reference_price}
        row.update(extra)
        value["rows"] = [row]
        return value

    for label, diff in [("plan_diff_bool_true", True), ("plan_diff_bool_false", False)]:
        add(label, "今天买什么",
            [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
            options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
            dispatcher={"default": {"result": row_plan(difference=diff)}})
    for label, warnings_value in [("plan_warn_list_int", [1]), ("plan_warn_list_list", [[1]]),
                                  ("plan_warn_list_bool", [True])]:
        add(label, "今天买什么",
            [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
            options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
            dispatcher={"default": {"result": plan_variant(warnings=warnings_value)}})
    add("plan_rows_dict", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": plan_variant(status="plan_ready", rows={"a": 1})}})
    for label, orders_value in [("plan_orders_null", None), ("plan_orders_string", "ab")]:
        add(label, "今天买什么",
            [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
            options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
            dispatcher={"default": {"result": plan_variant(status="plan_ready", orders=orders_value)}})
    add("plan_weights_list", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": plan_variant(target_weights=[1])}})
    add("plan_action_list", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": plan_variant(action=[1])}})
    add("plan_refprice_str", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": row_plan(reference_price="10.5")}})
    add("plan_refprice_bool", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": row_plan(reference_price=True)}})
    add("plan_quote_source_int", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": plan_variant(base=ready_plan, quote_source=5)}})
    add("plan_est_cash_string", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": plan_variant(base=ready_plan, estimated_cash_after="100")}})
    add("plan_fee_bps_string", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": plan_variant(
            base=ready_plan,
            fee_assumptions={"fee_bps": "5", "min_fee": 5, "label": "估算参数，需按券商实际费用核对"})}})
    review_fixture = {"status": "success", "run_id": "old-run",
                      "note": "原方案价格核对（程序计算）。", "data": [
                          {"symbol": "510300", "reference_price": 10, "latest_price": 11,
                           "price_change": 0.1, "quote_time": "2026-09-25T15:00:00+08:00"}],
                      "warnings": [], "source": "synthetic raw quotes", "fetched_at": "now"}
    add("review_note_int", "上次方案怎么样了",
        [resp_tool("call-0", "review_plan", {"run_id": "old-run"}), resp_text("好的。")],
        dispatcher={"overrides": {"review_plan": {"result": dict(review_fixture, note=123)}}})
    add("review_data_price_str", "上次方案怎么样了",
        [resp_tool("call-0", "review_plan", {"run_id": "old-run"}), resp_text("好的。")],
        dispatcher={"overrides": {"review_plan": {"result": dict(
            review_fixture,
            data=[{"symbol": "510300", "reference_price": "10", "latest_price": 11,
                   "price_change": 0.1, "quote_time": "2026-09-25T15:00:00+08:00"}])}}})
    add("review_warn_list_int", "上次方案怎么样了",
        [resp_tool("call-0", "review_plan", {"run_id": "old-run"}), resp_text("好的。")],
        dispatcher={"overrides": {"review_plan": {"result": dict(review_fixture, warnings=[1])}}})
    add("review_payload_list", "上次方案怎么样了",
        [resp_tool("call-0", "review_plan", {"run_id": "old-run"}), resp_text("好的。")],
        dispatcher={"overrides": {"review_plan": {"result": [1]}}})
    add("propose_override_str", "测试",
        [resp_tool("call-0", "propose_memory", {"text": "x"}), resp_text("收到。")],
        dispatcher={"overrides": {"propose_memory": {"result": "abc"}}})
    add("plan_override_list", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": [1]}})

    # G4: optional list keys / missing source_records in the study library.
    add("ge_missing_optional_lists", "研究案例",
        [resp_tool("call-0", "get_historical_cases",
                   {"as_of": "2026-10-01T00:00:00+00:00", "limit": 1}),
         resp_sections("案例 [S1]。")],
        options={"expert_paths": {"framework": "docs/OPPORTUNITY_FRAMEWORK.md",
                                  "knowledge": "rust/qagent-agent/tests/fixtures/knowledge-missing-keys"}})
    add("cases_missing_source_records", "研究案例",
        [resp_tool("call-0", "get_historical_cases",
                   {"as_of": "2026-10-01T00:00:00+00:00", "limit": 1}),
         resp_sections()],
        options={"expert_paths": {"framework": "docs/OPPORTUNITY_FRAMEWORK.md",
                                  "knowledge": "rust/qagent-agent/tests/fixtures/knowledge-no-sources"}})

    # G5: runtime asset paths, framework/protocol edge errors, redaction, progress.
    add("protocol_missing_title", "研究流程",
        [resp_tool("call-0", "get_trading_framework", {}), resp_sections()],
        options={"expert_paths": {"framework": "docs/OPPORTUNITY_FRAMEWORK.md",
                                  "knowledge": "rust/qagent-agent/tests/fixtures/knowledge-missing-title"}})
    add("framework_missing", "我想做个副业",
        [resp_tool("call-0", "get_opportunity_framework", {"section": "需求"}),
         resp_sections()],
        options={"expert_paths": {"framework": "rust/qagent-agent/tests/fixtures/missing-framework.md",
                                  "knowledge": "src/qagent/knowledge"}})
    add("framework_core_ctrl_trim", "我想做个副业",
        [resp_tool("call-0", "get_opportunity_framework", {"section": "索引"}),
         resp_sections()],
        options={"expert_paths": {"framework": "rust/qagent-agent/tests/fixtures/framework-edge.md",
                                  "knowledge": "src/qagent/knowledge"}})
    add("framework_heading_no_space", "我想做个副业",
        [resp_tool("call-0", "get_opportunity_framework", {"section": "需求"}),
         resp_sections()],
        options={"expert_paths": {"framework": "rust/qagent-agent/tests/fixtures/framework-edge.md",
                                  "knowledge": "src/qagent/knowledge"}})
    add("framework_heading_unicode", "我想做个副业",
        [resp_tool("call-0", "get_opportunity_framework", {"section": "需求"}),
         resp_sections()],
        options={"expert_paths": {"framework": "rust/qagent-agent/tests/fixtures/framework-unicode.md",
                                  "knowledge": "src/qagent/knowledge"}})
    redaction_responses = [
        resp_tools([("call-0", "update_working_state",
                      {"goal": "cfg-secret-key-123456", "constraints": ["cfg-secret-key-123456"]}),
                     ("call-1", "propose_memory", {"text": "cfg-secret-key-123456"})]),
        resp_reply("已保存 cfg-secret-key-123456。"),
    ]
    add("redaction_empty_env_config_key", "测试", copy.deepcopy(redaction_responses),
        options={"model": None},
        env={"LLM_API_KEY": "", "QAGENT_CONFIG": "rust/qagent-agent/tests/fixtures/reasonix-config.json"})
    add("redaction_unset_env_config_key", "测试", copy.deepcopy(redaction_responses),
        options={"model": None},
        env={"QAGENT_CONFIG": "rust/qagent-agent/tests/fixtures/reasonix-config.json"})
    add("progress_raise", "测试", [resp_reply("你好。")],
        options={"progress_raise": "progress boom"})

    # ---- G1/G6: malformed model responses and JSON argument text --------------

    def raw_message(message, **extra):
        body = {"choices": [{"message": message}]}
        body.update(extra)
        return {"message": body}

    for label, bad_calls in [("tc_obj", {"a": 1}), ("tc_string", "abc"),
                             ("tc_int", 5), ("tc_true", True)]:
        add(label, "测试", [raw_message({"content": "回答：你好", "reasoning_content": "r",
                                         "tool_calls": bad_calls})])
    add("tc_item_int", "测试",
        [raw_message({"content": None, "reasoning_content": "r", "tool_calls": [1]})])
    add("tc_item_str", "测试",
        [raw_message({"content": None, "reasoning_content": "r", "tool_calls": ["x"]})])
    add("tc_function_missing", "测试",
        [raw_message({"content": None, "reasoning_content": "r",
                      "tool_calls": [{"id": "call-0"}]})])
    add("tc_id_int", "测试",
        [raw_message({"content": None, "reasoning_content": "r",
                      "tool_calls": [{"id": 5, "type": "function",
                                      "function": {"name": "get_news", "arguments": "{}"}}]}),
         resp_sections()],
        dispatcher={"data": {"results": {"get_news": NEWS_FIXTURE}}})
    add("tc_args_list", "测试",
        [raw_message({"content": None, "reasoning_content": "r",
                      "tool_calls": [{"id": "call-0", "type": "function",
                                      "function": {"name": "get_news",
                                                   "arguments": [{"days": 1}]}}]}),
         resp_sections()],
        dispatcher={"data": {"results": {"get_news": NEWS_FIXTURE}}})
    add("tc_name_list", "测试",
        [raw_message({"content": None, "reasoning_content": "r",
                      "tool_calls": [{"id": "call-0", "type": "function",
                                      "function": {"name": ["get_news"], "arguments": "{}"}}]}),
         resp_sections()],
        dispatcher={"data": {"results": {"get_news": NEWS_FIXTURE}}})
    add("tc_name_dict", "测试",
        [raw_message({"content": None, "reasoning_content": "r",
                      "tool_calls": [{"id": "call-0", "type": "function",
                                      "function": {"name": {"a": 1}, "arguments": "{}"}}]}),
         resp_sections()])
    add("reasoning_int_with_tool", "测试",
        [raw_message({"content": None, "reasoning_content": 5,
                      "tool_calls": [{"id": "call-0", "type": "function",
                                      "function": {"name": "get_news", "arguments": "{}"}}]}),
         resp_sections()],
        dispatcher={"data": {"results": {"get_news": NEWS_FIXTURE}}})
    add("usage_empty_dict", "测试",
        [raw_message({"content": "回答：你好"}, usage={})])
    for label, raw_args in [
        ("args_array_open", "[1"),
        ("args_leading_zero", '{"days":01}'),
        ("args_dot_trailing", '{"days": 1.}'),
        ("args_newline_in_string", '{"keyword": "a\nb"}'),
        ("args_bad_escape", '{"keyword": "\\u12"}'),
        ("args_whitespace", "  "),
    ]:
        add(label, "测试",
            [resp_raw_arguments("call-0", "get_news", raw_args), resp_sections()])

    # ---- paper mode (real qagent-paper + shared state fixture) & G3 residual ---

    PAPER_SID = "00000000000000000000000000000001"
    PAPER_HOME = "rust/qagent-agent/tests/fixtures/paper-home"
    PAPER_DONE = "rust/qagent-agent/tests/fixtures/paper-home-completed"

    def paper_opts(fixture=PAPER_HOME, **extra):
        value = {"home": True, "paper_fixture": fixture, "paper_session_id": PAPER_SID,
                 "model": "fake"}
        value.update(extra)
        return value

    add("paper_hold_success", "请完成一次虚拟盘决策",
        [resp_tool("call-0", "paper_observe", {}),
         resp_tool("call-1", "paper_step", {"action": "hold", "decision_summary": "等待下次信号"}),
         resp_text("等待下次调仓信号，保持观察。")],
        options=paper_opts())
    add("paper_execute_success", "请完成一次虚拟盘决策",
        [resp_tool("call-0", "paper_step",
                   {"action": "execute", "decision_summary": "按固定策略执行"}),
         resp_text("按固定策略执行，关注回撤扩大与失效条件。")],
        options=paper_opts())
    add("paper_numeric_prose_gate", "请完成一次虚拟盘决策",
        [resp_tool("call-0", "paper_step", {"action": "hold", "decision_summary": "等待"}),
         resp_text("已完成 1 步。")],
        options=paper_opts())
    add("paper_citation_gate", "请完成一次虚拟盘决策",
        [resp_tool("call-0", "paper_step", {"action": "hold", "decision_summary": "等待"}),
         resp_text("参考 [S9] 与 https://fake.test")],
        options=paper_opts())
    add("paper_no_step", "请完成一次虚拟盘决策",
        [resp_text("先观察。")],
        options=paper_opts())
    add("paper_repeat_step", "请完成一次虚拟盘决策",
        [resp_tools([("call-0", "paper_step", {"action": "hold", "decision_summary": "等待"}),
                     ("call-1", "paper_step", {"action": "execute", "decision_summary": "再次推进"})]),
         resp_text("已推进一次，保持观察。")],
        options=paper_opts())
    add("paper_step_blank", "请完成一次虚拟盘决策",
        [resp_tool("call-0", "paper_step", {"action": "hold", "decision_summary": "\u001c"}),
         resp_text("等待。")],
        options=paper_opts())
    add("paper_unknown_case_id", "请完成一次虚拟盘决策",
        [resp_tool("call-0", "paper_step",
                   {"action": "execute", "decision_summary": "执行", "case_ids": ["ABC"]}),
         resp_text("按策略观察。")],
        options=paper_opts())
    add("paper_completed_session", "请完成一次虚拟盘决策",
        [resp_text("无需推进。")],
        options=paper_opts(fixture=PAPER_DONE))

    blocked_null = plan_variant(status="data_blocked", action="data_blocked", reason=None)
    add("plan_blocked_reason_null", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("好的。")],
        dispatcher={"default": {"result": blocked_null}})
    blocked_int = plan_variant(status="data_blocked", action="data_blocked", reason=5)
    add("plan_blocked_reason_int", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("好的。")],
        dispatcher={"default": {"result": blocked_int}})
    for label, assumptions_value in [
        ("plan_fee_assumptions_list", [1]),
        ("plan_fee_assumptions_null", None),
        ("plan_fee_assumptions_str", "x"),
        ("plan_fee_assumptions_missing_bps", {"min_fee": 5}),
    ]:
        add(label, "今天买什么",
            [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
            options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
            dispatcher={"default": {"result": plan_variant(base=ready_plan,
                                                             fee_assumptions=assumptions_value)}})
    add("plan_est_cash_bool", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": plan_variant(base=ready_plan,
                                                         estimated_cash_after=True)}})
    add("plan_refprice_null", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        options={"planning_now": NOW.isoformat(), "portfolio": portfolio()},
        dispatcher={"default": {"result": row_plan(reference_price=None)}})
    add("review_data_price_bool", "上次方案怎么样了",
        [resp_tool("call-0", "review_plan", {"run_id": "old-run"}), resp_text("好的。")],
        dispatcher={"overrides": {"review_plan": {"result": dict(
            review_fixture,
            data=[{"symbol": "510300", "reference_price": True, "latest_price": True,
                   "price_change": True, "quote_time": "2026-09-25T15:00:00+08:00"}])}}})
    add("propose_override_none", "测试",
        [resp_tool("call-0", "propose_memory", {"text": "x"}), resp_text("收到。")],
        dispatcher={"overrides": {"propose_memory": {"result": None}}})
    add("plan_override_int", "今天买什么",
        [resp_tool("call-0", "plan_rebalance", {}), resp_text("按程序清单执行。")],
        dispatcher={"default": {"result": 5}})
    # ---- REVIEW-3 P1-3: raw non-string model values in requests / context -----

    for label, model_value in [("model_int", 7), ("model_true", True),
                               ("model_float", 1.5), ("model_list", ["m"]),
                               ("model_dict", {"a": 1})]:
        add(label, "测试", [resp_reply("你好。")], options={"model": model_value})
    add("model_int_compression", "继续任务",
        [resp_text(json.dumps({"summary": "模型 7 的摘要"}, ensure_ascii=False)),
         resp_reply("继续。")],
        options={"model": 7, "previous": copy.deepcopy(LONG_HISTORY)})
    add("model_config_int", "测试", [resp_reply("配置模型 7 的回复。")],
        options={"model": None},
        env={"QAGENT_CONFIG": "rust/qagent-agent/tests/fixtures/reasonix-model-7.json"})
    # ---- REVIEW-3 G8/G9/G10 --------------------------------------------------

    # G8: default client construction failure must still redact the config apiKey
    # (Python's model_config setdefault happens before URL/transport validation).
    for label, config_file, question, extra_env in [
        ("default_bad_url_config_key", "reasonix-bad-url.json",
         "请核对 cfg-secret-key-123456 是否泄露", {}),
        ("default_bad_url_config_key_empty_env", "reasonix-bad-url.json",
         "请核对 cfg-secret-key-123456 是否泄露", {"LLM_API_KEY": ""}),
        ("default_bad_url_short_key", "reasonix-bad-url-k.json",
         "k 是否泄露", {}),
        ("default_missing_ca_config_key", "reasonix-ca-missing.json",
         "请核对 cfg-secret-key-123456 是否泄露",
         {"SSL_CERT_FILE": "rust/qagent-agent/tests/fixtures/missing-ca.pem"}),
    ]:
        env = {"QAGENT_CONFIG": f"rust/qagent-agent/tests/fixtures/{config_file}"}
        env.update(extra_env)
        add(label, question, [], options={"client": "env", "model": None}, env=env)

    # G9: non-string model in paper audit context is rejected before state advance.
    for label, model_value in [("paper_model_int", 7),
                               ("paper_model_list", ["m"]),
                               ("paper_model_true", True)]:
        add(label, "请完成一次虚拟盘决策",
            [resp_tool("call-0", "paper_step", {"action": "hold", "decision_summary": "等待"}),
             resp_text("等待。")],
            options=paper_opts(model=model_value))

    # G10: on_progress exceptions at request emit / compression tokens.
    add("progress_raise_request", "测试", [resp_reply("你好。")],
        options={"progress_raise": {"kind": "request", "message": "progress boom"}})
    summary_with_usage = {"message": {
        "choices": [{"message": {"content": json.dumps({"summary": "摘要"}, ensure_ascii=False)}}],
        "usage": {"prompt_tokens": 1},
    }}
    add("compress_progress_raise_tokens", "继续任务",
        [summary_with_usage, resp_reply("继续。")],
        options={"previous": copy.deepcopy(LONG_HISTORY),
                 "progress_raise": {"kind": "tokens", "message": "progress boom"}})
    # ---- REVIEW-4 H1/H2 -------------------------------------------------------

    for label, dirname, sections_arg in [
        ("ge_url_bad_port_99999", "knowledge-url-99999", ("案例 [S1]。",)),
        ("ge_url_bad_port_abc", "knowledge-url-abc", ("案例 [S1]。",)),
        ("ge_url_space_host", "knowledge-url-space", ("案例 [S1]。",)),
        ("ge_url_unbalanced_ipv6", "knowledge-url-ipv6", ()),
    ]:
        add(label, "研究案例",
            [resp_tool("call-0", "get_historical_cases",
                       {"as_of": "2026-10-01T00:00:00+00:00", "limit": 1}),
             resp_sections(*sections_arg)],
            options={"expert_paths": {
                "framework": "docs/OPPORTUNITY_FRAMEWORK.md",
                "knowledge": f"rust/qagent-agent/tests/fixtures/{dirname}"}})
    for label, fixture in [("framework_heading_superscript", "framework-superscript.md"),
                           ("framework_heading_roman", "framework-roman.md")]:
        add(label, "我想做个副业",
            [resp_tool("call-0", "get_opportunity_framework", {"section": "需求"}),
             resp_sections()],
            options={"expert_paths": {
                "framework": f"rust/qagent-agent/tests/fixtures/{fixture}",
                "knowledge": "src/qagent/knowledge"}})
    # ---- H1 residual (leading C0/space, no-scheme IPv6, bracketed host) --------

    for label, dirname, sections_arg in [
        ("ge_url_leading_space", "knowledge-url-leading-space", ("案例 [S1]。",)),
        ("ge_url_leading_nul", "knowledge-url-leading-nul", ("案例 [S1]。",)),
        ("ge_url_no_scheme_ipv6", "knowledge-url-noscheme-ipv6", ()),
        ("ge_url_bracket_host_invalid", "knowledge-url-bracket-host", ()),
    ]:
        add(label, "研究案例",
            [resp_tool("call-0", "get_historical_cases",
                       {"as_of": "2026-10-01T00:00:00+00:00", "limit": 1}),
             resp_sections(*sections_arg)],
            options={"expert_paths": {
                "framework": "docs/OPPORTUNITY_FRAMEWORK.md",
                "knowledge": f"rust/qagent-agent/tests/fixtures/{dirname}"}})
    return cases

# ---------------------------------------------------------------------------
# Driver / comparison
# ---------------------------------------------------------------------------


def serialize(observation):
    return json.dumps(observation, ensure_ascii=False, separators=(",", ":"), allow_nan=False)


def diff_path(left, right, path="$"):
    if type(left) is not type(right):
        return f"{path}: type {type(left).__name__} != {type(right).__name__} (left={left!r:.120}, right={right!r:.120})"
    if isinstance(left, dict):
        if list(left.keys()) != list(right.keys()):
            return f"{path}: keys {list(left.keys())} != {list(right.keys())}"
        for key in left:
            found = diff_path(left[key], right[key], f"{path}.{key}")
            if found:
                return found
        return None
    if isinstance(left, list):
        if len(left) != len(right):
            return f"{path}: length {len(left)} != {len(right)}"
        for index, (a, b) in enumerate(zip(left, right)):
            found = diff_path(a, b, f"{path}[{index}]")
            if found:
                return found
        return None
    if left != right:
        return f"{path}: {left!r:.200} != {right!r:.200}"
    return None


def first_char_diff(left, right):
    for index, (a, b) in enumerate(zip(left, right)):
        if a != b:
            return index, left[max(0, index - 80):index + 80], right[max(0, index - 80):index + 80]
    if len(left) != len(right):
        return min(len(left), len(right)), left[-160:], right[-160:]
    return None


def main():
    write_golden = "--write-golden" in sys.argv
    only = None
    for arg in sys.argv[1:]:
        if arg.startswith("--only="):
            only = arg.split("=", 1)[1]
    cases = scenarios()
    if only:
        cases = [case for case in cases if only in case["name"]]
    HERE.mkdir(exist_ok=True)
    if not DRIVER.is_file():
        raise SystemExit(f"driver not found: {DRIVER} (run: cargo build --bin agent-driver)")
    SCENARIOS_PATH.write_bytes((json.dumps(cases, ensure_ascii=False, indent=2) + "\n").encode("utf-8"))

    python_observations = []
    for case in cases:
        try:
            observation = run_python(case)
        except Exception as error:  # harness bug: show which case
            raise RuntimeError(f"python harness failed on {case['name']}: {error}") from error
        line = serialize(observation)
        # Round-trip the line exactly like the comparison will.
        python_observations.append(json.loads(line))

    completed = subprocess.run(
        [str(DRIVER), str(SCENARIOS_PATH)],
        cwd=str(ROOT), capture_output=True, text=True, encoding="utf-8",
    )
    if completed.returncode != 0:
        raise SystemExit(f"driver failed ({completed.returncode}): {completed.stderr}")
    if completed.stderr.strip():
        raise SystemExit(
            f"driver wrote stderr for a progress callback panic (G10): {completed.stderr!r}"
        )
    rust_lines = [line for line in completed.stdout.splitlines() if line.strip()]
    if len(rust_lines) != len(python_observations):
        raise SystemExit(f"line count: python {len(python_observations)} != rust {len(rust_lines)}")
    rust_observations = [json.loads(line) for line in rust_lines]

    mismatches = []

    def assert_blackbox(name, observation):
        # Black-box checks that both sides agree on the redaction/G9 semantics (matching
        # Python alone would not catch a shared leak).
        report = observation.get("result", {}).get("report", "")
        # The pre-try `clean(question)` runs before model_config, so the fake store's
        # create_calls question keeps the plaintext key exactly like Python; the G8 contract
        # is about report / finished / working_memory / error text.
        checked = {
            "report": report,
            "finished": serialize(observation.get("finished")),
            "result_wo_create_calls": serialize(
                {k: v for k, v in observation.get("result", {}).items() if k != "create_calls"}
            ),
            "working_memory": serialize(observation.get("result", {}).get("working_memory")),
            "events": serialize(observation.get("events")),
        }
        if name in ("default_bad_url_config_key", "default_missing_ca_config_key"):
            for label, value in checked.items():
                assert "cfg-secret-key-123456" not in value, f"{name}: config key leaked in {label}: {value[:300]}"
            assert "[REDACTED]" in report, f"{name}: missing [REDACTED] in report"
            assert "cfg-secret-key-123456" in serialize(observation.get("create_calls")), (
                f"{name}: Python pre-try clean should not redact create_run question"
            )
        elif name == "default_bad_url_config_key_empty_env":
            # LLM_API_KEY="" wins over the config key (`setdefault`), so no redaction.
            assert "cfg-secret-key-123456" in report, f"{name}: unexpectedly redacted"
        elif name == "default_bad_url_short_key":
            assert "k" not in report and "[REDACTED]" in report, f"{name}: short key not redacted: {report[:200]}"
        elif name.startswith("paper_model_"):
            assert "Invalid trusted paper audit context" in report, f"{name}: {report[:200]}"
            assert observation["result"]["paper_steps"] == [], f"{name}: state advanced"
            assert observation["result"]["status"] == "partial", f"{name}: status"
        elif name == "progress_raise_request":
            # Request-emit callback panic aborts outside the model call: the error text is a
            # failure, no model request is issued, and no panic text reaches the observation.
            assert "progress boom" in report, name
            assert observation["requests"] == [], name
            assert observation["result"]["usage"]["model_calls"] == 1, name
            assert "panicked" not in serialize(observation), name
        elif name == "compress_progress_raise_tokens":
            # Tokens emitted inside compress_memory: the callback failure becomes a warning
            # (class name only) and the extractive summary fallback lets the run complete.
            result = observation["result"]
            working = result["working_memory"]
            summary = working["summary"]
            warnings = working.get("warnings", [])
            assert any("摘要压缩失败（ValueError）" in item for item in warnings), warnings
            assert summary["method"] == "extractive", summary.get("method")
            assert result["status"] == "completed", result["status"]
            assert "progress boom" not in serialize(result), name
            assert "panicked" not in serialize(observation), name

    for case, python_obs, rust_obs, rust_line in zip(cases, python_observations, rust_observations, rust_lines):
        try:
            assert_blackbox(case["name"], python_obs)
            assert_blackbox(case["name"], rust_obs)
        except AssertionError as error:
            raise SystemExit(f"black-box assertion failed: {case.get('name')}: {error}") from error
        python_line = serialize(python_obs)
        if python_line == rust_line:
            continue
        found = diff_path(python_obs, rust_obs) or "byte-only difference (formatting/order?)"
        char_diff = first_char_diff(python_line, rust_line)
        detail = ""
        if char_diff:
            index, left_part, right_part = char_diff
            detail = f"\n    first char diff at {index}:\n      py  : {left_part!r}\n      rust: {right_part!r}"
        mismatches.append((case["name"], found, detail, python_line, rust_line))

    print(f"cases: {len(cases)}  matched: {len(cases) - len(mismatches)}  mismatched: {len(mismatches)}")
    for name, found, detail, _, _ in mismatches:
        print(f"MISMATCH {name}: {found}{detail}")
    if write_golden:
        GOLDEN_DIR.mkdir(exist_ok=True)
        GOLDEN_SCENARIOS.write_bytes((json.dumps(cases, ensure_ascii=False, indent=2) + "\n").encode("utf-8"))
        GOLDEN_EXPECTED.write_bytes("".join(serialize(obs) + "\n" for obs in python_observations).encode("utf-8"))
        print(f"golden written: {len(cases)} cases, {GOLDEN_EXPECTED.stat().st_size} bytes")
    if mismatches:
        # Keep the failing lines for inspection.
        debug_dir = HERE / "golden"
        debug_dir.mkdir(exist_ok=True)
        for name, _, _, python_line, rust_line in mismatches:
            (debug_dir / f"actual-{name}.jsonl").write_text(python_line + "\n", encoding="utf-8")
            (debug_dir / f"rust-{name}.jsonl").write_text(rust_line + "\n", encoding="utf-8")
        raise SystemExit(1)
    return 0


if __name__ == "__main__":
    sys.exit(main())
