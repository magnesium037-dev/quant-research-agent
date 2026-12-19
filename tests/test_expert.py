import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from qagent import expert


def study(identifier="case_old", decision="2020-01-03T00:00:00Z", published="2020-01-01"):
    return {"id": identifier, "title": "流动性压力研究", "decision_at": decision,
            "symbols": ["510300"], "historical_reconstruction": True, "study_only": True,
            "evidence": [{"source_id": "source_old", "url": "https://example.org/policy",
                          "published_at": published, "published_at_precision": "date",
                          "summary": "来源记录政策变化，交易结果未知。"}],
            "decision_summary": "先核对来源和程序信号，再选择等待。",
            "alternatives": ["等待", "按程序目标执行"], "counterevidence": ["流动性可能改善"],
            "risk_checks": ["报价缺失会阻断计算"], "invalidation": ["出现相反原始证据"],
            "outcome": {"result": "SECRET_FUTURE_OUTCOME", "return": 888.0},
            "provenance": {"pit_archive_verified": False, "hidden": "SECRET_PROVENANCE"}}


def library(cases=None):
    return {"schema_version": 1, "source_records": [{"id": "source_old",
        "url": "https://example.org/policy", "title": "原始政策", "publisher": "合成来源",
        "published_at": "2020-01-01", "published_at_precision": "date", "content_status": "full_text"}],
        "cases": [study()] if cases is None else cases}


class ExpertTests(unittest.TestCase):
    def setUp(self):
        self.directory = TemporaryDirectory()
        self.path = Path(self.directory.name) / "cases.json"
        self.patch = patch.object(expert, "CASES_PATH", self.path)
        self.patch.start()

    def tearDown(self):
        self.patch.stop()
        self.directory.cleanup()

    def write(self, value):
        self.path.write_text(json.dumps(value, ensure_ascii=False), encoding="utf-8")

    def test_framework_is_hypothesis_and_read_only(self):
        result = expert.get_trading_framework()
        self.assertFalse(result["automatic_memory"])
        self.assertIn("不更新模型权重", json.dumps(result, ensure_ascii=False))
        self.assertEqual(result["protocol"]["record_policy"]["retrieval_limit"], 3)

    def test_strips_outcomes_and_unapproved_provenance(self):
        self.write(library())
        result = expert.get_historical_cases(as_of="2020-01-04")
        self.assertEqual([x["id"] for x in result["items"]], ["case_old"])
        serialized = json.dumps(result)
        self.assertNotIn("SECRET_", serialized)
        self.assertNotIn('"outcome"', serialized)
        self.assertFalse(result["automatic_memory"])
        self.assertTrue(result["items"][0]["historical_reconstruction"])
        self.assertEqual(result["items"][0]["evidence"][0]["available_at"], "2020-01-02T00:00:00+00:00")

    def test_strict_training_cutoff_and_holdout_isolation(self):
        old, boundary, new, held = study(), study("at_start", "2020-01-04T00:00:00Z"), study("future", "2021-01-01T00:00:00Z"), study("held_out")
        held["split"] = "holdout"
        self.write(library([old, boundary, new, held]))
        result = expert.get_historical_cases(as_of="2020-01-05", before="2020-01-04")
        self.assertEqual([x["id"] for x in result["items"]], ["case_old"])

    def test_date_precision_cannot_claim_intraday_availability(self):
        case = study(decision="2020-01-01T23:59:59Z")
        case["evidence"][0]["available_at"] = "2020-01-01T00:00:00Z"
        self.write(library([case]))
        self.assertEqual(expert.get_historical_cases(as_of="2020-01-05")["items"], [])

    def test_missing_or_later_evidence_excludes_entire_case(self):
        value = library()
        value["cases"][0]["evidence"][0]["available_at"] = "2020-02-01T00:00:00Z"
        self.write(value)
        self.assertEqual(expert.get_historical_cases(as_of="2020-03-01")["items"], [])

    def test_local_date_precision_waits_until_that_local_day_ends(self):
        published = "2020-01-01T00:00:00+08:00"
        case = study(decision="2020-01-01T12:00:00Z", published=published)
        value = library([case])
        value["source_records"][0]["published_at"] = published
        self.write(value)
        # Noon UTC is 20:00 in the source timezone, still inside the unknown day.
        self.assertEqual(expert.get_historical_cases(as_of="2020-01-02")["items"], [])
        case["decision_at"] = "2020-01-01T17:00:00Z"
        self.write(value)
        result = expert.get_historical_cases(as_of="2020-01-02")
        self.assertEqual(result["items"][0]["evidence"][0]["available_at"], "2020-01-01T16:00:00+00:00")

    def test_source_delay_overrides_case_claim_of_earlier_availability(self):
        value = library()
        value["source_records"][0]["available_at"] = "2020-01-04T00:00:00Z"
        value["cases"][0]["evidence"][0]["available_at"] = "2020-01-02T00:00:00Z"
        self.write(value)
        # The decision was on Jan 3; source metadata says it was only available Jan 4.
        self.assertEqual(expert.get_historical_cases(as_of="2020-02-01")["items"], [])

    def test_malformed_times_ids_sources_and_duplicates_fail_closed(self):
        for mutate in (
            lambda v: v["cases"][0].update(id="../../secret"),
            lambda v: v["cases"][0].update(decision_at="2020-01-03T00:00:00"),
            lambda v: v["cases"][0]["evidence"][0].update(source_id="missing"),
            lambda v: v["cases"][0]["evidence"][0].update(published_at="2019-12-01"),
            lambda v: v["cases"].append(study()),
        ):
            value = library()
            mutate(value)
            self.write(value)
            with self.assertRaises(ValueError):
                expert.get_historical_cases(as_of="2020-03-01")

    def test_limit_bounds_output_and_zero_match(self):
        self.write(library([study("case_" + str(i)) for i in range(8)]))
        result = expert.get_historical_cases(query="流动性", as_of="2020-01-05")
        self.assertEqual(len(result["items"]), 3)
        self.assertLessEqual(len(json.dumps(result, ensure_ascii=False)), expert.MAX_OUTPUT_CHARACTERS)
        self.assertEqual(expert.get_historical_cases(query="UNSEEN_PHRASE", as_of="2020-01-05")["items"], [])
        for limit in (0, 4, True):
            with self.assertRaises(ValueError):
                expert.get_historical_cases(limit=limit)

    def test_oversized_library_rejected_before_json_parse(self):
        self.path.write_bytes(b" " * (expert.MAX_FILE_BYTES + 1))
        with self.assertRaisesRegex(ValueError, "大小"):
            expert.get_historical_cases()


if __name__ == "__main__":
    unittest.main()
