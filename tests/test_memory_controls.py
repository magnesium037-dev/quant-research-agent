import contextlib
import io
import json
import os
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from qagent.cli import main, write_report
from qagent.memory import empty_memory, finalize_memory
from qagent.store import Store
from qagent.tui import Composer, DetailScreen, ResearchApp


def saved_turn(store, question="研究目标", parent=None):
    run_id = store.create_run(question)
    working = empty_memory(run_id, parent)
    working["state"]["constraints"] = ["先核对证据"]
    working["summary"] = {"text": "此前已确认任务范围", "method": "model", "compacted_turns": 3}
    working = finalize_memory(working, run_id, question, "已核验回答", "completed")
    result = {"run_id": run_id, "report": "已核验回答", "status": "completed",
              "working_memory": working, "parent_run_id": parent,
              "usage": {"model_calls": 1, "tool_calls": 0}, "context": {}}
    store.finish_run(run_id, result)
    return result


class MemoryCliControlsTests(unittest.TestCase):
    def test_state_and_export_read_the_same_canonical_snapshot(self):
        with tempfile.TemporaryDirectory() as folder:
            with closing(Store(Path(folder))) as store:
                result = saved_turn(store)
            output = io.StringIO()
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), contextlib.redirect_stdout(output):
                self.assertEqual(main(["memory", "state", result["run_id"]]), 0)
            self.assertEqual(json.loads(output.getvalue()), result["working_memory"])
            output = io.StringIO()
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), contextlib.redirect_stdout(output):
                self.assertEqual(main(["memory", "export", result["run_id"]]), 0)
            paths = json.loads(output.getvalue())
            structured = json.loads(Path(paths["json"]).read_text(encoding="utf-8"))
            text = Path(paths["text"]).read_text(encoding="utf-8")
            self.assertEqual(structured, result["working_memory"])
            self.assertIn(structured["summary"]["text"], text)
            self.assertIn(structured["state"]["constraints"][0], text)
            self.assertEqual(Path(paths["json"]).parent, Path(folder).resolve() / "memory")

    def test_legacy_state_has_clear_message(self):
        with tempfile.TemporaryDirectory() as folder:
            with closing(Store(Path(folder))) as store:
                run_id = store.create_run("旧记录")
                store.finish_run(run_id, {"report": "旧报告"})
            output = io.StringIO()
            errors = io.StringIO()
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), contextlib.redirect_stdout(output), contextlib.redirect_stderr(errors):
                self.assertEqual(main(["memory", "state", run_id]), 0)
                self.assertEqual(main(["memory", "export", run_id]), 1)
            self.assertIn("没有会话状态", output.getvalue())
            self.assertIn("没有会话状态", errors.getvalue())

    def test_plain_chat_parent_resume_and_new_are_forwarded(self):
        calls = []
        def runner(question, store, **kwargs):
            calls.append(kwargs)
            return saved_turn(store, question, kwargs.get("parent_run_id"))
        with tempfile.TemporaryDirectory() as folder:
            with closing(Store(Path(folder))) as store:
                previous = saved_turn(store)
            stream = io.StringIO()
            prompts = ["/resume " + previous["run_id"], "/state", "继续", "再继续", "/new", "/state", "新目标", "/exit"]
            with patch.dict(os.environ, {"QAGENT_HOME": folder}), patch("qagent.cli.run_research", side_effect=runner), \
                 patch("builtins.input", side_effect=prompts), contextlib.redirect_stdout(stream):
                self.assertEqual(main(["chat", "--plain"]), 0)
            self.assertEqual(calls[0]["parent_run_id"], previous["run_id"])
            self.assertIsNotNone(calls[1]["parent_run_id"])
            self.assertNotEqual(calls[1]["parent_run_id"], previous["run_id"])
            self.assertIsNone(calls[2]["parent_run_id"])
            self.assertIsNone(calls[2]["previous"])
            self.assertIn("此前已确认任务范围", stream.getvalue())
            self.assertIn("新会话尚无摘要或状态", stream.getvalue())

    def test_report_displays_export_warning(self):
        with tempfile.TemporaryDirectory() as folder:
            stream = io.StringIO()
            with contextlib.redirect_stdout(stream):
                write_report(Path(folder), {"run_id": "run-1", "report": "回答", "status": "completed",
                    "working_memory": {"warnings": ["导出失败，可从原记录重建"]}})
            self.assertIn("[记忆维护] 导出失败", stream.getvalue())


