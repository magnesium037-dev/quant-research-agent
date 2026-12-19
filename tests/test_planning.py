import copy
import json
import tempfile
import unittest
from datetime import datetime, timedelta
from pathlib import Path
from unittest.mock import patch

from qagent import planning
from qagent.store import Store

NOW = datetime(2026, 9, 21, 10, 0, tzinfo=planning.MARKET_TZ)


def allocation(**changes):
    value = {"strategy_id": "etf_momentum_60_2_weekly", "strategy_version": 1, "universe_version": 1,
        "price_basis": "hfq", "status": "success", "signal_date": "2026-09-18", "execution_date": "2026-09-21",
        "next_execution_date": "2026-09-28", "action": "rebalance", "snapshot_id": "fixture",
        "target_weights": {"510300": .495, "510500": .495, "518880": 0}, "cash_weight": .01,
        "source": "synthetic daily bars", "data": [{"symbol": "510300", "rank": 1}, {"symbol": "510500", "rank": 2}], "warnings": []}
    value.update(changes)
    return value


def portfolio(cash=10000, positions=None, **changes):
    return dict({"cash": cash, "positions": positions or [], "as_of": NOW.isoformat()}, **changes)


def quotes(stamp=NOW, **prices):
    prices = prices or {"510300": 10, "510500": 10, "518880": 10}
    return {"source": "synthetic raw quotes", "fetched_at": stamp.isoformat(), "data": [
        {"symbol": s, "latest_price": p, "quote_time": stamp.isoformat()} for s, p in prices.items()]}


