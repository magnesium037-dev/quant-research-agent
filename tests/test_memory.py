import copy
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from qagent import memory
from qagent.store import Store


class Records:
    def __init__(self, rows):
        self.rows = rows

    def get_run(self, run_id):
        return copy.deepcopy(self.rows[run_id])


def row(run_id, parent=None, text="回答", snapshot=None):
    result = {"report": text, "parent_run_id": parent}
    if snapshot is not None:
        result["working_memory"] = snapshot
    return {"id": run_id, "question": "问题" + run_id, "status": "completed", "result": result}


class MemoryTests(unittest.TestCase):
    def test_short_previous_and_new_session(self):
        working, overflow = memory.prepare_memory(Records({}), "new", previous={"answer": "旧回答"})
        self.assertEqual(working["recent_turns"], [{"question": "", "answer": "旧回答"}])
        self.assertEqual(overflow, [])
        self.assertEqual(working["session_id"], "new")
        fresh, _ = memory.prepare_memory(Records({}), "fresh")
        self.assertEqual(fresh["summary"]["text"], "")
        self.assertEqual(fresh["state"]["decisions"], [])

    def test_overflow_preserves_whole_recent_turns_and_early_question(self):
        turns = [{"run_id": str(i), "question": "早期项目目标" if i == 0 else f"问题{i}", "answer": "甲" * 5000}
                 for i in range(4)]
        working, overflow = memory.prepare_memory(Records({}), "new", previous=turns)
        self.assertEqual(working["recent_turns"], turns[-2:])
        self.assertEqual(overflow, turns[:2])
        self.assertLessEqual(len(json.dumps(working["recent_turns"], ensure_ascii=False)), 12000)
        compact = memory.compact_input(working, overflow)
        self.assertIn("早期项目目标", json.dumps(compact, ensure_ascii=False))

    def test_oversize_turn_has_explicit_excerpt_head_tail_and_original(self):
        original = {"question": "保留问题", "answer": "开头锚点" + "中" * 30000 + "末尾锚点"}
        working, overflow = memory.prepare_memory(Records({}), "new", previous=original)
        recent = working["recent_turns"][0]
        self.assertTrue(recent["truncated"])
        self.assertEqual(recent["question"], "保留问题")
        self.assertIn("开头锚点", recent["answer"])
        self.assertIn("末尾锚点", recent["answer"])
        self.assertEqual(overflow, [original])
        self.assertTrue(working["warnings"])
        self.assertLessEqual(len(json.dumps(working["recent_turns"], ensure_ascii=False)), 12000)

    def test_control_characters_respect_serialized_budget(self):
        working, _ = memory.prepare_memory(Records({}), "new", previous={"question": "\x00" * 10000, "answer": "\n" * 30000})
        self.assertLessEqual(len(json.dumps(working["recent_turns"], ensure_ascii=False)), 12000)

    def test_parent_snapshot_restart_branch_and_ignores_unrelated_previous(self):
        original = memory.empty_memory("root")
        original["state"]["goal"] = "原始目标"
        original["state"]["decisions"] = ["使用合成数据"]
        original = memory.finalize_memory(original, "root", "第一问", "第一答", "completed")
        store = Records({"root": row("root", snapshot=original)})
        first, _ = memory.prepare_memory(store, "branch-a", "root", previous={"answer": "错误分支"})
        second, _ = memory.prepare_memory(store, "branch-b", "root")
        self.assertEqual(first["session_id"], "root")
        self.assertEqual(first["parent_run_id"], "root")
        self.assertNotIn("错误分支", str(first))
        first["state"]["decisions"].clear()
        self.assertEqual(second["state"]["decisions"], ["使用合成数据"])
        self.assertEqual(original["state"]["decisions"], ["使用合成数据"])

    def test_recursive_summary_retains_old_summary_and_tracks_provenance(self):
        working = memory.empty_memory("new")
        memory.apply_summary(working, [{"run_id": "old"}], "最早目标仍然有效")
        overflow = [{"run_id": "later", "question": "后续", "answer": "结论"}]
        compact = memory.compact_input(working, overflow)
        self.assertEqual(compact["old_summary"], "最早目标仍然有效")
        memory.apply_summary(working, overflow, "最早目标仍然有效；后续结论")
        self.assertEqual(working["summary"]["compacted_turns"], 2)
        self.assertEqual(working["summary"]["last_compacted_run_id"], "later")
        self.assertEqual(working["summary"]["method"], "model")

    def test_invalid_summary_and_extractive_fallback_are_explicit(self):
        working = memory.empty_memory("new")
        with self.assertRaises(ValueError):
            memory.apply_summary(working, [], "甲" * 4001)
        turns = [{"run_id": str(i), "question": "早期约束" if i == 0 else "后续", "answer": "答" * 3000}
                 for i in range(100)]
        fallback = memory.fallback_summary(working, turns)
        self.assertIn("摘录回退", fallback)
        self.assertIn("早期约束", fallback)
        self.assertLessEqual(len(fallback), 4000)
        memory.apply_summary(working, turns, fallback, method="extractive")
        self.assertEqual(working["summary"]["method"], "extractive")

    def test_compact_input_remains_valid_json_and_bounded(self):
        working = memory.empty_memory("new")
        working["summary"]["text"] = "最早摘要" + "旧" * 3990
        turns = [{"run_id": str(i), "question": "早期目标" if i == 0 else "\x00" * 10000,
                  "answer": "甲" * 50000} for i in range(100)]
        compact = memory.compact_input(working, turns)
        serialized = json.dumps(compact, ensure_ascii=False)
        self.assertLessEqual(len(serialized), 24000)
        self.assertTrue(json.loads(serialized)["truncated"])
        self.assertIn("最早摘要", serialized)
        self.assertIn("早期目标", serialized)
        self.assertEqual(compact["total_turns"], 100)

    def test_recursive_summary_escaped_controls_respect_input_budget(self):
        working = memory.empty_memory("new")
        working["summary"]["text"] = "摘要头" + "\x00" * 3990 + "摘要尾"
        for turns in ([{"question": "问题", "answer": "回答"}],
                      [{"run_id": str(i), "question": "问题", "answer": "\x00" * 4000} for i in range(100)]):
            with self.subTest(turns=len(turns)):
                compact = memory.compact_input(working, turns)
                serialized = json.dumps(compact, ensure_ascii=False)
                self.assertLessEqual(len(serialized), 24000)
                self.assertTrue(json.loads(serialized)["truncated"])
                self.assertIn("摘要头", compact["old_summary"])
                self.assertIn("摘要尾", compact["old_summary"])
                self.assertEqual(compact["total_turns"], len(turns))

    def test_old_parent_chain_and_cycle_missing_limits(self):
        store = Records({"a": row("a", "b"), "b": row("b")})
        working, _ = memory.prepare_memory(store, "new", "a")
        self.assertEqual([turn["run_id"] for turn in working["recent_turns"]], ["b", "a"])
        self.assertEqual(working["session_id"], "b")
        store.rows["b"]["result"]["parent_run_id"] = "a"
        working, _ = memory.prepare_memory(store, "new", "a")
        self.assertTrue(any("环路" in text for text in working["warnings"]))
        working, _ = memory.prepare_memory(store, "new", "missing")
        self.assertTrue(any("缺失" in text for text in working["warnings"]))
        many = Records({str(i): row(str(i), str(i + 1)) for i in range(101)})
        working, overflow = memory.prepare_memory(many, "new", "0")
        self.assertTrue(any("100" in text for text in working["warnings"]))
        self.assertEqual(len(working["recent_turns"]) + len(overflow), 100)

    def test_invalid_snapshot_recovers_without_using_invalid_state(self):
        snapshot = memory.empty_memory("old")
        snapshot["state"]["decisions"] = ["无效" * 301]
        working, _ = memory.prepare_memory(Records({"old": row("old", snapshot=snapshot)}), "new", "old")
        self.assertEqual(working["state"]["decisions"], [])
        self.assertEqual(working["recent_turns"][0]["answer"], "回答")
        self.assertTrue(any("格式无效" in text for text in working["warnings"]))

    def test_finalize_preserves_explicit_clear_and_full_current_report(self):
        working = memory.empty_memory("new")
        final = memory.finalize_memory(working, "new", "当前问题", "长" * 30000, "partial")
        self.assertEqual(final["state"]["goal"], "")
        self.assertEqual(final["run_status"], "partial")
        self.assertEqual(final["recent_turns"][0]["answer"], "长" * 30000)
        self.assertEqual(working["recent_turns"], [])

    def test_exports_match_canonical_restart_and_ignore_file_changes(self):
        with tempfile.TemporaryDirectory() as directory:
            store = Store(Path(directory))
            run_id = store.create_run("问题")
            working = memory.finalize_memory(memory.empty_memory(run_id), run_id, "问题", "回答", "completed")
            store.finish_run(run_id, {"working_memory": working, "report": "回答"})
            paths = memory.export_memory(store, run_id)
            store.close()
            structured = json.loads(Path(paths["json"]).read_text(encoding="utf-8"))
            text = Path(paths["text"]).read_text(encoding="utf-8")
            fenced = text.split("```json\n", 1)[1].rsplit("\n```", 1)[0]
            self.assertEqual(structured, json.loads(fenced))
            self.assertEqual(structured, working)
            Path(paths["json"]).write_text('{"state":{"goal":"手动篡改"}}', encoding="utf-8")
            store = Store(Path(directory))
            restored, _ = memory.prepare_memory(store, "next", run_id)
            self.assertNotIn("手动篡改", str(restored))
            memory.export_memory(store, run_id)
            self.assertEqual(json.loads(Path(paths["json"]).read_text(encoding="utf-8")), working)
            store.close()

    def test_export_rejects_path_ids_and_old_record(self):
        with tempfile.TemporaryDirectory() as directory:
            store = Store(Path(directory))
            for run_id in ("../escape", "a/b", "a\\b", ".", "", "a" * 101):
                with self.subTest(run_id=run_id), self.assertRaises(ValueError):
                    memory.export_memory(store, run_id)
            run_id = store.create_run("旧记录")
            store.finish_run(run_id, {"report": "历史回答"})
            with self.assertRaisesRegex(ValueError, "没有会话状态"):
                memory.export_memory(store, run_id)
            store.close()

    def test_exports_preserve_canonical_warnings_and_turn_metadata(self):
        with tempfile.TemporaryDirectory() as directory:
            store = Store(Path(directory))
            run_id = store.create_run("问题")
            working = memory.finalize_memory(memory.empty_memory(run_id), run_id, "问题", "回答", "completed")
            # New warnings may be added after prepare_memory bounded inherited history.
            working["warnings"] = [f"运行警告{i}" for i in range(25)]
            working["recent_turns"][0]["truncated"] = False
            store.finish_run(run_id, {"working_memory": working})
            paths = memory.export_memory(store, run_id)
            structured = json.loads(Path(paths["json"]).read_text(encoding="utf-8"))
            text = Path(paths["text"]).read_text(encoding="utf-8")
            fenced = text.split("```json\n", 1)[1].rsplit("\n```", 1)[0]
            self.assertEqual(structured, working)
            self.assertEqual(json.loads(fenced), working)
            self.assertEqual(store.get_run(run_id)["result"]["working_memory"], working)
            store.close()

    def test_failed_export_is_retryable_and_cleans_temporary_files(self):
        with tempfile.TemporaryDirectory() as directory:
            store = Store(Path(directory))
            run_id = store.create_run("问题")
            working = memory.empty_memory(run_id)
            store.finish_run(run_id, {"working_memory": working})
            real_replace = os.replace
            replacements = []
            def replace(source, target):
                replacements.append(target)
                if len(replacements) == 2:
                    raise OSError("synthetic write failure")
                return real_replace(source, target)
            with patch.object(memory.os, "replace", side_effect=replace), self.assertRaises(OSError):
                memory.export_memory(store, run_id)
            self.assertEqual(list((Path(directory) / "memory").glob("*.tmp")), [])
            self.assertEqual(store.get_run(run_id)["result"]["working_memory"], working)
            paths = memory.export_memory(store, run_id)
            self.assertTrue(Path(paths["text"]).is_file())
            store.close()

    def test_export_redacts_current_key(self):
        with tempfile.TemporaryDirectory() as directory:
            store = Store(Path(directory))
            run_id = store.create_run("问题")
            working = memory.empty_memory(run_id)
            working["state"]["goal"] = "test-secret-value"
            store.finish_run(run_id, {"working_memory": working})
            with patch.dict(os.environ, {"LLM_API_KEY": "test-secret-value"}):
                paths = memory.export_memory(store, run_id)
            for path in paths.values():
                text = Path(path).read_text(encoding="utf-8")
                self.assertNotIn("test-secret-value", text)
                self.assertIn("[REDACTED]", text)
            store.close()


if __name__ == "__main__":
    unittest.main()
