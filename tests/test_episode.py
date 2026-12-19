import copy
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import pandas as pd

from qagent import episode


def fixtures(symbols=("510300",), count=90):
    days = pd.bdate_range("2024-01-01", periods=count)
    frames = {}
    for number, symbol in enumerate(symbols):
        close = [10 + i * .02 + number for i in range(count)]
        frames[symbol] = pd.DataFrame({"Open": close, "High": [x + .1 for x in close],
                                      "Low": [x - .1 for x in close], "Close": close,
                                      "Volume": [1000 + i for i in range(count)]}, index=days)
        frames[symbol].attrs.update(adjust="hfq", source="synthetic_fixture")
    return days, frames


def decision(action="wait", weight=None, symbol="510300", **extra):
    return {"action": action, "symbol": symbol, "target_weight": weight,
            "reasoning_summary": "成交量变化与趋势仍需交叉核对，按当前证据比较仓位。",
            "hypothesis": "趋势延续但保留反向证据检查。", "evidence_ids": [], "metric_refs": [],
            "alternatives": [{"action": "buy", "reason": "趋势有待确认。"},
                             {"action": "hold", "reason": "维持现有仓位等待新证据。"},
                             {"action": "wait", "reason": "可以推迟承担风险。"}],
            "risk_plan": {"exit_condition": "若趋势证据逆转则退出。", "max_loss_pct": 5},
            "management": {"change": "依据本时点新证据调整。"}, "uncertainties": ["未来成交存在跳空。"],
            **extra}


class EpisodeTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.home = Path(self.directory.name)
        self.days, self.frames = fixtures()

    def tearDown(self):
        self.directory.cleanup()

    def create(self, sessions=6, sources=None, frames=None, symbols=None):
        return episode.create_episode(self.home, self.days[66].date().isoformat(),
                                      self.days[65 + sessions].date().isoformat(), symbols=symbols,
                                      histories=self.frames if frames is None else frames, calendar=self.days,
                                      sources=[] if sources is None else sources)

    def step(self, identity, chosen):
        return episode.decide_episode(self.home, identity, chosen,
                                      expected_as_of=episode.observe_episode(self.home, identity)["as_of"],
                                      audit_context={"run_id": "trusted-run", "model": "synthetic-model"})

    def test_complete_buy_increase_hold_reduce_sell_wait(self):
        identity = self.create()["episode_id"]
        outputs = [self.step(identity, decision(action, weight)) for action, weight in
                   [("buy", .2), ("increase", .5), ("hold", None), ("reduce", .1), ("sell", 0), ("wait", None)]]
        self.assertEqual([x["step"]["fills"][0]["side"] if x["step"]["fills"] else "none" for x in outputs],
                         ["buy", "buy", "none", "sell", "sell", "none"])
        self.assertEqual(outputs[-1]["status"], "completed")
        self.assertFalse(outputs[-1]["lifecycle_open"])
        trajectory = episode.episode_trajectory(self.home, identity)
        self.assertEqual(len(trajectory["steps"]), 6)
        self.assertEqual(trajectory["steps"][2]["decision"]["management"]["change"], "依据本时点新证据调整。")
        self.assertEqual(trajectory["steps"][0]["generation"]["model"], "synthetic-model")
        self.assertEqual(trajectory["sample_origin"], "synthetic_test")
        self.assertEqual(len(trajectory["program_result"]["counterfactuals"]), 4)

    def test_read_tools_do_not_advance_and_history_is_truncated(self):
        created = self.create()
        identity, as_of = created["episode_id"], created["as_of"]
        for _ in range(2):
            analysis = episode.analyze_episode(self.home, identity, "510300", 120)
            self.assertTrue(all(x["date"] <= as_of for x in analysis["bars"]))
            self.assertEqual(analysis["as_of"], as_of)
            episode.search_episode_evidence(self.home, identity)
        self.assertEqual(episode.observe_episode(self.home, identity)["steps_completed"], 0)
        self.assertNotIn("end", created)
        self.assertNotIn("prices", created)
        self.assertEqual(len(analysis["bars"]), 66)

    def test_source_availability_time_and_date_precision(self):
        as_of = self.days[65].date().isoformat()
        sources = [{"id": "morning", "title": "已公布", "available_at": as_of + "T10:00:00+08:00",
                    "facts": [{"id": "f1", "statement": "已知事实", "locator": "p1"}]},
                   {"id": "after", "title": "盘后资料", "available_at": as_of + "T16:00:00+08:00", "content": "盘后"},
                   {"id": "date-only", "title": "未知发布时间", "available_at": as_of, "content": "当日日末"},
                   {"id": "future", "title": "未来资料", "available_at": "2025-01-01", "content": "未来"}]
        identity = self.create(sources=sources)["episode_id"]
        found = episode.search_episode_evidence(self.home, identity)
        self.assertEqual(found["source_ids"], ["morning"])
        self.assertEqual(found["items"][0]["content"], "已知事实")
        with self.assertRaisesRegex(ValueError, "evidence_ids"):
            self.step(identity, decision(evidence_ids=["future"]))
        self.step(identity, decision(evidence_ids=["morning"]))
        self.assertEqual(set(episode.search_episode_evidence(self.home, identity)["source_ids"]),
                         {"morning", "after", "date-only"})

    def test_future_changes_do_not_change_current_analysis_or_execution(self):
        first = self.create()["episode_id"]
        altered = copy.deepcopy(self.frames)
        altered["510300"].loc[self.days[69]:, ["Open", "High", "Low", "Close"]] *= 3
        second = self.create(frames=altered)["episode_id"]
        a = episode.analyze_episode(self.home, first, "510300")
        b = episode.analyze_episode(self.home, second, "510300")
        self.assertEqual(a["metrics"], b["metrics"])
        self.assertEqual(a["bars"], b["bars"])
        for action, weight in [("buy", .4), ("hold", None)]:
            a, b = self.step(first, decision(action, weight)), self.step(second, decision(action, weight))
            self.assertEqual(a["account"], b["account"])
            self.assertEqual(a["step"]["fills"], b["step"]["fills"])

    def test_prior_close_sizing_and_cash_conservation(self):
        identity = self.create()["episode_id"]
        observation = episode.observe_episode(self.home, identity)
        close = self.frames["510300"].loc[observation["as_of"], "Close"]
        result = self.step(identity, decision("buy", .6))
        fill = result["step"]["fills"][0]
        self.assertAlmostEqual(fill["quantity"], 60000 / close)
        self.assertAlmostEqual(fill["fees"], fill["notional"] * .0005)
        self.assertAlmostEqual(result["account"]["cash"] + fill["notional"] + fill["fees"], 100000)
        self.assertGreaterEqual(result["account"]["cash"], 0)

    def test_gap_limits_buy_to_cash_without_negative_balance(self):
        frames = copy.deepcopy(self.frames)
        frames["510300"].loc[self.days[66], ["Open", "High", "Low", "Close"]] *= 10
        identity = self.create(frames=frames)["episode_id"]
        result = self.step(identity, decision("buy", .6))
        self.assertTrue(result["step"]["execution"]["partial_or_unfilled"])
        self.assertGreaterEqual(result["account"]["cash"], 0)
        self.assertLess(result["account"]["cash"], .000001)

    def test_action_semantics_and_weight_cap(self):
        identity = self.create()["episode_id"]
        for chosen in [decision("buy", .61), decision("sell", 0), decision("increase", .5),
                       decision("reduce", .1), decision("hold", .4), decision("buy", -1)]:
            with self.assertRaises(ValueError):
                self.step(identity, chosen)
        self.step(identity, decision("buy", .3))
        for chosen in [decision("buy", .2), decision("increase", .1), decision("reduce", .5), decision("sell", .1)]:
            with self.assertRaises(ValueError):
                self.step(identity, chosen)
        self.assertEqual(episode.observe_episode(self.home, identity)["steps_completed"], 1)

    def test_refs_must_be_current_and_known(self):
        identity = self.create()["episode_id"]
        analysis = episode.analyze_episode(self.home, identity, "510300")
        chosen = decision(metric_refs=analysis["metric_refs"][:2])
        self.step(identity, chosen)
        with self.assertRaisesRegex(ValueError, "metric_refs"):
            self.step(identity, chosen)
        with self.assertRaisesRegex(ValueError, "metric_refs"):
            self.step(identity, decision(metric_refs=["metric:made-up"]))

    def test_restart_and_stale_decision_rejected_without_future_details(self):
        created = self.create()
        identity, old = created["episode_id"], created["as_of"]
        advanced = self.step(identity, decision("buy", .2))
        reopened = episode.observe_episode(Path(str(self.home)), identity)
        self.assertEqual(reopened["account"], advanced["account"])
        with self.assertRaisesRegex(ValueError, "Stale") as caught:
            episode.decide_episode(self.home, identity, decision("sell", 0), expected_as_of=old)
        self.assertNotIn(advanced["as_of"], str(caught.exception))
        self.assertEqual(episode.observe_episode(self.home, identity)["steps_completed"], 1)
        stored = json.loads((self.home / "episodes" / (identity + ".json")).read_text(encoding="utf-8"))
        self.assertEqual(stored["attempts"][-1]["status"], "rejected_stale")

    def test_concurrent_writers_can_advance_a_frozen_observation_only_once(self):
        created = self.create()
        identity, as_of = created["episode_id"], created["as_of"]
        def advance():
            try:
                return episode.decide_episode(self.home, identity, decision(), expected_as_of=as_of)["advanced"]
            except ValueError as exc:
                return str(exc)
        with ThreadPoolExecutor(max_workers=2) as workers:
            results = list(workers.map(lambda _: advance(), range(2)))
        self.assertEqual(results.count(True), 1)
        self.assertEqual(sum(isinstance(x, str) and "Stale" in x for x in results), 1)
        self.assertEqual(episode.observe_episode(self.home, identity)["steps_completed"], 1)

    def test_failed_atomic_save_does_not_advance_after_restart(self):
        created = self.create()
        identity = created["episode_id"]
        with patch("qagent.episode.os.replace", side_effect=OSError("simulated interrupted replace")):
            with self.assertRaises(OSError):
                self.step(identity, decision("buy", .3))
        reopened = episode.observe_episode(self.home, identity)
        self.assertEqual(reopened["steps_completed"], 0)
        self.assertEqual(reopened["account"]["cash"], 100000)
        self.assertEqual(list((self.home / "episodes").glob("*.tmp")), [])

    def test_counterfactuals_and_review_are_unavailable_before_completion(self):
        identity = self.create(sessions=2)["episode_id"]
        with self.assertRaisesRegex(ValueError, "completed"):
            episode.review_episode(self.home, identity)
        with self.assertRaisesRegex(ValueError, "completed"):
            episode.save_episode_review(self.home, identity, {"summary": "premature"})
        current = episode.episode_trajectory(self.home, identity)
        self.assertIsNone(current["review"])
        self.assertIsNone(current["program_result"])
        self.step(identity, decision("buy", .3))
        self.step(identity, decision("hold"))
        result = episode.review_episode(self.home, identity)
        self.assertTrue(result["lifecycle_open"])
        self.assertEqual(result["summary"]["positions"]["510300"], episode.observe_episode(self.home, identity)["account"]["positions"]["510300"])
        self.assertEqual(result["counterfactuals"][0]["metrics"]["total_return"], 0)
        self.assertEqual(result["counterfactuals"][2]["metrics"]["total_return"], 0)
        review = {"summary": "公开复盘", "thesis_outcome": "证据仍需补充"}
        episode.save_episode_review(self.home, identity, review, audit_context={"model": "synthetic"})
        trajectory = episode.episode_trajectory(self.home, identity)
        self.assertEqual(trajectory["review"], review)
        self.assertEqual(trajectory["review_generation"]["model"], "synthetic")
        with self.assertRaisesRegex(ValueError, "immutable"):
            episode.save_episode_review(self.home, identity, {"summary": "changed"})

    def test_baseline_buy_hold_delay_and_weekly_use_same_execution_rules(self):
        identity = self.create(sessions=8)["episode_id"]
        for _ in range(8):
            self.step(identity, decision())
        comparisons = {b["id"]: b for b in episode.review_episode(self.home, identity)["counterfactuals"]}
        buy = comparisons["buy_hold_50pct"]
        delay = comparisons["delayed_3_sessions_50pct"]
        self.assertEqual(len(buy["daily"][0]["fills"]), 1)
        self.assertTrue(all(not x["fills"] for x in buy["daily"][1:]))
        self.assertTrue(all(not x["fills"] for x in delay["daily"][:3]))
        self.assertEqual(len(delay["daily"][3]["fills"]), 1)
        fixed = comparisons["fixed_momentum_60_2_weekly"]
        self.assertEqual(fixed["assumptions"]["slot_weight"], .495)
        for row in fixed["daily"]:
            if row["fills"]:
                self.assertEqual(pd.Timestamp(row["date"]).weekday(), 0)

    def test_multiple_symbols_share_cash_and_preserve_other_quantities(self):
        days, frames = fixtures(("510300", "510500"))
        identity = self.create(frames=frames, symbols=["510300", "510500"])["episode_id"]
        first = self.step(identity, decision("buy", .6))
        quantity = first["account"]["positions"]["510300"]
        second = self.step(identity, decision("buy", .6, "510500"))
        self.assertEqual(second["account"]["positions"]["510300"], quantity)
        self.assertGreaterEqual(second["account"]["cash"], 0)
        self.assertTrue(second["step"]["execution"]["partial_or_unfilled"])

    def test_missing_days_and_explicit_universe_failure_do_not_shrink(self):
        missing = {"510300": self.frames["510300"].drop(self.days[67])}
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.create(frames=missing)
        with self.assertRaisesRegex(ValueError, "exactly"):
            self.create(symbols=["510300", "510500"])
        self.assertFalse((self.home / "episodes").exists())

    def test_provider_failure_does_not_echo_future_prices(self):
        with patch("qagent.paper_data.get_tencent_history", side_effect=ValueError("future price 987654")):
            with self.assertRaises(ValueError) as caught:
                episode.create_episode(self.home, self.days[66].date().isoformat(), self.days[70].date().isoformat(),
                                       calendar=self.days, sources=[])
        self.assertNotIn("987654", str(caught.exception))

    def test_tool_audit_is_bound_once_and_hash_is_reproducible(self):
        identity = self.create()["episode_id"]
        result = self.step(identity, decision("buy", .2))
        row = result["step"]
        log = [{"name": "analyze_episode", "arguments": {"symbol": "510300"},
                "result_hash": "synthetic-hash", "as_of": row["as_of"]}]
        bound = episode.attach_episode_audit(self.home, identity, row["step_id"], log)
        again = episode.attach_episode_audit(self.home, identity, row["step_id"], log)
        self.assertEqual(bound, again)
        self.assertEqual(episode.episode_trajectory(self.home, identity)["steps"][0]["tools"], log)
        with self.assertRaisesRegex(ValueError, "immutable"):
            episode.attach_episode_audit(self.home, identity, row["step_id"], [])

    def test_safe_ids_and_snapshot_integrity(self):
        for identity in ["../bad", "A" * 32, "1" * 31, ""]:
            with self.assertRaises(ValueError):
                episode.observe_episode(self.home, identity)
        identity = self.create()["episode_id"]
        path = self.home / "episodes" / (identity + ".json")
        stored = json.loads(path.read_text(encoding="utf-8"))
        stored["snapshot"]["prices"]["510300"][-1][3] += 1
        path.write_text(json.dumps(stored), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "unavailable or invalid"):
            episode.observe_episode(self.home, identity)

    def test_model_provenance_requires_all_trusted_steps_and_real_data(self):
        synthetic = self.create(sessions=1)["episode_id"]
        episode.decide_episode(self.home, synthetic, decision(), audit_context={"model_run": True})
        self.assertEqual(episode.episode_trajectory(self.home, synthetic)["sample_origin"], "synthetic_test")
        real = copy.deepcopy(self.frames)
        real["510300"].attrs["source"] = "archived_market_source"
        identity = self.create(sessions=2, frames=real)["episode_id"]
        self.assertEqual(episode.episode_trajectory(self.home, identity)["sample_origin"], "historical_reconstruction")
        episode.decide_episode(self.home, identity, decision(), audit_context={"model_run": True, "model": "verified"})
        self.assertEqual(episode.episode_trajectory(self.home, identity)["sample_origin"], "model_run")
        episode.decide_episode(self.home, identity, decision(), audit_context={"model_run": False, "model": "fake"})
        self.assertEqual(episode.episode_trajectory(self.home, identity)["sample_origin"], "historical_reconstruction")

    def test_metrics_are_canonical_refs_with_prior_close_portfolio_values(self):
        identity = self.create()["episode_id"]
        analysis = episode.analyze_episode(self.home, identity, "510300")
        ref = f'metric:510300:{analysis["as_of"]}:return_20d'
        portfolio_ref = f'metric:portfolio:{analysis["as_of"]}:exposure'
        result = self.step(identity, decision("buy", .3, metric_refs=[ref, portfolio_ref]))
        recorded = result["step"]["metrics"]
        self.assertEqual(recorded[ref]["value"], analysis["metrics"]["return_20d"])
        self.assertEqual(recorded[ref]["as_of"], analysis["as_of"])
        self.assertEqual(recorded[portfolio_ref]["value"], 0)
        self.assertEqual(recorded[portfolio_ref]["unit"], "ratio")
        self.assertTrue(result["step"]["advanced"])

    def test_opportunity_is_explicit_bounded_and_frozen_before_decisions(self):
        identity = self.create()["episode_id"]
        self.assertIn("hypothesis", episode.observe_episode(self.home, identity)["opportunity"])
        opportunity = {"event": "已公布的政策调整", "hypothesis": "量能确认后可能出现趋势持续。"}
        first = episode.set_episode_opportunity(self.home, identity, opportunity)
        self.assertEqual(first, episode.set_episode_opportunity(self.home, identity, opportunity))
        with self.assertRaisesRegex(ValueError, "immutable"):
            episode.set_episode_opportunity(self.home, identity, {"event": "新事件", "thesis": "新假设"})
        self.assertEqual(episode.episode_trajectory(self.home, identity)["opportunity"]["event"], opportunity["event"])
        self.step(identity, decision())
        with self.assertRaisesRegex(ValueError, "before"):
            episode.set_episode_opportunity(self.home, identity, opportunity)
        with self.assertRaisesRegex(ValueError, "hypothesis"):
            episode._opportunity({"event": "只有事件"})

    def test_position_anchor_preserves_original_entry_beyond_recent_window(self):
        identity = self.create(sessions=8)["episode_id"]
        risk = {"exit_condition": "量能确认失败且趋势破坏时退出。", "max_loss_pct": 4}
        entered = self.step(identity, decision("buy", .2, reasoning_summary="最初入场的可验证理由。", risk_plan=risk))
        first_row = entered["step"]
        for number in range(5):
            self.step(identity, decision("hold", management={"revision": f"第{number + 1}次检查：止损条件仍适用。"}))
        observed = episode.observe_episode(self.home, identity)
        self.assertEqual(len(observed["last_steps"]), 3)
        self.assertNotIn(first_row["step_id"], [row["step_id"] for row in observed["last_steps"]])
        anchor = observed["position_anchors"]["510300"]
        self.assertEqual(anchor["step_id"], first_row["step_id"])
        self.assertEqual(anchor["decision"]["reasoning_summary"], "最初入场的可验证理由。")
        self.assertEqual(anchor["decision"]["risk_plan"], risk)
        self.assertNotIn("tools", anchor)
        self.assertEqual(observed["last_decision"]["decision"]["management"]["revision"], "第5次检查：止损条件仍适用。")

    def test_position_anchor_is_cleared_on_exit_and_refreshed_on_reentry(self):
        identity = self.create(sessions=10)["episode_id"]
        initial = self.step(identity, decision("buy", .3))["step"]
        for _ in range(4):
            self.step(identity, decision("hold"))
        exited = self.step(identity, decision("sell", 0))
        self.assertEqual(exited["position_anchors"], {})
        reentered = self.step(identity, decision("buy", .1, reasoning_summary="重新入场的新事件理由。"))["step"]
        for _ in range(3):
            self.step(identity, decision("hold"))
        observed = episode.observe_episode(self.home, identity)
        self.assertNotEqual(initial["step_id"], observed["position_anchors"]["510300"]["step_id"])
        self.assertEqual(reentered["step_id"], observed["position_anchors"]["510300"]["step_id"])
        self.assertEqual(observed["position_anchors"]["510300"]["decision"]["reasoning_summary"], "重新入场的新事件理由。")

    def test_position_anchors_are_bounded_and_ignore_injected_metadata(self):
        symbols = ["510300", "510500", "159915", "159901", "510050"]
        days, frames = fixtures(tuple(symbols))
        identity = self.create(sessions=9, symbols=symbols, frames=frames)["episode_id"]
        fake = {"510300": {"as_of": "2099-01-01", "decision": {"reasoning_summary": "未来入场"}}}
        episode.set_episode_opportunity(self.home, identity, {
            "event": "候选事件", "hypothesis": "待验证趋势", "position_anchors": fake})
        self.assertEqual(episode.observe_episode(self.home, identity)["position_anchors"], {})
        for symbol in symbols:
            self.step(identity, decision("buy", .1, symbol))
        for _ in range(4):
            self.step(identity, decision("hold"))
        observed = episode.observe_episode(self.home, identity)
        self.assertEqual(set(observed["position_anchors"]), set(symbols))
        self.assertEqual(len(observed["position_anchors"]), 5)
        self.assertTrue(all(anchor["execution_date"] <= observed["as_of"]
                            and anchor["as_of"] <= observed["as_of"]
                            for anchor in observed["position_anchors"].values()))
        # Returning a mutable snapshot cannot rewrite the persisted entry basis.
        observed["position_anchors"]["510300"]["decision"]["risk_plan"] = {"injected": "future"}
        reopened = episode.observe_episode(self.home, identity)
        self.assertNotIn("injected", reopened["position_anchors"]["510300"]["decision"]["risk_plan"])


if __name__ == "__main__":
    unittest.main()