class PlanningTests(unittest.TestCase):
    def test_no_portfolio_still_gives_allocation_and_stable_content(self):
        source = allocation()
        original = copy.deepcopy(source)
        plan = planning.build_plan(source, now=NOW)
        self.assertEqual(plan["status"], "allocation_ready")
        self.assertEqual(plan["target_weights"]["510300"], .495)
        self.assertEqual(plan["orders"], [])
        self.assertEqual(plan, planning.build_plan(source, now=NOW))
        self.assertEqual(source, original)
        self.assertIn("49.5%", planning.render_plan(plan))

    def test_integer_buys_fees_cash_and_expiry_from_quote_time(self):
        plan = planning.build_plan(allocation(), portfolio(), quotes(NOW - timedelta(minutes=4)), NOW)
        self.assertEqual([o["quantity"] for o in plan["orders"]], [400, 400])
        self.assertTrue(all(o["quantity"] % 100 == 0 for o in plan["orders"]))
        self.assertEqual(plan["estimated_cash_after"], 1990)
        self.assertEqual(plan["estimated_fees"], 10)
        self.assertEqual(plan["valid_until"], (NOW + timedelta(minutes=1)).isoformat())
        self.assertEqual(plan["execution_status"], "not_executed")

    def test_sales_precede_conditional_buys_and_do_not_invent_fills(self):
        held = [{"symbol": "518880", "quantity": 500, "available_quantity": 500}]
        plan = planning.build_plan(allocation(), portfolio(0, held), quotes(), NOW)
        self.assertEqual(plan["orders"][0]["side"], "sell")
        self.assertEqual(plan["orders"][0]["quantity"], 500)
        self.assertTrue(all(o["depends_on_sales"] == ["518880"] for o in plan["orders"][1:]))
        self.assertGreaterEqual(plan["estimated_cash_after"], 0)
        self.assertEqual(plan["portfolio"]["positions"][0]["quantity"], 500)

    def test_sellability_and_small_cash_block_buys_without_negative_cash(self):
        held = [{"symbol": "518880", "quantity": 500, "available_quantity": 50}]
        plan = planning.build_plan(allocation(), portfolio(0, held), quotes(), NOW)
        self.assertEqual(plan["orders"], [])
        self.assertEqual(plan["estimated_cash_after"], 0)
        self.assertTrue(any("可卖量" in w for w in plan["warnings"]))

    def test_odd_lot_full_sale_and_minimum_commission(self):
        held = [{"symbol": "518880", "quantity": 155, "available_quantity": 155}]
        plan = planning.build_plan(allocation(), portfolio(0, held), quotes(), NOW)
        self.assertEqual(plan["orders"][0]["quantity"], 155)
        self.assertEqual(plan["orders"][0]["estimated_fee"], 5)
        self.assertTrue(all(o["quantity"] % 100 == 0 for o in plan["orders"] if o["side"] == "buy"))

    def test_outside_pool_is_not_sold_or_counted_as_strategy_equity(self):
        held = [{"symbol": "600000", "quantity": 90000, "available_quantity": 90000}]
        plan = planning.build_plan(allocation(), portfolio(10000, held), quotes(), NOW)
        self.assertEqual(plan["equity"], 10000)
        self.assertEqual(plan["unmanaged_positions"], held)
        self.assertNotIn("600000", [o["symbol"] for o in plan["orders"]])

    def test_weekday_wait_does_not_trade_or_fetch_quotes(self):
        with patch("qagent.data.get_quotes", side_effect=AssertionError("no network")):
            plan = planning.plan_rebalance(portfolio(), allocation(action="wait"), NOW + timedelta(days=1))
        self.assertEqual(plan["action"], "wait")
        self.assertEqual(plan["orders"], [])

    def test_close_expiration_applies_even_without_portfolio(self):
        plan = planning.build_plan(allocation(), now=NOW.replace(hour=15))
        self.assertEqual(plan["status"], "expired")
        self.assertEqual(plan["action"], "wait")

    def test_incomplete_pool_is_not_a_cash_signal(self):
        plan = planning.build_plan(allocation(status="data_blocked", target_weights={}, cash_weight=None), now=NOW)
        self.assertEqual(plan["action"], "data_blocked")
        self.assertEqual(plan["target_weights"], {})

    def test_missing_stale_future_invalid_quote_blocks_quantities(self):
        cases = [quotes(NOW - timedelta(minutes=6)), quotes(NOW + timedelta(minutes=2)),
                 quotes(**{"510300": None}), {"data": []}]
        for q in cases:
            with self.subTest(q=q):
                plan = planning.build_plan(allocation(), portfolio(), q, NOW)
                self.assertEqual(plan["status"], "quotes_blocked")
                self.assertEqual(plan["orders"], [])
                self.assertTrue(plan["target_weights"])

    def test_old_portfolio_is_not_reused_as_current(self):
        p = portfolio()
        p["as_of"] = (NOW - timedelta(days=1)).isoformat()
        plan = planning.build_plan(allocation(), p, quotes(), NOW)
        self.assertEqual(plan["status"], "needs_input")
        self.assertEqual(plan["orders"], [])

    def test_portfolio_validation_rejects_guessed_or_bad_fields(self):
        cases = [{"cash": True, "positions": []}, {"cash": float("nan"), "positions": []},
            {"cash": 1, "positions": [], "shell": "x"}, {"cash": 1, "positions": [{"symbol": "510300", "quantity": 100}]},
            {"cash": 1, "positions": [{"symbol": "510300", "quantity": 100, "available_quantity": 101}]}]
        for p in cases:
            with self.subTest(p=p), self.assertRaises(ValueError):
                planning.validate_portfolio(p)
        with self.assertRaises(ValueError):
            planning.parse_portfolio("not json")

    def test_expensive_fees_cannot_make_cash_negative(self):
        plan = planning.build_plan(allocation(), portfolio(1100, min_fee=900), quotes(), NOW)
        self.assertEqual(plan["orders"], [])
        self.assertEqual(plan["estimated_cash_after"], 1100)

    def test_signal_snapshot_is_stored_once_and_not_sent_as_context(self):
        raw = {"prices": [[1, 2, 3]], "calendar": ["2026-09-18"]}
        a = allocation(_snapshot=raw)
        with tempfile.TemporaryDirectory() as directory:
            store = Store(Path(directory))
            try:
                plan = planning.persist_plan(store, planning.plan_rebalance(allocation=a, now=NOW))
                self.assertNotIn("_snapshot", plan)
                self.assertEqual(store.get_snapshot(plan["snapshot_id"]), raw)
                self.assertEqual(plan, planning.persist_plan(store, copy.deepcopy(plan)))
            finally:
                store.close()

    def test_review_is_price_only_and_no_reference_is_not_reconstructed(self):
        with tempfile.TemporaryDirectory() as directory:
            store = Store(Path(directory))
            try:
                run = store.create_run("plan")
                plan = planning.build_plan(allocation(), portfolio(), quotes(), NOW)
                store.finish_run(run, {"action_plans": [plan]})
                later = NOW + timedelta(minutes=2)
                with patch("qagent.data.get_quotes", return_value=quotes(later, **{"510300": 11, "510500": 9})):
                    review = planning.review_plan(store, run, later)
                self.assertEqual(review["status"], "success")
                self.assertAlmostEqual(review["data"][0]["price_change"], .1)
                self.assertIn("未确认", review["note"])
                self.assertNotIn("return", review)
                run2 = store.create_run("no portfolio")
                store.finish_run(run2, {"action_plans": [planning.build_plan(allocation(), now=NOW)]})
                with patch("qagent.data.get_quotes", side_effect=AssertionError("no fetch")):
                    self.assertEqual(planning.review_plan(store, run2, later)["status"], "no_reference")
            finally:
                store.close()

    def test_review_after_close_uses_timestamped_available_prices(self):
        class Archive:
            def get_run(self, run_id):
                return {"result": {"action_plans": [planning.build_plan(allocation(), portfolio(), quotes(), NOW)]}}
        close = NOW.replace(hour=15)
        with patch("qagent.data.get_quotes", return_value=quotes(close)):
            result = planning.review_plan(Archive(), "original", NOW.replace(hour=18))
        self.assertEqual(result["status"], "success")
        self.assertTrue(all(row["quote_time"] == close.isoformat() for row in result["data"]))


if __name__ == "__main__":
    unittest.main()
