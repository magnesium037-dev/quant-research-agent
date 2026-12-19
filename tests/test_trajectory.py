import unittest
from copy import deepcopy

from qagent.trajectory import assess_episode, render_episode, validate_decision


SYMBOL = "510300"
SOURCE = "PBOC-20240924"


def decision(action="buy", day="2024-09-23", weight=.2):
    return {"action": action, "symbol": SYMBOL, "target_weight": weight,
            "reasoning_summary": "政策改善流动性预期，但价格已上涨 3%，因此先用 20% 仓位观察成交量是否确认。",
            "hypothesis": "降准影响通过资金面改善传导到宽基ETF；若后续量价无法确认，减少风险暴露。",
            "evidence_ids": [SOURCE], "metric_refs": [f"metric:{SYMBOL}:{day}:return_20d"],
            "alternatives": [{"action": "buy", "reason": "有政策证据，可用小仓观察传导。"},
                             {"action": "sell", "reason": "若持仓假设被新证据证伪，应退出。"},
                             {"action": "wait", "reason": "政策落地与价格反应仍有不确定性。"}],
            "risk_plan": {"invalidation": "新增披露否定政策传导或价格量能持续背离。",
                          "exit_conditions": ["假设被证伪后下一交易时段清仓。"],
                          "review_triggers": ["下一收盘检查量价与新增官方披露。"], "max_loss_pct": 5},
            "management": {"what_changed": "本时点取得新的官方政策与行情证据。",
                           "prior_thesis_status": "new" if action == "buy" else "supported",
                           "why_action_now": "在本时点可得证据与账户风险预算下比较行动。"},
            "uncertainties": ["政策作用幅度与传导时滞未知。"]}


def portfolio(quantity, weight=0):
    return {"cash": 100 - quantity, "positions": {SYMBOL: quantity}, "actual_weights": {SYMBOL: weight}, "equity": 100}


def episode(origin="model_run"):
    steps = []
    days = ["2024-09-23", "2024-09-24", "2024-09-25", "2024-09-26"]
    for i, action in enumerate(("buy", "hold", "sell")):
        target = .2 if action == "buy" else None if action == "hold" else 0
        item = decision(action, days[i], target)
        metric = item["metric_refs"][0]
        evidence = {"id": SOURCE, "url": "https://example.org/policy", "available_at": "2024-09-23T08:00:00+08:00",
                    "title": "合成官方披露", "content_status": "full"}
        metrics = {metric: {"value": 3, "unit": "%", "as_of": days[i]}}
        before, after = (0 if i == 0 else 20), (0 if i == 2 else 20)
        steps.append({"step_id": f"D{i + 1}", "as_of": days[i], "execution_date": days[i + 1], "decision": item,
                      "portfolio_before": portfolio(before, .2 if before else 0),
                      "portfolio_after": portfolio(after, .2 if after else 0),
                      "evidence": [evidence], "metrics": metrics,
                      "tools": [{"call_id": f"T{i}", "name": "episode_research", "arguments": {"source_id": SOURCE},
                                 "status": "success", "as_of": days[i], "result": {"sources": [evidence], "metrics": metrics}}],
                      "fills": [] if i == 1 else [{"symbol": SYMBOL, "side": "buy" if i == 0 else "sell",
                                                    "quantity": 20, "price": 1, "fee": .01}],
                      "generation": {"run_id": f"RUN{i}", "model": "fake-model", "prompt_version": "1"}})
    return {"episode_id": "EP1", "sample_origin": origin,
            "opportunity": {"event": "合成政策变化", "hypothesis": "流动性改善可能影响宽基ETF。"}, "steps": steps,
            "result": {"status": "completed", "account": portfolio(0), "total_return": -1},
            "program_result": {"status": "completed", "summary": {"total_return": -1},
                               "counterfactuals": [{"id": "cash", "metrics": {"total_return": 0}}]},
            "review": {"summary": "亏损并不直接证伪宏观假设；此次价格确认不足，入场时应更重视备选等待。",
                       "thesis_outcome": "未在观察期得到充分支持。", "decision_reviews": [{"step_id": "D1", "assessment": "证据不足"}],
                       "counterfactual_analysis": [{"scenario": "cash", "interpretation": "现金避免本次损失，但放弃潜在上行。"}]}}


