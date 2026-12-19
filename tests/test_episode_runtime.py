import copy
import json
import unittest
from unittest.mock import patch

from qagent.episode_runtime import dispatch_episode, review_projection


class EpisodeReviewContextTests(unittest.TestCase):
    def test_review_retains_cited_source_facts_once_without_recursive_tools(self):
        source = {"source_id": "policy", "title": "额度公告", "available_at": "2024-09-24T00:00:00+08:00",
                  "facts": [{"id": "f1", "statement": "初始额度不等于实际流入", "locator": "第3段"}],
                  "limitations": ["未公布实际使用额度"], "content": "正文重复事实"}
        row = {"step_id": "s1", "as_of": "2024-09-25", "decision": {
            "metric_refs": ["m1"], "evidence_ids": ["policy"]},
            "metrics": {"m1": {"value": 1.2, "as_of": "2024-09-25"}, "unreferenced": 99},
            "evidence": [source, {"source_id": "not-cited", "facts": ["不应进入复盘"]}],
            "tools": [{"recursive": "raw-tool-trace"}]}
        second = copy.deepcopy(row)
        second["step_id"] = "s2"
        result = review_projection({"episode_id": "episode", "steps": [row, second]}, {
            "counterfactuals": [{"id": "cash", "metrics": {"return": 0}, "daily": ["large"]}]})
        archive = result["trajectory"]["cited_sources"]
        self.assertEqual(list(archive), ["policy"])
        self.assertEqual(archive["policy"]["facts"], source["facts"])
        self.assertEqual(archive["policy"]["limitations"], source["limitations"])
        self.assertNotIn("content", archive["policy"])
        self.assertNotIn("tools", result["trajectory"]["steps"][0])
        self.assertNotIn("unreferenced", result["trajectory"]["steps"][0]["metrics"])
        self.assertNotIn("daily", result["program_result"]["counterfactuals"][0])
        self.assertNotIn("raw-tool-trace", json.dumps(result))
        archive["policy"]["facts"][0]["statement"] = "修改返回值"
        self.assertEqual(source["facts"][0]["statement"], "初始额度不等于实际流入")

    def test_review_context_refuses_oversize_instead_of_silently_dropping_sources(self):
        row = {"step_id": "s1", "as_of": "2024-09-25", "decision": {"evidence_ids": ["source"]},
               "evidence": [{"source_id": "source", "content": "x" * 111000}]}
        with self.assertRaisesRegex(ValueError, "分段审阅"):
            review_projection({"episode_id": "episode", "steps": [row]}, {})

    def test_failed_outcome_projection_cannot_unlock_review_submission(self):
        context = {"home": ".", "episode_id": "episode", "phase": "review", "outcome_seen": False}
        row = {"step_id": "s1", "as_of": "2024-09-25", "decision": {"evidence_ids": ["source"]},
               "evidence": [{"source_id": "source", "content": "x" * 111000}]}
        with patch("qagent.episode.review_episode", return_value={}), \
             patch("qagent.episode.episode_trajectory", return_value={"episode_id": "episode", "steps": [row]}):
            with self.assertRaisesRegex(ValueError, "分段审阅"):
                dispatch_episode(context, "episode_outcome", {})
        self.assertFalse(context["outcome_seen"])
        with self.assertRaisesRegex(ValueError, "先在回放结束后读取"):
            dispatch_episode(context, "episode_submit_review", {"review": {"summary": "未见结果"}})
