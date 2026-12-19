import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from qagent import agent, expert
from test_agent import FakeClient, FakeStore, message
from test_expert import library, study


def paper_state(advanced=False):
    return {"session_id": "a" * 32, "status": "active", "snapshot_id": "synthetic_snapshot",
            "source": "injected synthetic fixture", "training_cutoff": "2020-01-04",
            "observation": {"as_of": "2020-01-06" if advanced else "2020-01-03",
                            "program_target": {"action": "hold"}},
            "account": {"cash": 100000.0, "equity": 100000.0}, "benchmark": {},
            "last_step": {"advanced": True, "action": "hold", "outcome": "held",
                          "execution_date": "2020-01-06", "case_ids": [], "fees": 0.0, "fills": []} if advanced else None}


class ExpertAgentTests(unittest.TestCase):
    def setUp(self):
        self.temp = TemporaryDirectory()
        self.store = FakeStore()
        self.store.home = Path(self.temp.name)
        self.status = patch("qagent.paper.status_session", return_value=paper_state()).start()
        self.step = patch("qagent.paper.step_session", return_value=paper_state(True)).start()
        # FakeStore intentionally has no SQLite API; suppress export only.
        self.export = patch("qagent.agent.export_memory", return_value={}).start()

    def tearDown(self):
        patch.stopall()
        self.temp.cleanup()

    def run_paper(self, responses, **kwargs):
        client = FakeClient(responses)
        result = agent.run_research("请做虚拟盘决策", self.store, client, "fake", paper_session_id="a" * 32, **kwargs)
        return result, client

    def test_only_paper_whitelist_and_no_local_or_previous_context(self):
        self.store.memories = [{"status": "approved", "text": "SECRET_LOCAL_MEMORY"}]
        with patch("qagent.agent.prepare_memory", side_effect=AssertionError("must not load history")):
            result, client = self.run_paper([message(text="等待")], previous=[{"question": "SECRET_HISTORY"}],
                parent_run_id="SECRET_PARENT", allowed_files=["SECRET_FILE"], portfolio={"cash": 99})
        self.assertEqual(set(result["context"]["tools"]), {"get_trading_framework", "get_historical_cases", "paper_observe", "paper_step"})
        self.assertNotIn("SECRET_", json.dumps(client.requests))
        self.assertFalse(result["local_context"])
        self.assertIsNone(result["parent_run_id"])
        self.assertEqual(result["status"], "partial")
        self.assertEqual(result["paper_steps"], [])

    def test_forbidden_calls_never_reach_provider_or_memory(self):
        denied = ["get_news", "get_quotes", "read_material", "get_run", "list_runs", "propose_memory", "plan_rebalance"]
        with patch("qagent.data.get_news", side_effect=AssertionError("no network")):
            result, client = self.run_paper([message([(name, {}) for name in denied]), message(text="等待")])
        self.assertEqual(result["status"], "partial")
        self.assertTrue(all("本轮白名单" in json.loads(item["content"])["error"]
                            for item in client.requests[1]["messages"] if item["role"] == "tool"))
        self.step.assert_not_called()
        self.assertEqual(self.store.memories, [])

    def test_successful_step_advances_at_most_once_with_changed_arguments(self):
        result, client = self.run_paper([
            message([("paper_observe", {}), ("paper_step", {"action": "hold", "decision_summary": "证据不足，等待。"})]),
            message([("paper_step", {"action": "execute", "decision_summary": "改为执行"}), ("paper_observe", {})]),
            message(text="选择等待；反证是动量可能延续，失效条件是可核查证据改变。")])
        self.assertEqual(result["status"], "completed")
        self.assertEqual(len(result["paper_steps"]), 1)
        self.step.assert_called_once()
        observations = [json.loads(row["content"]) for row in client.requests[-1]["messages"]
                        if row["role"] == "tool" and "program_target" in row["content"]
                        and json.loads(row["content"]).get("last_step") is None]
        self.assertEqual(len(observations), 2)
        self.assertTrue(all(row["observation"]["as_of"] == "2020-01-03" for row in observations))
        self.assertIn("100000.0", result["report"])

    def test_step_survives_model_failure_and_forged_numbers(self):
        for last in (TimeoutError("secret"), message(text="已获利999999元")):
            with self.subTest(last=type(last).__name__):
                self.step.reset_mock()
                result, _ = self.run_paper([message([("paper_step", {"action": "hold", "decision_summary": "理由：等待。反证：趋势或延续。失效：目标改变。"})]), last])
                self.step.assert_called_once()
                self.assertEqual(len(result["paper_steps"]), 1)
                self.assertEqual(result["status"], "partial")
                self.assertIn("100000.0", result["report"])
                self.assertNotIn("999999", result["report"])

    def test_case_barrier_cannot_be_overridden_or_reopened_after_step(self):
        path = self.store.home / "cases.json"
        path.write_text(json.dumps(library([study(), study("future_case", "2020-01-05T00:00:00Z")])), encoding="utf-8")
        with patch.object(expert, "CASES_PATH", path):
            result, client = self.run_paper([
                message([("get_historical_cases", {"as_of": "2099-01-01"}),
                         ("get_historical_cases", {})]),
                message([("paper_step", {"action": "hold", "decision_summary": "等待，反证和失效条件待核。", "case_ids": ["future_case"]})]),
                message([("paper_step", {"action": "hold", "decision_summary": "等待，反证和失效条件待核。", "case_ids": ["case_old"]})]),
                message([("get_historical_cases", {"as_of": "2020-01-06"})]),
                message(text="等待。")])
        self.step.assert_called_once()
        self.assertEqual(self.step.call_args.kwargs["case_ids"], ["case_old"])
        self.assertEqual(result["status"], "partial")
        self.assertNotIn("SECRET_FUTURE_OUTCOME", json.dumps(client.requests))
        self.assertNotIn('"id": "future_case"', json.dumps(client.requests, ensure_ascii=False))
        self.assertEqual(result["sources"]["S1"]["tool"], "get_historical_cases")
        self.assertEqual(result["sources"]["S1"]["evidence"][0]["source_id"], "source_old")

    def test_budget_and_extra_model_orders_are_bounded(self):
        result, _ = self.run_paper([message([("paper_step", {"action": "hold", "decision_summary": "等待。", "quantity": 100})] * 25)])
        self.step.assert_not_called()
        self.assertEqual(result["usage"]["tool_calls"], 24)
        self.assertEqual(result["status"], "partial")

    def test_empty_tool_turn_content_is_a_string_and_pairing_is_preserved(self):
        result, client = self.run_paper([message([("paper_step", {
            "action": "hold", "decision_summary": "理由：等待。反证：趋势延续。失效：目标改变。"})]), message(text="等待。")])
        self.assertEqual(result["status"], "completed")
        messages = client.requests[1]["messages"]
        assistant = next(row for row in messages if row["role"] == "assistant")
        tool = next(row for row in messages if row["role"] == "tool")
        self.assertEqual(assistant["content"], "")
        self.assertIsInstance(assistant["content"], str)
        self.assertEqual(assistant["reasoning_content"], "reasoning roundtrip")
        self.assertEqual(assistant["tool_calls"][0]["id"], tool["tool_call_id"])

    def test_decision_summary_is_required_and_cannot_be_blank(self):
        for arguments in ({"action": "hold"}, {"action": "hold", "decision_summary": ""},
                          {"action": "hold", "decision_summary": "   "}):
            with self.subTest(arguments=arguments):
                result, _ = self.run_paper([message([("paper_step", arguments)]), message(text="等待。")])
                self.assertEqual(result["status"], "partial")
                self.assertEqual(result["paper_steps"], [])
        self.step.assert_not_called()

    def test_normal_research_has_read_only_expert_tools_and_source_metadata(self):
        client = FakeClient([message([("get_trading_framework", {})]), message(text=json.dumps(
            {key: "研究方法待验证[S1]" for key in agent.SECTIONS}, ensure_ascii=False))])
        result = agent.run_research("解释交易研究方法", self.store, client, "fake")
        self.assertEqual(result["status"], "completed")
        self.assertEqual(result["sources"]["S1"]["source_type"], "research_method")
        self.assertFalse(any(t["function"]["name"] in ("paper_step", "paper_observe") for t in client.requests[0]["tools"]))


