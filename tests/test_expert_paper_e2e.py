"""Offline integration coverage: synthetic prices, case data, and model only."""
from contextlib import closing
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace as NS
import unittest
from unittest.mock import patch

import pandas as pd

from qagent import expert, paper
from qagent.agent import run_research
from qagent.paper_runner import run_session
from qagent.store import Store


PRIVATE_REASONING = "PRIVATE_REASONING_MUST_REMAIN_EPHEMERAL"


def response(name=None, arguments=None):
    calls = [] if name is None else [NS(id="call_" + name, type="function",
                                          function=NS(name=name, arguments=json.dumps(arguments or {}, ensure_ascii=False)))]
    message = NS(content="按程序方案执行；反证是行情可能反转，数据不完整时失效。" if name is None else None,
                 tool_calls=calls, reasoning_content=PRIVATE_REASONING)
    return NS(choices=[NS(message=message, finish_reason="stop" if name is None else "tool_calls")], usage=None)


class FixtureClient:
    """A fixed tool sequence, not a language model or real API verification."""
    def __init__(self, repeat_step=False):
        self.chat = NS(completions=NS(create=self.create))
        self.requests = []
        self.repeat_step = repeat_step

    def create(self, **kwargs):
        # This local gateway accepts text content, including empty tool turns.
        if any(not isinstance(message.get("content"), str) for message in kwargs["messages"]):
            raise ValueError("Fixture gateway requires string message content")
        self.requests.append(json.loads(json.dumps(kwargs)))
        tools = [message for message in kwargs["messages"] if message["role"] == "tool"]
        stage = len(tools)
        if stage == 0:
            return response("paper_observe")
        if stage == 1:
            return response("get_trading_framework")
        if stage == 2:
            return response("get_historical_cases", {"query": "", "limit": 1})
        if stage == 3:
            return response("paper_step", {"action": "execute", "decision_summary": "按程序方案；反证是反转，数据缺失则失效。", "case_ids": ["TEST-CASE"]})
        if stage == 4 and self.repeat_step:
            return response("paper_step", {"action": "hold", "decision_summary": "同轮重复不得推进"})
        return response()


