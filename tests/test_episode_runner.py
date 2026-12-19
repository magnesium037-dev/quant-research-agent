from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from qagent.episode_runner import run_episode


class EpisodeRunnerTests(unittest.TestCase):
    def test_saved_trade_survives_failed_explanation_and_batch_stops(self):
        active = {"status": "active"}
        result = {"run_id": "own", "status": "partial", "episode_steps": [{"last_step": {
            "step_id": "s1", "as_of": "2024-01-02", "decision": {"action": "buy"},
            "generation": {"run_id": "own"}}}]}
        with TemporaryDirectory() as folder, \
                patch("qagent.episode_runner.observe_episode", return_value=active), \
                patch("qagent.episode_runner.episode_trajectory", return_value={}), \
                patch("qagent.episode_runner.assess_episode", return_value={"countable_model_episode": False}), \
                patch("qagent.agent.run_research", return_value=result) as model:
            batch = run_episode(SimpleNamespace(home=Path(folder)), "a" * 32, stream=True)
        self.assertEqual(batch["generated_steps"], 1)
        self.assertEqual(batch["status"], "partial")
        model.assert_called_once()
        self.assertTrue(model.call_args.kwargs["stream"])

    def test_another_runs_step_is_not_counted(self):
        with TemporaryDirectory() as folder, \
                patch("qagent.episode_runner.observe_episode", return_value={"status": "active"}), \
                patch("qagent.episode_runner.episode_trajectory", return_value={}), \
                patch("qagent.episode_runner.assess_episode", return_value={}), \
                patch("qagent.agent.run_research", return_value={"run_id": "own", "status": "partial",
                    "episode_steps": [{"last_step": {"generation": {"run_id": "other"}}}]}):
            batch = run_episode(SimpleNamespace(home=Path(folder)), "a" * 32)
        self.assertEqual(batch["generated_steps"], 0)
        self.assertEqual(batch["status"], "partial")

    def test_finished_episode_gets_review_without_another_trade(self):
        with TemporaryDirectory() as folder, \
                patch("qagent.episode_runner.observe_episode", return_value={"status": "completed"}), \
                patch("qagent.episode_runner.episode_trajectory", side_effect=[{}, {"review": {"summary": "reviewed"}}]), \
                patch("qagent.episode_runner.assess_episode", return_value={}), \
                patch("qagent.agent.run_research", return_value={"run_id": "review", "status": "completed"}) as model:
            batch = run_episode(SimpleNamespace(home=Path(folder)), "a" * 32, stream=True)
        self.assertEqual(batch["generated_steps"], 0)
        self.assertEqual(batch["runs"][0]["phase"], "review")
        model.assert_called_once()
        self.assertTrue(model.call_args.kwargs["stream"])

    def test_budget_rejected_before_any_io(self):
        for steps in (True, 0, 151):
            with self.subTest(steps=steps), self.assertRaises(ValueError):
                run_episode(None, "a" * 32, steps=steps)