class LoopbackGatewayTests(unittest.TestCase):
    def test_accepts_only_literal_loopback_http_and_keeps_https(self):
        for url in ("http://127.0.0.1:18789/v1", "http://[::1]:18789/v1", "https://api.example.org/v1"):
            with self.subTest(url=url), patch("qagent.agent.model_config", return_value={"base_url": url, "model": "fake", "api_key": "example"}), patch("openai.OpenAI") as constructor:
                agent.client_from_env()
                self.assertEqual(constructor.call_args.kwargs["base_url"], url)
                self.assertEqual(constructor.call_args.kwargs["max_retries"], 0)

    def test_rejects_dns_nonloopback_credential_and_ambiguous_urls(self):
        urls = ("http://localhost:18789/v1", "http://gateway.example/v1", "http://127.0.0.2/v1",
                "http://192.168.1.1/v1", "http://[::ffff:127.0.0.1]/v1", "http://user:pass@127.0.0.1/v1",
                "http://127.0.0.1:bad/v1", "http://127.0.0.1/v1#fragment", "http://127.0.0.1/v1?api_key=x")
        for url in urls:
            with self.subTest(url=url), patch("qagent.agent.model_config", return_value={"base_url": url, "model": "fake", "api_key": "example"}), patch("openai.OpenAI") as constructor:
                with self.assertRaises(ValueError):
                    agent.client_from_env()
                constructor.assert_not_called()