class ExpertPaperE2ETests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.home = Path(self.temp.name)
        self.calendar = pd.bdate_range("2023-08-01", "2024-10-01")
        self.histories = {}
        for number, symbol in enumerate(paper.SYMBOLS):
            prices = [10 + i * (.02 if number < 2 else -.005) for i in range(len(self.calendar))]
            frame = pd.DataFrame({"Open": prices, "High": [p + .1 for p in prices], "Low": [p - .1 for p in prices],
                                  "Close": prices, "Volume": 1000.0}, index=self.calendar)
            frame.attrs.update(adjust="hfq", source="synthetic unittest fixture")
            self.histories[symbol] = frame
        self.case_path = self.home / "synthetic_cases.json"
        source = {"id": "TEST-SOURCE", "url": "https://example.invalid/synthetic-case",
                  "published_at": "2023-01-01T00:00:00+00:00", "published_at_precision": "date",
                  "title": "Synthetic fixture", "content_status": "synthetic_fixture"}
        case = {"id": "TEST-CASE", "title": "Synthetic risk study", "decision_at": "2023-01-03T00:00:00+00:00",
                "historical_reconstruction": True, "symbols": [paper.SYMBOLS[0]],
                "evidence": [{"source_id": source["id"], "url": source["url"], "published_at": source["published_at"],
                              "published_at_precision": "date", "summary": "Synthetic known input"}],
                "decision_summary": "检查程序与风险", "counterevidence": ["变化可能反向"],
                "invalidation": ["数据缺失"], "outcome": "FUTURE_OUTCOME_MUST_NOT_BE_VISIBLE"}
        self.case_path.write_text(json.dumps({"schema_version": 1, "source_records": [source], "cases": [case]}), encoding="utf-8")
        self.patcher = patch.object(expert, "CASES_PATH", self.case_path)
        self.patcher.start()
        self.addCleanup(self.patcher.stop)

    def create(self, steps=2):
        days = self.calendar[self.calendar >= "2024-01-08"][:steps]
        return paper.create_session(self.home, days[0].date().isoformat(), days[-1].date().isoformat(),
                                    histories=self.histories, calendar=self.calendar)

    def test_observe_method_case_decide_match_render_restart_and_export(self):
        session = self.create()
        client = FixtureClient(repeat_step=True)
        with closing(Store(self.home)) as store:
            # Any accidental provider access is a failure in this offline test.
            with patch("qagent.data.get_calendar", side_effect=AssertionError("unexpected network path")), \
                    patch("qagent.data.get_history", side_effect=AssertionError("unexpected network path")):
                result = run_research("完成一次虚拟盘决策", store, client, "synthetic-fake", paper_session_id=session["session_id"])
            self.assertEqual(result["status"], "completed")
            self.assertEqual(len(result["paper_steps"]), 1)
            self.assertIn("程序记录的模拟结果", result["report"])
            saved = store.get_run(result["run_id"])
            names = [event["payload"]["name"] for event in saved["events"] if event["kind"] == "tool"]
            self.assertEqual(names[:4], ["paper_observe", "get_trading_framework", "get_historical_cases", "paper_step"])
            self.assertEqual(names.count("paper_step"), 2)
            self.assertEqual(store.memory_list(), [])
            self.assertEqual(store.memory_list("pending"), [])
            self.assertNotIn(PRIVATE_REASONING, json.dumps(saved, ensure_ascii=False))
        after = paper.status_session(self.home, session["session_id"])
        self.assertEqual(after["completed_steps"], 1)
        self.assertEqual(after["last_step"]["execution_date"], "2024-01-08")
        self.assertEqual(after["last_step"]["case_ids"], ["TEST-CASE"])
        self.assertEqual(after["last_step"]["generation"]["run_id"], result["run_id"])
        self.assertEqual(after["last_step"]["generation"]["model"], "synthetic-fake")
        self.assertTrue(after["last_step"]["generation"]["protocol_id"])
        self.assertTrue(after["last_step"]["generation"]["prompt_version"])
        self.assertGreater(len(after["last_step"]["fills"]), 0)
        self.assertGreaterEqual(after["account"]["cash"], 0)
        requests = json.dumps(client.requests, ensure_ascii=False)
        self.assertNotIn("FUTURE_OUTCOME_MUST_NOT_BE_VISIBLE", requests)
        self.assertIn(PRIVATE_REASONING, requests)  # Round-tripped only to this fake provider.
        with closing(Store(self.home)) as reopened:
            self.assertEqual(reopened.get_run(result["run_id"])["result"]["report"], result["report"])
        exported = json.loads((self.home / "memory" / (result["run_id"] + ".json")).read_text(encoding="utf-8"))
        self.assertNotIn(PRIVATE_REASONING, json.dumps(exported))
        trace = paper.get_trajectory(self.home, session["session_id"], limit=20)
        trace_path = self.home / "synthetic_trajectory_export.json"
        trace_path.write_text(json.dumps(trace, ensure_ascii=False), encoding="utf-8")
        self.assertEqual(json.loads(trace_path.read_text(encoding="utf-8")), trace)
        self.assertEqual(len(trace["items"]), 1)

    def test_150_steps_are_offline_synthetic_coverage_and_keep_all_days(self):
        session = self.create(steps=150)
        with closing(Store(self.home)) as store:
            result = run_session(store, session["session_id"], steps=150, client=FixtureClient(), model="synthetic-fake")
            self.assertEqual(result["status"], "completed")
            self.assertEqual(result["generated_steps"], 150)
            self.assertEqual(len(store.list_runs()), 150)
            self.assertEqual(store.memory_list(), [])
        self.assertEqual(result["account"]["completed_steps"], 150)
        self.assertEqual(result["account"]["status"], "completed")
        self.assertEqual(result["account"]["source"], "injected historical fixture")
        trace = paper.get_trajectory(self.home, session["session_id"], limit=2000)
        self.assertEqual(trace["total_attempts"], 150)
        self.assertEqual(len({row["execution_date"] for row in trace["items"]}), 150)
        self.assertTrue(all(row["advanced"] for row in trace["items"]))
        self.assertTrue(all(row["generation"]["model"] == "synthetic-fake" for row in trace["items"]))
        self.assertTrue(all(row["output"]["account"]["cash"] >= 0 for row in trace["items"]))

    def test_online_validator_default_skips_without_reading_credentials(self):
        path = Path(__file__).resolve().parents[1] / "scripts" / "check_expert_paper.py"
        result = subprocess.run([sys.executable, str(path), "--gateway-state", str(self.home / "does-not-exist.json")],
                                capture_output=True, text=True, encoding="utf-8", timeout=10,
                                env={**os.environ, "LLM_API_KEY": ""})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["network_requests"], 0)


if __name__ == "__main__":
    unittest.main()
