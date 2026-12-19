import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import patch

from qagent.paper_runner import run_session


class PaperRunnerTests(unittest.TestCase):
    def test_stops_when_model_does_not_advance_and_never_fabricates_steps(self):
        state = {"status": "active", "observation": {"as_of": "2024-01-01"}}
        with tempfile.TemporaryDirectory() as home, patch("qagent.paper_runner.status_session", return_value=state), \
                patch("qagent.agent.run_research", return_value={"run_id": "r1", "status": "completed"}) as agent:
            result = run_session(SimpleNamespace(home=home), "s1", steps=150)
        self.assertEqual(result["generated_steps"], 0)
        self.assertEqual(result["status"], "partial")
        self.assertEqual(agent.call_count, 1)
        self.assertEqual(agent.call_args.kwargs["paper_session_id"], "s1")

    def test_saved_step_is_counted_but_incomplete_report_stops_without_retry(self):
        before = {"status": "active", "observation": {"as_of": "2024-01-01"}}
        after = {"status": "active", "observation": {"as_of": "2024-01-02"}}
        with tempfile.TemporaryDirectory() as home, \
                patch("qagent.paper_runner.status_session", side_effect=[before, after, after]), \
                patch("qagent.agent.run_research", return_value={"run_id": "r1", "status": "partial"}) as agent:
            result = run_session(SimpleNamespace(home=home), "s1", steps=150)
        self.assertEqual(result["generated_steps"], 1)
        self.assertEqual(result["status"], "partial")
        self.assertEqual(agent.call_count, 1)

    def test_completed_account_never_calls_model(self):
        state = {"status": "completed", "observation": {"as_of": "2024-01-01"}}
        with tempfile.TemporaryDirectory() as home, patch("qagent.paper_runner.status_session", return_value=state), \
                patch("qagent.agent.run_research") as agent:
            result = run_session(SimpleNamespace(home=home), "s1", steps=2)
        self.assertEqual(result["generated_steps"], 0)
        agent.assert_not_called()

    def test_another_runs_advance_is_not_counted_as_this_models_decision(self):
        before = {"status": "active", "observation": {"as_of": "2024-01-01"}}
        after = {"status": "active", "observation": {"as_of": "2024-01-02"},
                 "last_step": {"advanced": True, "generation": {"entrypoint": "agent", "run_id": "other"}}}
        with tempfile.TemporaryDirectory() as home, \
                patch("qagent.paper_runner.status_session", side_effect=[before, after, after]), \
                patch("qagent.agent.run_research", return_value={"run_id": "this", "status": "partial"}):
            result = run_session(SimpleNamespace(home=home), "s1", steps=1)
        self.assertEqual(result["generated_steps"], 0)
        self.assertEqual(result["status"], "partial")

    def test_invalid_budget_rejected_before_io(self):
        for steps in (0, 151, True, 1.5):
            with self.subTest(steps=steps), self.assertRaises(ValueError):
                run_session(None, "s1", steps=steps)