class PaperEndToEndTests(unittest.TestCase):
    def test_real_synthetic_ledger_persists_step_when_explanation_fails(self):
        import pandas as pd
        from qagent import paper
        from qagent.store import Store

        calendar = pd.bdate_range("2023-07-03", "2024-01-04")
        frames = {}
        for index, symbol in enumerate(paper.SYMBOLS):
            closes = [2 + i * (index + 1) / 1000 for i in range(len(calendar))]
            frames[symbol] = pd.DataFrame({"Open": closes, "High": [x + .1 for x in closes],
                "Low": [x - .1 for x in closes], "Close": closes, "Volume": 1000}, index=calendar)
        with TemporaryDirectory() as directory:
            store = Store(Path(directory))
            try:
                store.memory_add("SECRET_LOCAL_MEMORY")
                created = paper.create_session(store.home, "2024-01-01", "2024-01-02",
                                               histories=frames, calendar=calendar)
                first_client = FakeClient([message([("paper_observe", {}), ("paper_step", {
                    "action": "execute", "decision_summary": "理由：按程序信号执行。反证：趋势可能反转。失效：数据失效。"})]),
                    TimeoutError("provider private detail")])
                first = agent.run_research("虚拟盘决策", store, first_client, "fake", paper_session_id=created["session_id"])
                self.assertEqual(first["status"], "partial")
                self.assertEqual(len(first["paper_steps"]), 1)
                self.assertEqual(paper.status_session(store.home, created["session_id"])["completed_steps"], 1)
                self.assertTrue(store.get_run(first["run_id"])["result"]["paper_steps"])
                self.assertNotIn("SECRET_LOCAL_MEMORY", json.dumps(first_client.requests))
                self.assertNotIn("provider private detail", first["report"])
                second_client = FakeClient([message([("paper_step", {"action": "hold", "decision_summary": "等待，关注反转；信号改变时重评。"})]),
                                            message(text="选择等待；反证是趋势可能延续，失效条件是程序目标发生变化。")])
                second = agent.run_research("虚拟盘决策", store, second_client, "fake", paper_session_id=created["session_id"],
                                            parent_run_id=first["run_id"])
                self.assertEqual(second["status"], "completed")
                final = paper.status_session(store.home, created["session_id"])
                self.assertEqual(final["completed_steps"], 2)
                self.assertEqual(final["attempt_count"], 2)
                self.assertEqual(final["status"], "completed")
                self.assertEqual(store.memory_list("pending"), [])
                trajectory = paper.get_trajectory(store.home, created["session_id"])["items"]
                self.assertEqual(trajectory[0]["generation"], {"entrypoint": "agent", "run_id": first["run_id"],
                    "model": "fake", "protocol_id": "expert_study_protocol_v1", "prompt_version": 1})
                self.assertEqual([row["execution_date"] for row in trajectory],
                                 ["2024-01-01", "2024-01-02"])
            finally:
                store.close()


if __name__ == "__main__":
    unittest.main()
