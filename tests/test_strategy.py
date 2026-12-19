import unittest

import pandas as pd

from qagent.strategy import rank_momentum, rotation_targets, weekly_schedule


class StrategyTests(unittest.TestCase):
    def test_ties_use_symbol_order_and_empty_slots_stay_cash(self):
        weights, ranks = rank_momentum(pd.Series({"510500": .1, "510300": .1, "159915": -.1}), 1)
        self.assertEqual([row["symbol"] for row in ranks], ["510300", "510500", "159915"])
        self.assertEqual(weights, {"510300": .99, "510500": 0, "159915": 0})
        weights, _ = rank_momentum(pd.Series({"510300": .1, "510500": 0, "159915": -.1}), 2)
        self.assertEqual(sum(weights.values()), .495)
        self.assertEqual(weights["510300"], .495)

    def test_all_nonpositive_remain_in_cash_and_nonfinite_values_fail(self):
        weights, _ = rank_momentum(pd.Series({"510300": -.1, "510500": 0}), 2)
        self.assertEqual(sum(weights.values()), 0)
        with self.assertRaises(ValueError):
            rank_momentum(pd.Series({"510300": float("nan")}), 2)

    def test_short_week_and_column_order_cannot_change_ties(self):
        calendar = pd.bdate_range("2024-01-01", "2024-01-12").difference(pd.DatetimeIndex(["2024-01-05"]))
        self.assertIn((pd.Timestamp("2024-01-04"), pd.Timestamp("2024-01-08")), weekly_schedule(calendar))
        close = pd.DataFrame({"510500": range(10, 10 + len(calendar)), "510300": range(10, 10 + len(calendar))}, index=calendar)
        targets = rotation_targets(close, calendar, 1, 1, "weekly")
        self.assertEqual(targets.loc["2024-01-08"].to_dict(), {"510500": 0, "510300": .99})
        pd.testing.assert_frame_equal(targets.sort_index(axis=1),
                                      rotation_targets(close[close.columns[::-1]], calendar, 1, 1, "weekly").sort_index(axis=1))


if __name__ == "__main__":
    unittest.main()
