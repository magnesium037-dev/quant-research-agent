import contextlib
import io
import json
import os
import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch

from qagent.cli import main, parser
from qagent.store import Store


class CliTests(unittest.TestCase):
    def test_chat_followup_context_and_thinking_switch(self):
        from qagent.agent import run_research
        from test_agent import FakeClient, message
        import json
        requests = []
        def fake_run(question, store, **kwargs):
            client = FakeClient([message(text=json.dumps({"reply": "你好，我能查询资料。"}))])
            result = run_research(question, store, client, "fake", **kwargs)
            requests.append((question, kwargs, client.requests))
            return result
        with tempfile.TemporaryDirectory() as folder:
            stream = io.StringIO()
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), patch("qagent.cli.run_research", side_effect=fake_run), \
                 patch("builtins.input", side_effect=["你好", "/context", "/thinking off", "你能做什么", "/new", "再来", "/exit"]), \
                 contextlib.redirect_stdout(stream):
                self.assertEqual(main(["chat"]), 0)
            self.assertEqual(requests[1][0], "你能做什么")
            self.assertEqual(requests[1][1]["previous"]["question"], "你好")
            self.assertIsNone(requests[2][1]["previous"])
            self.assertIn('"messages"', stream.getvalue())
            self.assertIn("[上下文]", stream.getvalue())
            self.assertEqual(stream.getvalue().count("reasoning roundtrip"), 1)
            self.assertNotIn("## 证据", stream.getvalue())

    def test_commands(self):
        for command in (["ask", "test", "--file", "x.pdf"], ["chat"], ["memory", "approve", "a"],
                        ["allocation"], ["plan", "--cash", "10000", "--position", "510300:100:100"], ["review", "old-run"],
                        ["runs", "show", "b"], ["backtest", "--symbols", "510300", "510500", "--start", "2020-01-01", "--end", "2021-01-01"]):
            self.assertTrue(parser().parse_args(command).command)

    def test_direct_plan_needs_no_model_and_persists_snapshot(self):
        plan = {"status": "plan_ready", "action": "rebalance", "reason": "合成方案", "strategy_id": "fixture",
                "strategy_version": 1, "signal_date": "2026-10-16", "execution_date": "2026-10-19",
                "next_execution_date": "2026-10-26", "target_weights": {"510300": .495}, "cash_weight": .505,
                "orders": [], "warnings": [], "_snapshot": {"prices": [1, 2]}}
        with tempfile.TemporaryDirectory() as folder:
            stream = io.StringIO()
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), \
                 patch("qagent.planning.plan_rebalance", return_value=plan) as build, \
                 patch("qagent.cli.model_config", side_effect=AssertionError("不得读取模型配置")), \
                 patch("qagent.cli.run_research") as model, contextlib.redirect_stdout(stream):
                self.assertEqual(main(["plan", "--cash", "10000", "--position", "510300:100:100"]), 0)
            model.assert_not_called()
            self.assertEqual(build.call_args.args[0]["positions"][0]["available_quantity"], 100)
            self.assertIn("## 建议", stream.getvalue())
            with contextlib.closing(Store(Path(folder))) as store:
                result = store.get_run(store.list_runs()[0]["id"])["result"]
                saved = result["action_plans"][0]
                self.assertNotIn("_snapshot", saved)
                self.assertEqual(store.get_snapshot(saved["snapshot_id"]), {"prices": [1, 2]})

    def test_direct_failure_is_recorded_and_invalid_position_does_not_call_provider(self):
        with tempfile.TemporaryDirectory() as folder:
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), patch("qagent.planning.plan_rebalance") as build, \
                 contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(main(["plan", "--cash", "100", "--position", "broken"]), 1)
            build.assert_not_called()
            with contextlib.closing(Store(Path(folder))) as store:
                self.assertEqual(store.list_runs()[0]["status"], "failed")

    def test_allocation_provider_failure_is_saved_without_model_configuration(self):
        with tempfile.TemporaryDirectory() as folder:
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), \
                 patch("qagent.cli.model_config", side_effect=AssertionError("不得读取模型配置")), \
                 patch("qagent.planning.plan_rebalance", side_effect=TimeoutError("fixture")), \
                 contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(main(["allocation"]), 1)
            with contextlib.closing(Store(Path(folder))) as store:
                record = store.get_run(store.list_runs()[0]["id"])
                self.assertEqual(record["status"], "failed")
                self.assertEqual(record["result"]["error"], "TimeoutError")

    def test_review_records_new_run_and_prints_price_comparison(self):
        review = {"status": "success", "note": "未确认清单不代表收益", "data": [
            {"symbol": "510300", "reference_price": 1, "latest_price": 1.02, "price_change": .02,
             "quote_time": "2026-10-16T15:00:00+08:00"}]}
        with tempfile.TemporaryDirectory() as folder:
            stream = io.StringIO()
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), \
                 patch("qagent.planning.review_plan", return_value=review) as check, \
                 patch("qagent.cli.run_research") as model, contextlib.redirect_stdout(stream):
                self.assertEqual(main(["review", "old-run"]), 0)
            model.assert_not_called()
            self.assertEqual(check.call_args.args[1], "old-run")
            self.assertIn("2.00%", stream.getvalue())
            self.assertIn("最新可得价", stream.getvalue())
            self.assertIn("2026-10-16T15:00:00+08:00", stream.getvalue())
            with contextlib.closing(Store(Path(folder))) as store:
                result = store.get_run(store.list_runs()[0]["id"])["result"]
                self.assertIn("review", result)
                self.assertEqual(result["plan_reviews"], [review])
                self.assertNotIn("action_plans", result)

    def test_review_without_original_quote_is_partial(self):
        review = {"status": "no_reference", "data": [], "note": "没有原始报价，无法核对"}
        with tempfile.TemporaryDirectory() as folder:
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), \
                 patch("qagent.planning.review_plan", return_value=review), \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(main(["review", "old-run"]), 1)
            with contextlib.closing(Store(Path(folder))) as store:
                record = store.get_run(store.list_runs()[0]["id"])
                self.assertEqual(record["status"], "partial")
                self.assertEqual(record["result"]["plan_reviews"], [review])

    def test_plain_portfolio_explicit_input_invalid_update_and_new_session(self):
        seen = []
        def runner(question, store, **kwargs):
            seen.append(kwargs["portfolio"])
            run_id = store.create_run(question)
            result = {"run_id": run_id, "status": "completed", "report": "合成回答"}
            store.finish_run(run_id, result)
            return result
        with tempfile.TemporaryDirectory() as folder:
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), patch("qagent.cli.run_research", side_effect=runner), \
                 patch("builtins.input", side_effect=['/portfolio {"cash":20000,"positions":[]}', '/portfolio broken',
                    '调仓', '/portfolio clear', '再算', '/portfolio {"cash":30000,"positions":[]}', '/new', '目标', '/exit']), \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(main(["chat", "--plain"]), 0)
        self.assertEqual(seen[0]["cash"], 20000)
        self.assertIsNone(seen[1])
        self.assertIsNone(seen[2])

    def test_ask_explicit_portfolio_is_validated(self):
        def runner(question, store, **kwargs):
            self.assertEqual(kwargs["portfolio"]["cash"], 10000)
            run_id = store.create_run(question)
            return {"run_id": run_id, "status": "completed", "report": "目标"}
        with tempfile.TemporaryDirectory() as folder:
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), patch("qagent.cli.run_research", side_effect=runner), \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(main(["ask", "如何调仓", "--portfolio", '{"cash":10000,"positions":[]}']), 0)

    def test_bare_command_defaults_to_chat(self):
        with patch("qagent.cli.run_research") as run, patch("builtins.input", side_effect=EOFError), contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(main([]), 0)
        run.assert_not_called()

    def test_doctor_offline_no_client_no_secret(self):
        stream = io.StringIO()
        with patch.dict(os.environ, {"LLM_BASE_URL": "https://test", "LLM_MODEL": "fake", "LLM_API_KEY": "SECRET"}), patch("qagent.cli.client_from_env") as client, contextlib.redirect_stdout(stream):
            self.assertEqual(main(["doctor"]), 0)
            client.assert_not_called()
        self.assertNotIn("SECRET", stream.getvalue())

    def test_doctor_missing_config(self):
        with patch.dict(os.environ, {"QAGENT_CONFIG": str(Path(tempfile.gettempdir()) / "qagent-no-config.json")}, clear=True), contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(main(["doctor"]), 1)

    def test_reasonix_config_is_used_without_printing_key(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "config.json"
            path.write_text('{"apiKey":"sk-test-secret-1234567890","model":"deepseek-v4-flash"}', encoding="utf-8")
            stream = io.StringIO()
            with patch.dict(os.environ, {"QAGENT_CONFIG": str(path)}, clear=True), contextlib.redirect_stdout(stream):
                self.assertEqual(main(["doctor"]), 0)
            self.assertIn("deepseek-flash", stream.getvalue())
            self.assertNotIn("sk-test-secret", stream.getvalue())


if __name__ == "__main__":
    unittest.main()