class DecisionContractTests(unittest.TestCase):
    def validate(self, value, account=None):
        return validate_decision(value, symbols=[SYMBOL], evidence_ids=[SOURCE],
                                 metric_refs=value["metric_refs"], portfolio=account)

    def test_public_numeric_explanation_survives_and_input_is_not_mutated(self):
        value = decision()
        value["risk_plan"]["exit_conditions"] = "政策假设被证伪后退出。"
        original = deepcopy(value)
        result = self.validate(value, portfolio(0))
        self.assertIn("3%", result["reasoning_summary"])
        self.assertIn("20%", result["reasoning_summary"])
        self.assertEqual(result["risk_plan"]["exit_conditions"], ["政策假设被证伪后退出。"])
        self.assertEqual(value, original)

    def test_model_cannot_supply_fill_cash_or_arbitrary_fields(self):
        for key in ("quantity", "price", "cash", "fills", "private_reasoning"):
            with self.subTest(key=key):
                value = decision()
                value[key] = 100
                with self.assertRaises(ValueError):
                    self.validate(value)

    def test_nonfinite_bool_and_excess_exposure_rejected(self):
        for weight in (True, float("nan"), float("inf"), -.1, .60001):
            with self.subTest(weight=weight):
                value = decision(weight=weight)
                with self.assertRaises(ValueError):
                    self.validate(value)

    def test_unseen_or_duplicate_sources_and_metrics_rejected(self):
        for key, refs in (("evidence_ids", ["NEVER-READ"]), ("evidence_ids", [SOURCE, SOURCE]),
                          ("metric_refs", ["metric:future:fake"])):
            value = decision()
            value[key] = refs
            with self.assertRaises(ValueError):
                validate_decision(value, symbols=[SYMBOL], evidence_ids=[SOURCE], metric_refs=decision()["metric_refs"])

    def test_alternative_actions_must_be_distinct_and_at_least_three(self):
        for alternatives in ([{"action": "buy", "reason": "理由"}], decision()["alternatives"] * 2):
            value = decision()
            value["alternatives"] = alternatives
            with self.assertRaises(ValueError):
                self.validate(value)

    def test_action_semantics_follow_actual_position_and_weight(self):
        for action, weight, account in (("buy", .2, portfolio(20, .2)), ("increase", .1, portfolio(20, .2)),
                                        ("reduce", .3, portfolio(20, .2)), ("sell", .1, portfolio(20, .2)),
                                        ("hold", None, portfolio(0)), ("wait", None, portfolio(20, .2))):
            with self.subTest(action=action):
                with self.assertRaises(ValueError):
                    self.validate(decision(action, weight=weight), account)
        self.assertEqual(self.validate(decision("increase", weight=.3), portfolio(20, .2))["action"], "increase")
        self.assertIsNone(self.validate(decision("hold", weight=None), portfolio(20, .2))["target_weight"])
        self.assertEqual(self.validate(decision("sell", weight=0), portfolio(20, .2))["target_weight"], 0)


