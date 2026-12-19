"""Offline integration of the actual bounded loop, not a model-quality test."""

import copy
import importlib.util
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace as NS
import unittest
from unittest.mock import patch

import pandas as pd

from qagent import agent, episode
from qagent.store import Store
from qagent.trajectory import assess_episode, render_episode


def response(calls=(), text=None):
    return NS(choices=[NS(message=NS(content=text, reasoning_content="private-test-reasoning",
        tool_calls=[NS(id=f"test-{i}-{name}", function=NS(name=name, arguments=json.dumps(args)))
                    for i, (name, args) in enumerate(calls)]))])


def fixture():
    days = pd.bdate_range("2024-01-01", periods=90)
    close = [10 + i * .02 for i in range(len(days))]
    frame = pd.DataFrame({"Open": close, "High": [x + .1 for x in close],
                          "Low": [x - .1 for x in close], "Close": close,
                          "Volume": [1000 + i for i in range(len(days))]}, index=days)
    # The six synthetic decision days change trend and liquidity distinctly.
    frame.loc[days[66:72], "Close"] = [11.6, 11.9, 11.7, 11.2, 11.0, 10.9]
    frame.loc[days[66:72], "High"] = frame.loc[days[66:72], ["Open", "Close"]].max(axis=1) + .1
    frame.loc[days[66:72], "Low"] = frame.loc[days[66:72], ["Open", "Close"]].min(axis=1) - .1
    frame.attrs.update(source="synthetic_fixture", adjust="hfq")
    sources = [{"id": "policy", "title": "合成政策事实", "available_at": "2024-01-01T10:00:00+08:00",
                "content": "合成政策工具已公布。", "url": "https://example.org/policy"},
               {"id": "risk", "title": "合成风险事实", "available_at": "2024-01-01T11:00:00+08:00",
                "content": "合成经济需求仍偏弱。", "url": "https://example.org/risk"},
               {"id": "future", "title": "未来禁止资料", "available_at": "2025-01-01T11:00:00+08:00",
                "content": "此后价格结果，不应提前出现。"}]
    return days, {"510300": frame}, sources


class LifecycleClient:
    """Scripted fixture responds to real tool returns; it proves wiring only."""

    def __init__(self, action="buy", weight=.2, *, fail_after_decision=False, double_decide=False,
                 forged_reference=False, review=False, early_outcome=False):
        self.chat = NS(completions=NS(create=self.create))
        self.requests, self.round = [], 0
        self.action, self.weight = action, weight
        self.fail_after_decision, self.double_decide = fail_after_decision, double_decide
        self.forged_reference, self.review, self.early_outcome = forged_reference, review, early_outcome

    def create(self, **kwargs):
        self.requests.append(copy.deepcopy(kwargs))
        self.round += 1
        messages = kwargs["messages"]
        tools = [json.loads(m["content"]) for m in messages if m["role"] == "tool"]
        if self.review:
            if self.round == 1:
                return response([("episode_outcome", {})])
            if self.round == 2:
                output = tools[-1]
                rows = output["trajectory"]["steps"]
                return response([("episode_submit_review", {"review": {
                    "summary": "合成生命周期闭环，仅验证工程与账本。",
                    "thesis_outcome": "合成趋势随后转弱，减仓与退出记录已保留。",
                    "decision_reviews": [{"step_id": row["step_id"],
                        "assessment": f"复核 {row['decision']['action']}：当时资料与指标均已引用；结果不能倒灌判断。"} for row in rows],
                    "counterfactual_analysis": [{"scenario": row["id"],
                        "interpretation": f"程序结果收益 {row['metrics']['total_return']}，仓位与暴露不同，不能视为因果优势。"}
                        for row in output["program_result"]["counterfactuals"]],
                    "failures_and_luck": ["合成路径与脚本动作不能证明模型能力。"],
                    "lessons": ["先核查工具返回，再比较动作，保持费用和时序。"],
                    "limitations": ["合成行情、假模型，不是实际策略验证。"]}})])
            return response(text="复盘已提交，人类质量审查待完成。")
        if self.round == 1:
            calls = [("episode_observe", {}), ("episode_search", {"query": "", "limit": 8}),
                     ("episode_analyze", {"symbol": "510300", "lookback": 60})]
            if self.early_outcome:
                calls.insert(0, ("episode_outcome", {}))
            return response(calls)
        if self.round == 2:
            analysis = next(x for x in reversed(tools) if "bars" in x)
            search = next(x for x in reversed(tools) if "source_ids" in x)
            observed = next(x for x in reversed(tools) if "last_decision" in x)
            prior = observed["last_decision"]
            reason = (f"当时价格 {analysis['metrics']['price']}、20日均线 {analysis['metrics']['ma_20d']}；"
                      f"与前次 {prior['decision']['action'] if prior else '未入场'} 对照，按合成证据选择 {self.action}。")
            chosen = {"action": self.action, "symbol": "510300", "target_weight": self.weight,
                "reasoning_summary": reason, "hypothesis": "合成政策支持趋势，但需求和回撤构成反证。",
                "evidence_ids": ["future"] if self.forged_reference else search["source_ids"],
                "metric_refs": analysis["metric_refs"][:2],
                "alternatives": [{"action": "buy", "reason": "空仓可入场，有仓时新增风险需按increase判断。"},
                                 {"action": "wait", "reason": "无仓可以等待，有仓则不适用。"},
                                 {"action": "hold", "reason": "有仓可以维持，无仓则不适用。"}],
                "risk_plan": {"invalidation": "需求反证强化且趋势跌破20日均线则复核。",
                              "exit_conditions": ["趋势和政策假设共同弱化则退出。"],
                              "review_triggers": ["下一交易日收盘后重查指标。"], "max_loss_pct": 5},
                "management": {"what_changed": f"前次动作为 {prior['decision']['action'] if prior else '无'}，现价 {analysis['metrics']['price']}。",
                               "prior_thesis_status": "new" if prior is None else "weakened" if self.action in ("reduce", "sell") else "supported",
                               "why_action_now": "对照本日新增价格和原假设，按风险预算作本次选择。"},
                "uncertainties": ["下一开盘跳空及政策效果未知。"]}
            if chosen["target_weight"] is None:
                chosen.pop("target_weight")
            calls = [("episode_decide", {"decision": chosen})]
            if self.double_decide:
                calls.append(("episode_decide", {"decision": dict(chosen, reasoning_summary=reason + "重复请求") }))
            return response(calls)
        if self.fail_after_decision:
            raise RuntimeError("synthetic transport stopped after financial step")
        return response(text="当时价格和20日均线已核对；本轮风险预算与反证已入档。")


class EpisodeIntegrationTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.home = Path(self.temp.name)
        self.store = Store(self.home)
        self.days, self.frames, self.sources = fixture()

    def tearDown(self):
        self.store.close()
        self.temp.cleanup()

    def create(self, sessions=6):
        return episode.create_episode(self.home, self.days[66].date().isoformat(),
            self.days[65 + sessions].date().isoformat(), histories=self.frames,
            calendar=self.days, sources=self.sources)["episode_id"]

    def run_turn(self, identity, client):
        return agent.run_research("调查机会、比较动作并管理已有仓位，只依当时证据。", self.store,
            client=client, model="synthetic-client", episode_session_id=identity)

    def test_complete_actual_loop_lifecycle_and_post_episode_review(self):
        identity = self.create()
        run_ids = []
        for action, weight in [("buy", .2), ("increase", .5), ("hold", None),
                               ("reduce", .1), ("sell", 0), ("wait", None)]:
            client = LifecycleClient(action, weight)
            result = self.run_turn(identity, client)
            self.assertEqual(result["status"], "completed", result["report"][-2000:])
            self.assertEqual(len(result["episode_steps"]), 1)
            self.assertEqual(result["usage"]["model_calls"], 3)
            run_ids.append(result["run_id"])
        reviewed = self.run_turn(identity, LifecycleClient(review=True))
        self.assertEqual(reviewed["status"], "completed", reviewed["report"][-2000:])
        trajectory = episode.episode_trajectory(self.home, identity)
        assessment = assess_episode(trajectory)
        self.assertTrue(assessment["research_chain_complete"], assessment["gaps"])
        self.assertTrue(assessment["lifecycle_complete"])
        self.assertFalse(assessment["countable_model_episode"])
        self.assertEqual(assessment["domain_quality_review"]["status"], "pending_human")
        self.assertEqual(assessment["sample_origin"], "synthetic_test")
        self.assertEqual(assessment["sample_kind"], "closed_trade_episode")
        rows = trajectory["steps"]
        self.assertEqual([r["decision"]["action"] for r in rows], ["buy", "increase", "hold", "reduce", "sell", "wait"])
        self.assertIn("20日均线", rows[0]["decision"]["reasoning_summary"])
        self.assertIn(str(rows[0]["portfolio_before"]["equity"]), json.dumps(rows[0]))
        self.assertIn("前次动作为 increase", rows[2]["decision"]["management"]["what_changed"])
        fees = sum(float(fill["fees"]) for row in rows for fill in row["fills"])
        self.assertGreater(fees, 0)
        self.assertAlmostEqual(fees, trajectory["program_result"]["summary"]["fees"])
        for row, run_id in zip(rows, run_ids):
            persisted = self.store.get_run(run_id)
            self.assertNotIn("private-test-reasoning", json.dumps(persisted))
            actual = [event["payload"] for event in persisted["events"] if event["kind"] == "tool"]
            self.assertEqual(len(row["tools"]), len(actual))
            self.assertEqual([t["call_id"] for t in row["tools"]], [t["call_id"] for t in actual])
            for ref in row["decision"]["evidence_ids"]:
                self.assertTrue(any(ref in json.dumps(t["result"]) for t in row["tools"] if t["name"] == "episode_search"))
            self.assertNotIn("future", json.dumps(row))
        self.assertEqual(len(trajectory["program_result"]["counterfactuals"]), 4)
        self.assertIn("公开判断依据", render_episode(trajectory))
        archive = "".join(p.read_text(encoding="utf-8") for p in self.home.rglob("*.json"))
        self.assertNotIn("private-test-reasoning", archive)

    def test_one_run_cannot_advance_two_days(self):
        identity = self.create()
        result = self.run_turn(identity, LifecycleClient(double_decide=True))
        self.assertEqual(episode.observe_episode(self.home, identity)["steps_completed"], 1)
        self.assertEqual(len(result["episode_steps"]), 1)

    def test_failed_answer_preserves_executed_fill_and_resumes_next_day(self):
        identity = self.create()
        result = self.run_turn(identity, LifecycleClient(fail_after_decision=True))
        self.assertEqual(result["status"], "partial")
        first = episode.episode_trajectory(self.home, identity)["steps"][0]
        self.assertTrue(first["fills"])
        self.assertTrue(first["tools"])
        self.run_turn(identity, LifecycleClient("hold", None))
        rows = episode.episode_trajectory(self.home, identity)["steps"]
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[0]["step_id"], first["step_id"])
        self.assertGreater(rows[1]["as_of"], first["as_of"])

    def test_future_source_and_outcome_not_available_before_execution(self):
        identity = self.create()
        result = self.run_turn(identity, LifecycleClient(forged_reference=True, early_outcome=True))
        self.assertEqual(result["status"], "partial")
        self.assertEqual(episode.observe_episode(self.home, identity)["steps_completed"], 0)
        ledger = self.store.get_run(result["run_id"])["events"]
        tools = [r["payload"] for r in ledger if r["kind"] == "tool"]
        self.assertIn("error", next(t["result"] for t in tools if t["name"] == "episode_outcome"))
        self.assertIn("error", next(t["result"] for t in tools if t["name"] == "episode_decide"))
        self.assertNotIn("future", json.dumps(next(t["result"] for t in tools if t["name"] == "episode_search")))


class PilotHarnessTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = Path(__file__).resolve().parents[1] / "scripts" / "run_episode_pilot.py"
        spec = importlib.util.spec_from_file_location("episode_pilot_harness_test", path)
        cls.pilot = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cls.pilot)

    def test_default_routes_only_to_offline_tests_without_credentials_or_network(self):
        with patch.object(Path, "read_text", side_effect=AssertionError("offline default opened a credential file")), \
                patch("socket.socket.connect", side_effect=AssertionError("offline default opened network")), \
                patch.object(self.pilot, "online", side_effect=AssertionError("entered online branch")), \
                patch.object(self.pilot.subprocess, "run", return_value=NS(returncode=0)) as offline:
            self.assertEqual(self.pilot.main([]), 0)
        self.assertIn("test_episode_integration.py", offline.call_args.args[0])
        self.assertNotIn("--online", offline.call_args.args[0])

    def test_stream_wrapper_closes_normal_and_early_cancel_and_records_only_model(self):
        for cancel in (False, True):
            with self.subTest(cancel=cancel):
                stream = NS(close=NS())
                stream.close = unittest.mock.Mock()
                class Chunks:
                    close = stream.close
                    def __iter__(self):
                        yield NS(model="fixed:model", reasoning_content="private-provider-data")
                        yield NS(model="fixed:model", reasoning_content="private-provider-data")
                models, errors = [], []
                iterator = self.pilot.audited_stream(Chunks(), models, errors)
                if cancel:
                    next(iterator)
                    iterator.close()
                else:
                    list(iterator)
                stream.close.assert_called_once()
                self.assertEqual(models, ["fixed:model"])
                self.assertEqual(errors, [])
                self.assertNotIn("private-provider-data", json.dumps((models, errors)))

    def test_stream_wrapper_closes_failure_and_preserves_safe_error(self):
        close = unittest.mock.Mock()
        class FailingChunks:
            def __iter__(self):
                yield NS(model="fixed:model")
                raise RuntimeError("private-provider-data")
        stream = FailingChunks()
        stream.close = close
        models, errors = [], []
        with self.assertRaises(RuntimeError):
            list(self.pilot.audited_stream(stream, models, errors))
        close.assert_called_once()
        self.assertEqual(models, ["fixed:model"])
        self.assertEqual(errors[0]["exception"], "RuntimeError")
        self.assertNotIn("private-provider-data", json.dumps(errors))


if __name__ == "__main__":
    unittest.main()
