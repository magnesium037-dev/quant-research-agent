import tempfile
import unittest

from qagent.paper import create_session, get_trajectory, status_session, step_session
from scripts.check_expert_paper import synthetic_histories


class PaperProvenanceTests(unittest.TestCase):
    def test_stale_agent_decision_cannot_trade_a_later_unobserved_day(self):
        calendar, histories = synthetic_histories()
        with tempfile.TemporaryDirectory() as home:
            initial = create_session(home, "2024-01-08", "2024-01-09", histories=histories, calendar=calendar)
            session_id, observed = initial["session_id"], initial["observation"]["as_of"]
            step_session(home, session_id, "execute", "Use the observed program target", expected_as_of=observed)
            before = status_session(home, session_id)
            with self.assertRaisesRegex(ValueError, "changed after observation"):
                step_session(home, session_id, "execute", "A stale decision", expected_as_of=observed)
            after = status_session(home, session_id)
            self.assertEqual(after["completed_steps"], 1)
            self.assertEqual(after["account"], before["account"])
            self.assertEqual(get_trajectory(home, session_id)["items"][-1]["outcome"], "rejected_stale")
