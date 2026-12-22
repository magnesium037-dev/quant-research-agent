import contextlib
import io
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from qagent.cli import main


class PaperCliTests(unittest.TestCase):
    def test_explicit_history_source_and_no_model_required_for_create(self):
        with tempfile.TemporaryDirectory() as home, patch.dict(os.environ, {"QAGENT_HOME": home}), \
                patch("qagent.paper.create_session", return_value={"status": "active"}) as create, \
                contextlib.redirect_stdout(io.StringIO()):
            result = main(["paper", "create", "--start", "2025-01-02", "--end", "2025-12-31", "--source", "tencent"])
        self.assertEqual(result, 0)
        self.assertEqual(create.call_args.kwargs["history_source"], "tencent")

    def test_list_and_export_actual_item_count(self):
        session_id = "a" * 32
        with tempfile.TemporaryDirectory() as home, patch.dict(os.environ, {"QAGENT_HOME": home}):
            with patch("qagent.paper.list_sessions", return_value=[]), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(main(["paper", "list"]), 0)
            output = io.StringIO()
            rows = {"session_id": session_id, "items": [{"step": 1}, {"step": 2}], "as_of": "2025-01-03"}
            with patch("qagent.paper.get_trajectory", return_value=rows), contextlib.redirect_stdout(output):
                self.assertEqual(main(["paper", "export", session_id]), 0)
            result = json.loads(output.getvalue())
            self.assertEqual(result["exported_steps"], 2)
            # Windows tempfile may use an 8.3 short path while the exporter reports the
            # resolved long path; compare resolved parents on both sides.
            self.assertEqual(
                Path(result["path"]).resolve().parent,
                (Path(home) / "paper" / "exports").resolve(),
            )
            self.assertEqual(json.loads(Path(result["path"]).read_text(encoding="utf-8")), rows)

    def test_partial_agent_batch_returns_nonzero(self):
        with tempfile.TemporaryDirectory() as home, patch.dict(os.environ, {"QAGENT_HOME": home}), \
                patch("qagent.paper_runner.run_session", return_value={"status": "partial", "generated_steps": 0}) as run, \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(main(["paper", "run", "a" * 32, "--steps", "150"]), 1)
        self.assertEqual(run.call_args.kwargs["steps"], 150)

    def test_failed_creation_remains_in_run_history(self):
        from qagent.store import Store
        with tempfile.TemporaryDirectory() as home, patch.dict(os.environ, {"QAGENT_HOME": home}), \
                patch("qagent.paper.create_session", side_effect=ValueError("history unavailable")), \
                contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(main(["paper", "create", "--start", "2025-01-02", "--end", "2025-12-31"]), 1)
            with contextlib.closing(Store(Path(home))) as store:
                rows = store.list_runs()
                self.assertEqual(len(rows), 1)
                self.assertEqual(rows[0]["kind"], "paper_create")
                self.assertEqual(rows[0]["status"], "failed")
                self.assertEqual(store.get_run(rows[0]["id"])["result"]["error"], "ValueError")
