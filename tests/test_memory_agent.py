import json
import os
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

from qagent import agent
from qagent.store import Store
from test_agent import FakeClient, message


class WorkingMemoryAgentTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.store = Store(Path(self.temp.name))

    def tearDown(self):
        self.store.close()
        self.temp.cleanup()

    def run_turn(self, responses, question="继续这个任务", **kwargs):
        client = FakeClient(responses)
        result = agent.run_research(question, self.store, client, "fake", **kwargs)
        return result, client

    def long_history(self):
        return [{"run_id": "old-goal", "question": "早期约束：仅处理用户授权的材料", "answer": "早期结论" + "甲" * 7000},
                {"run_id": "new-turn", "question": "最近一步", "answer": "最近回答" + "乙" * 7000}]

    def test_semantic_compression_keeps_current_question_and_restores_state(self):
        result, client = self.run_turn([
            message(text=json.dumps({"summary": "old-goal：用户限定仅处理授权材料，早期结论待验证"})),
            message([("update_working_state", {"goal": "核对授权材料", "constraints": ["仅授权材料"],
                                               "open_questions": ["来源是否完整"], "next_steps": ["补齐来源"]})]),
            message(text="先补齐材料的来源。")], question="这是本轮原样问题：如何继续？", previous=self.long_history())
        self.assertEqual(result["usage"]["model_calls"], 3)
        self.assertEqual(result["status"], "completed")
        self.assertNotIn("tools", client.requests[0])
        self.assertNotIn("这是本轮原样问题", json.dumps(client.requests[0], ensure_ascii=False))
        self.assertIn("这是本轮原样问题：如何继续？", client.requests[1]["messages"][1]["content"])
        self.assertIn("old-goal", result["context"]["summary"]["text"])
        self.assertEqual(result["context"]["summary_method"], "model")
        self.assertLessEqual(result["context"]["previous_characters"], 12000)
        self.assertEqual(self.store.memory_list(), [])
        self.assertEqual(result["sources"], {})
        self.store.close()
        self.store = Store(Path(self.temp.name))
        resumed, next_client = self.run_turn([message(text="继续补齐来源。")], parent_run_id=result["run_id"],
                                           previous={"answer": "不应重复注入的陈旧副本"})
        self.assertEqual(resumed["working_memory"]["session_id"], result["working_memory"]["session_id"])
        content = next_client.requests[0]["messages"][1]["content"]
        self.assertIn("仅授权材料", content)
        self.assertNotIn("陈旧副本", content)
        for key in ("json", "text"):
            self.assertTrue(Path(resumed["memory_exports"][key]).is_file())

    def test_state_updates_repeat_and_clear_without_approving_memory(self):
        result, _ = self.run_turn([
            message([("update_working_state", {"constraints": ["A"]}),
                     ("update_working_state", {"constraints": ["B"]}),
                     ("update_working_state", {"constraints": ["A"]})]),
            message(text="已更新任务笔记。")])
        self.assertEqual(result["working_memory"]["state"]["constraints"], ["A"])
        cleared, _ = self.run_turn([message([("update_working_state", {"goal": "", "constraints": []})]),
                                   message(text="已清除。")], parent_run_id=result["run_id"])
        self.assertEqual(cleared["working_memory"]["state"]["goal"], "")
        self.assertEqual(cleared["working_memory"]["state"]["constraints"], [])
        self.assertEqual(self.store.memory_list("pending"), [])
        self.assertEqual(self.store.memory_list(), [])
        branch, _ = self.run_turn([message(text="父分支未变化。")], parent_run_id=result["run_id"])
        self.assertEqual(branch["working_memory"]["state"]["constraints"], ["A"])
        fresh, _ = self.run_turn([message(text="新任务。")], question="新会话目标")
        self.assertEqual(fresh["working_memory"]["state"]["constraints"], [])
        self.assertEqual(fresh["working_memory"]["session_id"], fresh["run_id"])

    def test_invalid_compression_is_explicit_fallback_and_budgeted(self):
        truncated = message(text='{"summary":"不能使用被截断的摘要"}')
        truncated.choices[0].finish_reason = "length"
        invalid = [message(text="非JSON"), message(text=json.dumps({"summary": "x" * 4001})),
                   message([("memory_approve", {"id": "anything"})]), truncated, TimeoutError()]
        for bad in invalid:
            with self.subTest(type=type(bad).__name__):
                result, _ = self.run_turn([bad, message(text="可以继续。")], previous=self.long_history())
                self.assertEqual(result["usage"]["model_calls"], 2)
                self.assertEqual(result["context"]["summary_method"], "extractive")
                self.assertTrue(result["context"]["memory_warnings"])
                self.assertEqual(result["status"], "completed")
        with patch.object(agent, "MAX_MODEL_CALLS", 2):
            result, _ = self.run_turn([message(text='{"summary":"早期约束"}'),
                                      message([("update_working_state", {"completed": ["已核对材料"]})])],
                                     previous=self.long_history())
        self.assertEqual(result["usage"]["model_calls"], 2)
        self.assertEqual(result["status"], "partial")

    def test_recursive_model_summary_and_cancel_after_summary_request(self):
        first, _ = self.run_turn([message(text='{"summary":"最早任务锚点"}'), message(text="长回答" + "丙" * 9000)],
                                 previous=self.long_history())
        second, client = self.run_turn([message(text='{"summary":"最早任务锚点；最近一步已完成"}'),
                                       message(text="下一步核对。")], parent_run_id=first["run_id"])
        inputs = json.loads(client.requests[0]["messages"][1]["content"])
        self.assertEqual(inputs["old_summary"], "最早任务锚点")
        self.assertEqual(inputs["old_turns"][0]["run_id"], "new-turn")
        self.assertGreater(second["working_memory"]["summary"]["compacted_turns"],
                           first["working_memory"]["summary"]["compacted_turns"])
        cancelled = threading.Event()
        class CancelClient(FakeClient):
            def create(self, **kwargs):
                response = super().create(**kwargs)
                cancelled.set()
                return response
        cancel_client = CancelClient([message(text='{"summary":"收到后取消，不能使用此摘要"}')])
        result = agent.run_research("当前问题", self.store, cancel_client, "fake", previous=self.long_history(),
                                    cancel_event=cancelled)
        self.assertEqual(result["status"], "cancelled")
        self.assertEqual(result["usage"]["model_calls"], 1)
        self.assertEqual(result["working_memory"]["summary"]["method"], "extractive")
        with patch.object(agent, "client_from_env", side_effect=ValueError("缺少配置")):
            unstarted = agent.run_research("继续任务", self.store, model="fake", previous=self.long_history())
        self.assertEqual(unstarted["usage"]["model_calls"], 0)
        self.assertEqual(unstarted["working_memory"]["summary"]["method"], "extractive")
        self.assertIn("old-goal", unstarted["working_memory"]["summary"]["text"])
        self.assertIn("old-goal", result["working_memory"]["summary"]["text"])
        self.assertNotIn("收到后取消，不能使用此摘要", result["working_memory"]["summary"]["text"])

    def test_cancel_and_export_failure_preserve_canonical_state(self):
        cancelled = threading.Event()
        cancelled.set()
        result, client = self.run_turn([], previous=self.long_history(), cancel_event=cancelled)
        self.assertEqual(result["status"], "cancelled")
        self.assertEqual(result["working_memory"]["run_status"], "cancelled")
        self.assertEqual(client.requests, [])
        self.assertEqual(result["usage"]["model_calls"], 0)
        self.assertEqual(result["working_memory"]["summary"]["method"], "extractive")
        with patch.object(agent, "export_memory", side_effect=OSError("private detail")):
            saved, _ = self.run_turn([message(text="已保留记录。")])
        stored = self.store.get_run(saved["run_id"])["result"]
        self.assertTrue(any("导出失败" in w for w in stored["working_memory"]["warnings"]))
        self.assertNotIn("private detail", json.dumps(stored))
        from qagent.memory import export_memory
        self.assertTrue(Path(export_memory(self.store, saved["run_id"])["json"]).is_file())

    def test_remote_scope_excludes_local_memory_files_and_history(self):
        self.store.memory_add("LOCAL_MEMORY_SECRET")
        local, _ = self.run_turn([message(text="本地记录。")])
        first, first_client = self.run_turn([message(text="远程任务。")], local_context=False,
                                           allowed_files=["LOCAL_PATH_SECRET"], previous={"answer": "LOCAL_HISTORY_SECRET"})
        sent = json.dumps(first_client.requests)
        for secret in ("LOCAL_MEMORY_SECRET", "LOCAL_PATH_SECRET", "LOCAL_HISTORY_SECRET"):
            self.assertNotIn(secret, sent)
        self.assertNotIn("propose_memory", first["context"]["tools"])
        second, _ = self.run_turn([
            message([("get_run", {"id": local["run_id"]}), ("list_runs", {}),
                     ("propose_memory", {"text": "不应创建"})]), message(text="继续远程任务。")],
            parent_run_id=first["run_id"], local_context=False)
        events = self.store.get_run(second["run_id"])["events"]
        self.assertIn("error", events[0]["payload"]["result"])
        self.assertEqual([r["id"] for r in events[1]["payload"]["result"]], [first["run_id"]])
        self.assertEqual(self.store.memory_list("pending"), [])
        migrated, _ = self.run_turn([message(text="隔离后重启。")], parent_run_id=local["run_id"], local_context=False)
        self.assertIsNone(migrated["parent_run_id"])
        self.assertTrue(migrated["working_memory"]["warnings"])
        with patch("qagent.planning.review_plan") as review:
            with self.assertRaises(ValueError):
                agent.dispatch("review_plan", {"run_id": local["run_id"]}, self.store, second["run_id"], [],
                               recall_ids={first["run_id"]})
        review.assert_not_called()

    def test_state_limits_and_credential_redaction(self):
        with patch.dict(os.environ, {"LLM_API_KEY": "memory-test-key", "FEISHU_APP_SECRET": "channel-test-secret"}):
            result, _ = self.run_turn([
                message([("update_working_state", {"constraints": ["memory-test-key channel-test-secret"]}),
                         ("update_working_state", {"approved": "true"}),
                         ("update_working_state", {"decisions": ["x"] * 9})]), message(text="已保存。")])
        data = Path(result["memory_exports"]["json"]).read_text(encoding="utf-8")
        self.assertNotIn("memory-test-key", data)
        self.assertNotIn("channel-test-secret", data)
        self.assertEqual(result["working_memory"]["state"]["decisions"], [])
        self.assertEqual(result["status"], "partial")


if __name__ == "__main__":
    unittest.main()