class EpisodeAcceptanceTests(unittest.TestCase):
    def test_losing_model_episode_can_have_structurally_complete_lifecycle(self):
        result = assess_episode(episode())
        self.assertTrue(result["structurally_complete"], result["gaps"])
        self.assertTrue(result["countable_model_episode"])
        self.assertEqual(result["sample_kind"], "closed_trade_episode")
        self.assertEqual(result["domain_quality_review"]["status"], "pending_human")

    def test_reconstruction_and_synthetic_runs_are_not_model_samples(self):
        for origin in ("historical_reconstruction", "synthetic_test"):
            with self.subTest(origin=origin):
                value = episode(origin)
                for row in value["steps"]:
                    row["generation"] = {}
                result = assess_episode(value)
                self.assertTrue(result["structurally_complete"])
                self.assertFalse(result["countable_model_episode"])

    def test_missing_generation_does_not_count_as_recorded_model_episode(self):
        value = episode()
        value["steps"][0]["generation"] = {}
        result = assess_episode(value)
        self.assertTrue(result["lifecycle_complete"])
        self.assertFalse(result["countable_model_episode"])

    def test_profitable_decision_without_fills_is_not_closed_trade(self):
        value = episode()
        value["result"]["total_return"] = 900
        for row in value["steps"]:
            row["fills"] = []
        result = assess_episode(value)
        self.assertFalse(result["lifecycle_complete"])
        self.assertFalse(result["structurally_complete"])

    def test_entry_and_exit_without_dynamic_holding_management_incomplete(self):
        value = episode()
        del value["steps"][1]
        result = assess_episode(value)
        self.assertTrue(result["checks"]["entry_filled"])
        self.assertTrue(result["checks"]["exit_filled"])
        self.assertFalse(result["checks"]["position_managed"])
        self.assertFalse(result["countable_model_episode"])

    def test_future_sources_metrics_and_same_close_fills_fail_time_isolation(self):
        for kind in ("source", "metric", "execution", "clock"):
            with self.subTest(kind=kind):
                value = episode()
                row = value["steps"][0]
                if kind == "source":
                    row["evidence"][0]["available_at"] = "2024-09-24T10:00:00+08:00"
                elif kind == "metric":
                    next(iter(row["metrics"].values()))["as_of"] = "2024-09-24"
                elif kind == "execution":
                    row["execution_date"] = row["as_of"]
                else:
                    value["steps"][1]["as_of"] = row["as_of"]
                self.assertFalse(assess_episode(value)["checks"]["time_isolated"])

    def test_ids_alone_cannot_substitute_actual_tool_results_or_values(self):
        for kind in ("missing_tool", "missing_source", "changed_metric", "unbound_metric"):
            with self.subTest(kind=kind):
                value = episode()
                row = value["steps"][0]
                if kind == "missing_tool":
                    row["tools"] = []
                elif kind == "missing_source":
                    row["tools"][0]["result"]["sources"] = []
                elif kind == "changed_metric":
                    row["metrics"] = deepcopy(row["metrics"])
                    next(iter(row["metrics"].values()))["value"] = 999
                else:
                    row["tools"][0]["result"]["metrics"] = {"metric_refs": row["decision"]["metric_refs"]}
                self.assertFalse(assess_episode(value)["structurally_complete"])

    def test_compact_analysis_metric_binding_is_supported(self):
        value = episode()
        for row in value["steps"]:
            row["tools"][0]["result"]["metrics"] = {"return_20d": 3}
            row["tools"][0]["result"]["metric_refs"] = row["decision"]["metric_refs"]
        self.assertTrue(assess_episode(value)["structurally_complete"])

    def test_missing_review_or_counterfactual_keeps_episode_unaccepted(self):
        value = episode()
        value["review"] = None
        self.assertFalse(assess_episode(value)["structurally_complete"])
        value = episode()
        value["program_result"]["counterfactuals"] = []
        self.assertFalse(assess_episode(value)["checks"]["counterfactual_recorded"])

    def test_declined_opportunity_is_valid_but_not_a_completed_trade(self):
        value = episode()
        value["steps"] = [value["steps"][0]]
        row = value["steps"][0]
        row["decision"] = decision("wait", weight=None)
        row["fills"] = []
        row["portfolio_after"] = portfolio(0)
        result = assess_episode(value)
        self.assertEqual(result["sample_kind"], "declined_opportunity")
        self.assertTrue(result["structurally_complete"], result["gaps"])
        self.assertFalse(result["lifecycle_complete"])
        self.assertFalse(result["countable_model_episode"])

    def test_partial_sale_does_not_count_as_exit(self):
        value = episode()
        value["steps"][-1]["portfolio_after"] = portfolio(10, .1)
        result = assess_episode(value)
        self.assertFalse(result["checks"]["exit_filled"])
        self.assertEqual(result["sample_kind"], "open_trade_episode")

    def test_account_metadata_cannot_substitute_opportunity_or_hide_other_positions(self):
        value = episode()
        value["opportunity"] = {"symbols": [SYMBOL], "initial_cash": 100}
        self.assertFalse(assess_episode(value)["checks"]["opportunity_recorded"])
        value = episode()
        value["steps"][-1]["portfolio_after"]["positions"]["510500"] = 10
        self.assertFalse(assess_episode(value)["checks"]["final_position_flat"])

    def test_report_retains_numeric_rationale_tool_calls_and_separates_ex_post_data(self):
        report = render_episode(episode())
        self.assertIn("价格已上涨 3%", report)
        self.assertIn("episode_research", report)
        self.assertIn('"quantity": 20', report)
        self.assertIn("https://example.org/policy", report)
        self.assertLess(report.index("2024-09-23 · buy"), report.index("2024-09-24 · hold"))
        self.assertLess(report.index("2024-09-25 · sell"), report.index("## 事后结果"))
        self.assertIn("程序计算的反事实比较", report)
        self.assertIn("待人工审阅", report)

    def test_unknown_origin_and_malformed_steps_cannot_be_claimed_complete(self):
        self.assertFalse(assess_episode(episode("unknown"))["structurally_complete"])
        value = episode()
        value["steps"][0]["decision"]["metric_refs"] = [{"fake": "ref"}]
        self.assertFalse(assess_episode(value)["structurally_complete"])
        with self.assertRaises(ValueError):
            assess_episode({"steps": "fake"})


if __name__ == "__main__":
    unittest.main()
