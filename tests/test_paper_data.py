import unittest
from qagent.paper_data import _parse_history


class PaperDataTests(unittest.TestCase):
    def test_correct_ohlcv_order_and_provenance(self):
        payload = {"data": {"sh510300": {"hfqday": [["2024-01-02", "10", "11", "12", "9", "100"]]}}}
        frame = _parse_history(payload, "510300", "2024-01-01", "2024-01-03")
        self.assertEqual(frame.iloc[0].to_dict(), {"Open": 10, "High": 12, "Low": 9, "Close": 11, "Volume": 100})
        self.assertEqual(frame.attrs["adjust"], "hfq")
        self.assertIn("Tencent Finance", frame.attrs["source"])

    def test_never_falls_back_to_unadjusted_or_qfq_data(self):
        for key in ("day", "qfqday"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                _parse_history({"data": {"sh510300": {key: [["2024-01-02", 10, 11, 12, 9, 100]]}}},
                               "510300", "2024-01-01", "2024-01-03")

    def test_invalid_prices_duplicate_or_outside_dates_are_rejected(self):
        rows = [
            [["2024-01-02", 10, 11, 9, 8, 100]],
            [["2024-01-02", 10, 11, 12, 9, 0]],
            [["2024-01-02", 10, "NaN", 12, 9, 100]],
            [["2024-01-04", 10, 11, 12, 9, 100]],
            [["2024-01-02", 10, 11, 12, 9, 100]] * 2,
        ]
        for value in rows:
            with self.subTest(rows=value), self.assertRaises(ValueError):
                _parse_history({"data": {"sh510300": {"hfqday": value}}}, "510300", "2024-01-01", "2024-01-03")
