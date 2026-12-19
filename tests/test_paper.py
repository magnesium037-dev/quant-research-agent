import json
import tempfile
import unittest
from copy import deepcopy
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import patch

import pandas as pd

from qagent import paper


class PaperTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name)
        self.calendar = pd.bdate_range("2023-08-01", "2024-03-01")
        self.frames = {}
        for number, symbol in enumerate(paper.SYMBOLS):
            values = [10 + i * (.02 if number < 2 else -.01) for i in range(len(self.calendar))]
            self.frames[symbol] = pd.DataFrame({"Open": values, "High": [x + 1 for x in values],
                                                "Low": [x - 1 for x in values], "Close": values,
                                                "Volume": 1000.0}, index=self.calendar)
            self.frames[symbol].attrs.update(adjust="hfq", source="synthetic fixture")

    def create(self, start="2024-01-01", end="2024-01-05", frames=None, **kwargs):
        return paper.create_session(self.home, start, end, histories=self.frames if frames is None else frames,
                                    calendar=self.calendar, **kwargs)

    def test_next_day_execution_prior_close_sizing_and_fees(self):
        created = self.create()
        self.assertEqual(created["observation"]["as_of"], "2023-12-29")
        self.assertEqual(created["observation"]["program_target"]["action"], "rebalance")
        self.assertEqual(created["account"]["cash"], 100000)
        self.assertEqual(created["training_cutoff"], "2024-01-01")
        self.assertEqual(created["source"], "injected historical fixture")
        previous = self.frames[paper.SYMBOLS[0]].loc["2023-12-29", "Close"]
        result = paper.step_session(self.home, created["session_id"], "execute", "按既定正动量目标执行", ["HIST-001"])
        row = result["last_step"]
        self.assertEqual(row["execution_date"], "2024-01-01")
        self.assertEqual(result["observation"]["as_of"], "2024-01-01")
        self.assertAlmostEqual(row["target_quantities"][paper.SYMBOLS[0]], .495 * 100000 / previous)
        self.assertEqual([o["side"] for o in row["fills"]], ["buy", "buy"])
        self.assertAlmostEqual(row["fees"], sum(o["quantity"] * o["price"] * .0005 for o in row["fills"]))
        self.assertAlmostEqual(result["account"]["equity"], 100000 - row["fees"])
        self.assertGreaterEqual(result["account"]["cash"], 0)
        self.assertEqual(row["case_ids"], ["HIST-001"])
        held = paper.step_session(self.home, created["session_id"], "execute")
        self.assertEqual(held["last_step"]["outcome"], "no_rebalance")
        self.assertFalse(held["last_step"]["fills"])

    def test_only_past_bars_visible_and_future_mutation_does_not_change_target(self):
        first = self.create()
        changed = deepcopy(self.frames)
        for frame in changed.values():
            frame.loc["2024-01-03":, ["Open", "High", "Low", "Close"]] *= 7777
        second = self.create(frames=changed)
        self.assertEqual(first["observation"], second["observation"])
        self.assertNotIn("2024-01-03", json.dumps(first, ensure_ascii=False))
        self.assertNotIn("prices", first)
        self.assertNotIn("snapshot", first)
        a = paper.step_session(self.home, first["session_id"], "execute")
        b = paper.step_session(self.home, second["session_id"], "execute")
        self.assertEqual(a["account"], b["account"])
        self.assertEqual(a["last_step"], b["last_step"])
        self.assertNotIn("2024-01-03", json.dumps(paper.get_trajectory(self.home, first["session_id"])))
        self.assertTrue(all(row["date"] <= a["observation"]["as_of"] for row in a["observation"]["bars"]))

    def test_gap_partial_fill_never_borrows_cash(self):
        frames = deepcopy(self.frames)
        for frame in frames.values():
            frame.loc["2024-01-01", ["Open", "High", "Low", "Close"]] *= 20
        session = self.create(frames=frames)
        result = paper.step_session(self.home, session["session_id"], "execute")
        self.assertTrue(result["last_step"]["partial_or_unfilled"])
        self.assertGreaterEqual(result["account"]["cash"], 0)
        self.assertTrue(all(q >= 0 for q in result["account"]["positions"].values()))
        self.assertAlmostEqual(result["account"]["equity"], 100000 / 1.0005, places=7)
        self.assertLess(sum(result["account"]["positions"].values()), sum(result["last_step"]["target_quantities"].values()))

    def test_sell_before_buy_same_equity_denominator(self):
        frames = deepcopy(self.frames)
        # The second weekly signal switches to different symbols in synthetic data.
        for symbol in paper.SYMBOLS[:2]:
            frames[symbol].loc["2024-01-05", ["Open", "High", "Low", "Close"]] = [1, 2, .5, 1]
        for symbol in paper.SYMBOLS[2:4]:
            frames[symbol].loc["2024-01-05", ["Open", "High", "Low", "Close"]] = [40, 41, 39, 40]
        session = self.create(end="2024-01-08", frames=frames)
        paper.step_session(self.home, session["session_id"], "execute")
        for _ in range(4):
            paper.step_session(self.home, session["session_id"], "hold")
        before = paper.status_session(self.home, session["session_id"])
        result = paper.step_session(self.home, session["session_id"], "execute")
        sides = [o["side"] for o in result["last_step"]["fills"]]
        self.assertEqual(sides, ["sell", "sell", "buy", "buy"])
        self.assertAlmostEqual(result["last_step"]["target_quantities"][paper.SYMBOLS[2]],
                               .495 * before["account"]["equity"] / 40)
        self.assertGreaterEqual(result["account"]["cash"], 0)
        self.assertTrue(all(q >= 0 for q in result["account"]["positions"].values()))
        self.assertLess(result["account"]["fees"], before["account"]["fees"] + before["account"]["equity"])

    def test_short_week_and_negative_momentum_are_not_filled_with_signals(self):
        calendar = self.calendar.difference(pd.DatetimeIndex(["2023-12-29"]))
        frames = {symbol: frame.loc[calendar].copy() for symbol, frame in self.frames.items()}
        for frame in frames.values():
            values = [100 - i * .1 for i in range(len(frame))]
            for column in ("Open", "Close"):
                frame[column] = values
            frame["High"], frame["Low"] = frame.Close + 1, frame.Close - 1
        session = paper.create_session(self.home, "2024-01-01", "2024-01-01", histories=frames, calendar=calendar)
        self.assertEqual(session["observation"]["program_target"]["signal_date"], "2023-12-28")
        self.assertEqual(sum(session["observation"]["program_target"]["target_weights"].values()), 0)
        result = paper.step_session(self.home, session["session_id"], "execute")
        self.assertEqual(result["last_step"]["outcome"], "executed")
        self.assertEqual(result["last_step"]["fills"], [])
        self.assertEqual(result["account"]["cash"], 100000)

    def test_two_concurrent_calls_serialize_and_advance_exactly_twice(self):
        session = self.create()
        with ThreadPoolExecutor(max_workers=2) as pool:
            futures = [pool.submit(paper.step_session, self.home, session["session_id"], "hold") for _ in range(2)]
            counts = [future.result()["completed_steps"] for future in futures]
        self.assertEqual(sorted(counts), [1, 2])
        result = paper.status_session(self.home, session["session_id"])
        self.assertEqual(result["completed_steps"], 2)
        self.assertEqual(result["attempt_count"], 2)

    def test_hold_reject_restart_and_completion_are_audited(self):
        session = self.create(end="2024-01-02")
        rejected = paper.step_session(self.home, session["session_id"], {"weights": {"510300": 1}})
        self.assertEqual(rejected["completed_steps"], 0)
        self.assertEqual(rejected["last_step"]["outcome"], "rejected")
        self.assertNotIn("weights", rejected["last_step"]["action"])
        for _ in range(2):
            result = paper.step_session(self.home, session["session_id"], "hold", "等待")
        self.assertEqual(result["status"], "completed")
        self.assertEqual(result["account"]["cash"], 100000)
        self.assertEqual(paper.status_session(self.home, session["session_id"]), result)
        completed = paper.step_session(self.home, session["session_id"], "execute")
        self.assertEqual(completed["last_step"]["outcome"], "rejected_completed")
        self.assertFalse(completed["last_step"]["advanced"])
        self.assertEqual(completed["completed_steps"], 2)
        self.assertEqual(completed["account"], result["account"])
        self.assertEqual(len(paper.get_trajectory(self.home, session["session_id"], limit=150)["items"]), 4)
        self.assertEqual(paper.list_sessions(self.home)[0]["status"], "completed")
        self.assertEqual(list((self.home / "paper").glob("*.tmp")), [])

    def test_failed_step_discards_candidate_and_hides_future_exception(self):
        session = self.create()
        with patch("qagent.paper._execute", side_effect=RuntimeError("Future price FUTURE_SECRET_4872 on 2024-01-05")):
            result = paper.step_session(self.home, session["session_id"], "execute")
        self.assertEqual(result["completed_steps"], 0)
        self.assertEqual(result["last_step"]["outcome"], "failed")
        self.assertEqual(result["account"], session["account"])
        self.assertNotIn("FUTURE_SECRET_4872", json.dumps(result))
        self.assertNotIn("2024-01-05", json.dumps(result))
        self.assertNotIn("revealed_bars", result["last_step"])
        self.assertEqual(len(paper.get_trajectory(self.home, session["session_id"])["items"]), 1)

    def test_missing_warmup_calendar_prices_and_adjustment_block_creation(self):
        frames = deepcopy(self.frames)
        frames[paper.SYMBOLS[0]] = frames[paper.SYMBOLS[0]].drop(pd.Timestamp("2023-12-29"))
        with self.assertRaisesRegex(ValueError, "history unavailable"):
            self.create(frames=frames)
        frames = deepcopy(self.frames)
        frames[paper.SYMBOLS[0]].attrs["adjust"] = "qfq"
        with self.assertRaisesRegex(ValueError, "history unavailable"):
            self.create(frames=frames)
        with self.assertRaisesRegex(ValueError, "warmup"):
            paper.create_session(self.home, "2023-08-02", "2023-08-04", histories=self.frames, calendar=self.calendar)
        with self.assertRaisesRegex(ValueError, "calendar"):
            paper.create_session(self.home, "2024-01-01", "2024-03-01", histories=self.frames, calendar=self.calendar)
        self.assertEqual(paper.list_sessions(self.home), [])

    def test_provider_path_hfq_and_safe_error_with_today_exclusion(self):
        calls = []
        def history(symbol, start, end, adjust):
            calls.append((symbol, start, end, adjust))
            return self.frames[symbol].loc[start:end]
        with patch("qagent.paper.get_calendar", return_value=self.calendar), patch("qagent.paper.get_history", side_effect=history), patch("qagent.paper._today", return_value=pd.Timestamp("2024-01-03").date()):
            result = paper.create_session(self.home, "2024-01-01", "2024-01-05")
        self.assertEqual(result["planned_steps"], 2)
        self.assertEqual(len(calls), 10)
        self.assertTrue(all(call[2:] == ("2024-01-02", "hfq") for call in calls))
        self.assertIn("AKShare", result["source"])
        with patch("qagent.paper.get_calendar", return_value=self.calendar), patch("qagent.paper.get_history", side_effect=RuntimeError("Future 999999")):
            with self.assertRaises(ValueError) as caught:
                paper.create_session(self.home, "2024-01-01", "2024-01-05")
        self.assertNotIn("999999", str(caught.exception))

    def test_validation_path_bounds_and_snapshot_integrity(self):
        for ident in ("../escape", "x" * 32, "A" * 32, "", None):
            with self.subTest(ident=ident), self.assertRaisesRegex(ValueError, "ID"):
                paper.status_session(self.home, ident)
        for value in (-1, 0, float("inf"), float("nan"), True, 1_000_000_001):
            with self.subTest(cash=value), self.assertRaises(ValueError):
                self.create(initial_cash=value)
        session = self.create()
        for summary, ids in (("x" * 601, None), ("ok", ["../bad"]), ("ok", ["a"] * 11)):
            result = paper.step_session(self.home, session["session_id"], "execute", summary, ids)
            self.assertEqual(result["last_step"]["outcome"], "rejected")
            self.assertEqual(result["completed_steps"], 0)
        path = self.home / "paper" / (session["session_id"] + ".json")
        data = json.loads(path.read_text(encoding="utf-8"))
        data["snapshot"]["prices"][paper.SYMBOLS[0]][-1][0] = 999999
        path.write_text(json.dumps(data), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "unavailable or invalid") as caught:
            paper.status_session(self.home, session["session_id"])
        self.assertNotIn("999999", str(caught.exception))


if __name__ == "__main__":
    unittest.main()