class MemoryTuiControlsTests(unittest.IsolatedAsyncioTestCase):
    async def test_state_restores_canonical_snapshot_and_new_clears_view(self):
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            with closing(Store(home)) as store:
                result = saved_turn(store)
            disabled_feishu = SimpleNamespace(enabled=False, stop=lambda: None)
            app = ResearchApp(home, feishu=disabled_feishu)
            async with app.run_test(size=(100, 34)) as pilot:
                await app.load_session(result["run_id"])
                editor = app.query_one(Composer)
                editor.load_text("/state")
                await pilot.press("enter")
                await pilot.pause()
                self.assertIsInstance(app.screen, DetailScreen)
                self.assertEqual(app.screen.value, result["working_memory"])
                await pilot.press("escape")
                await app.action_new()
                editor.load_text("/state")
                await pilot.press("enter")
                await pilot.pause()
                self.assertIsInstance(app.screen, DetailScreen)
                self.assertIn("新会话尚无摘要或状态", app.screen.value)
                self.assertIsNone(app.active)
                self.assertEqual(app.history, [])

    async def test_feishu_state_command_stays_local(self):
        sent = []
        disabled_feishu = SimpleNamespace(enabled=False, config=SimpleNamespace(app_id="test-app"),
                                         stop=lambda: None)
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            with closing(Store(home)) as store:
                request, _ = store.pairing_request("feishu", "test-app", "remote-room", "p2p", "user", "", "code")
                store.pairing_decide(request["id"], "approved")
            app = ResearchApp(home, runner=lambda *args, **kwargs: self.fail("管理命令不能调用模型"), feishu=disabled_feishu)
            async def capture(*args):
                sent.append(args)
            app.send_feishu = capture
            async with app.run_test(size=(100, 34)):
                await app.handle_feishu_message({"conversation_id": "remote-room", "text": "/state",
                    "conversation_type": "p2p", "mentioned_bot": False, "subject_id": "user", "subject_name": ""})
            self.assertEqual(len(sent), 1)
            self.assertIn("本机", sent[0][1])

    async def test_feishu_research_excludes_local_context_and_file_authorizations(self):
        seen = []
        def runner(question, store, **kwargs):
            seen.append(kwargs)
            return saved_turn(store, question, kwargs.get("parent_run_id"))
        bridge = SimpleNamespace(enabled=False, config=SimpleNamespace(app_id="test-app"), stop=lambda: None)
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            with closing(Store(home)) as store:
                request, _ = store.pairing_request("feishu", "test-app", "remote-room", "p2p", "user", "", "code")
                store.pairing_decide(request["id"], "approved")
            app = ResearchApp(home, allowed_files=[str(home / "local-private.txt")], runner=runner, feishu=bridge)
            async def capture(*args):
                pass
            app.send_feishu = capture
            async with app.run_test(size=(100, 34)) as pilot:
                await app.handle_feishu_message({"conversation_id": "remote-room", "text": "继续研究",
                    "conversation_type": "p2p", "mentioned_bot": False, "subject_id": "user", "subject_name": "",
                    "message_id": "message-1"})
                for _ in range(30):
                    await pilot.pause(.05)
                    if seen and "remote-room" not in app.feishu_busy:
                        break
                self.assertEqual(len(seen), 1)
                self.assertEqual(seen[0]["allowed_files"], [])
                self.assertIs(seen[0]["local_context"], False)
                self.assertNotIn("portfolio", seen[0])


if __name__ == "__main__":
    unittest.main()
