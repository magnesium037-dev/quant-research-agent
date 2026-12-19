import json
import threading
import unittest
from datetime import datetime, timezone
from types import SimpleNamespace as NS
from unittest.mock import patch

import pandas as pd
from qagent import data


class DataTests(unittest.TestCase):
    def test_news_freshness_and_provenance(self):
        rows = pd.DataFrame([{"标题": str(n), "发布时间": stamp, "摘要": "evidence", "链接": "https://example.com/n"}
                             for n, stamp in enumerate(["2026-09-16 08:00:00", "2026-09-01", "2026-09-18", "unknown"])])
        with patch.object(data, "_call", return_value=rows), patch.object(data, "_now", return_value=datetime(2026, 9, 17, tzinfo=timezone.utc)):
            result = data.get_news(days=7)
        self.assertEqual(len(result["items"]), 1)
        self.assertEqual(result["items"][0]["content_status"], "summary")
        self.assertTrue(any("future" in w for w in result["warnings"]))
        self.assertTrue(any("unknown" in w for w in result["warnings"]))
        json.dumps(result, allow_nan=False)

    def test_directories_are_not_fulltext(self):
        with patch.object(data, "_call", return_value=pd.DataFrame([{"公告标题": "report", "公告日期": "2026-09-01", "报告ID": "AN123"}])):
            item = data.get_disclosures("510300", kind="fund")["items"][0]
            self.assertEqual(item["content_status"], "directory")
            self.assertIsNone(item["url"])
        with patch.object(data, "_call", return_value=pd.DataFrame([{"报告名称": "view", "日期": "2026-09-01", "报告PDF链接": "https://example.com/r.pdf"}])):
            item = data.get_research_reports("600519")["items"][0]
            self.assertEqual(item["source_type"], "analyst_opinion")
            self.assertEqual(item["url"], "https://example.com/r.pdf")

    def test_history_rejects_invalid_without_filling(self):
        frame = pd.DataFrame({"日期": ["2024-01-02", "2024-01-04"], "开盘": [1, 2], "最高": [2, 3],
                              "最低": [1, 1], "收盘": [2, 2], "成交量": [100, 200]})
        with patch.object(data, "_call", return_value=frame):
            out = data.get_history("510300", "2024-01-01", "2024-01-05")
            self.assertEqual(len(out), 2)  # Missing dates are left for calendar-aware backtest rejection.
            self.assertEqual(list(out.columns), ["Open", "High", "Low", "Close", "Volume"])
            self.assertEqual(out.attrs["adjust"], "hfq")
        for column, invalid in [("成交量", 0), ("最高", .1), ("收盘", float("nan"))]:
            broken = frame.copy()
            broken[column] = broken[column].astype(float)
            broken.loc[0, column] = invalid
            with patch.object(data, "_call", return_value=broken), self.assertRaises(ValueError):
                data.get_history("510300", "2024-01-01", "2024-01-05")

    def test_timeout_and_failure_do_not_become_empty_success(self):
        slow = threading.Event()
        with patch.object(data, "CALL_TIMEOUT", 0.05), \
                patch.dict("sys.modules", {"akshare": NS(tool_trade_date_hist_sina=lambda **kw: slow.wait(5))}), \
                self.assertRaises(TimeoutError):
            data.get_calendar()
        slow.set()
        failure = NS(tool_trade_date_hist_sina=lambda **kw: (_ for _ in ()).throw(ConnectionError("ProxyError")))
        with patch.dict("sys.modules", {"akshare": failure}), self.assertRaisesRegex(ValueError, "ConnectionError"):
            data.get_calendar()
        with self.assertRaises(ValueError):
            data.get_history("510300", "2024-01-02", "2024-01-01")

    def test_quotes_missing_symbol_and_nan(self):
        fields = [""] * 88
        fields[1:7] = ["ETF", "510300", "nan", "1.0", "1.0", "100"]
        fields[30], fields[32] = "20260918150000", "0.0"
        raw = ('v_sh510300="' + "~".join(fields) + '";').encode("gbk")
        parsed = data._parse_tencent_quotes(raw)
        with patch.object(data, "_fetch_tencent_quotes", return_value=parsed):
            result = data.get_quotes(["510300"])
            json.dumps(result, allow_nan=False)
            self.assertEqual(result["status"], "success")
            self.assertIsNone(result["data"][0]["latest_price"])
        parsed[0]["latest_price"] = 1.0
        with patch.object(data, "_fetch_tencent_quotes", return_value=parsed), \
                patch.object(data, "_now", return_value=datetime(2026, 9, 21, tzinfo=timezone.utc)):
            result = data.get_quotes(["510300", "510500"])
            self.assertEqual(result["status"], "partial_success")
            self.assertEqual(result["missing"], ["510500"])
            self.assertEqual(result["data_date"], "2026-09-18")
            self.assertEqual(result["data"][0]["quote_time"], "2026-09-18T15:00:00+08:00")
            self.assertIsNone(result["data"][0]["provider_discount_rate"])
            self.assertTrue(any("today" in warning for warning in result["warnings"]))

    def test_provider_frame_is_passed_through_unchanged(self):
        frame = pd.DataFrame({"trade_date": ["2024-01-02", "2024-01-03"]})
        with patch.dict("sys.modules", {"akshare": NS(tool_trade_date_hist_sina=lambda **kw: frame)}):
            self.assertEqual(list(data.get_calendar()), [pd.Timestamp("2024-01-02"), pd.Timestamp("2024-01-03")])

    def test_screen_etfs_ranks_completed_bars_and_adds_live_quotes(self):
        calendar = pd.bdate_range("2026-05-01", "2026-10-02")
        slopes = {symbol: -0.1 for symbol in data.ETF_UNIVERSE}
        slopes.update({"513100": 1.0, "512480": 0.8, "510500": 0.6})

        def history(symbol, start, end, adjust):
            dates = calendar[(calendar >= start) & (calendar <= end)]
            values = pd.Series([100 + slopes[symbol] * calendar.get_loc(day) for day in dates], index=dates)
            return pd.DataFrame({"Open": values, "High": values + 1, "Low": values - 1,
                                 "Close": values, "Volume": 1000.})

        def quotes(symbols):
            return {"data": [{"symbol": symbol, "name": data.ETF_UNIVERSE[symbol], "latest_price": 1.0,
                              "change_pct": 0.1, "quote_time": "2026-09-21T14:00:00+08:00"}
                             for symbol in symbols], "missing": []}

        now = datetime(2026, 9, 21, 6, tzinfo=timezone.utc)
        with patch.object(data, "get_history", side_effect=history), \
                patch.object(data, "get_calendar", return_value=calendar), \
                patch.object(data, "get_quotes", side_effect=quotes), patch.object(data, "_now", return_value=now):
            result = data.screen_etfs()
        self.assertEqual([row["symbol"] for row in result["data"]], ["513100", "512480", "510500"])
        self.assertTrue(all(row["signal_date"] != "2026-09-21" for row in result["data"]))
        self.assertEqual([row["rank"] for row in result["data"]], [1, 2, 3])
        self.assertEqual([row["target_weight"] for row in result["data"]], [.495, .495, 0.0])
        self.assertEqual(result["price_basis"], "hfq")
        json.dumps(result, ensure_ascii=False, allow_nan=False)

    def allocation_inputs(self, calendar=None):
        calendar = calendar if calendar is not None else pd.bdate_range("2026-05-01", "2026-10-02")
        slopes = {symbol: -0.1 for symbol in data.ETF_UNIVERSE}
        slopes.update({"513100": 1., "512480": .8, "510500": .6})
        frames = {}
        for symbol in data.ETF_UNIVERSE:
            values = pd.Series([100 + slopes[symbol] * i for i in range(len(calendar))], index=calendar)
            frames[symbol] = pd.DataFrame({"Open": values, "High": values + 1, "Low": values - 1,
                                          "Close": values, "Volume": 1000.})

        def history(symbol, start, end, adjust):
            self.assertEqual(adjust, "hfq")
            return frames[symbol].loc[start:end].copy()
        return calendar, frames, history

    def test_allocation_matches_backtest_targets_and_keeps_last_weekly_signal(self):
        from qagent.backtest import rotation_targets
        calendar, frames, history = self.allocation_inputs()
        close = pd.DataFrame({symbol: frame.Close for symbol, frame in frames.items()})
        targets = rotation_targets(close, calendar, 60, 2, "weekly")
        for day, action in ((21, "rebalance"), (23, "wait")):
            with patch.object(data, "get_calendar", return_value=calendar), \
                    patch.object(data, "get_history", side_effect=history), \
                    patch.object(data, "get_quotes") as quotes:
                result = data.get_etf_allocation(datetime(2026, 9, day, 18, tzinfo=data.MARKET_TZ))
            self.assertEqual(result["status"], "success")
            self.assertEqual(result["signal_date"], "2026-09-18")
            self.assertEqual(result["execution_date"], "2026-09-21")
            self.assertEqual(result["next_execution_date"], "2026-09-28")
            self.assertEqual(result["action"], action)
            self.assertEqual(result["target_weights"], targets.loc["2026-09-21"].to_dict())
            self.assertAlmostEqual(result["cash_weight"], .01)
            self.assertEqual(len(result["snapshot_id"]), 64)
            quotes.assert_not_called()
            json.dumps(result, allow_nan=False)

    def test_allocation_short_week_and_future_prices_do_not_change_signal(self):
        calendar = pd.bdate_range("2026-05-01", "2026-10-02").difference(pd.DatetimeIndex(["2026-09-18", "2026-09-21"]))
        calendar, frames, history = self.allocation_inputs(calendar)
        with patch.object(data, "get_calendar", return_value=calendar), patch.object(data, "get_history", side_effect=history):
            monday = data.get_etf_allocation(datetime(2026, 9, 22, tzinfo=data.MARKET_TZ))
            for frame in frames.values():
                frame.loc["2026-09-22":, ["Open", "High", "Low", "Close"]] *= 10
            changed = data.get_etf_allocation(datetime(2026, 9, 22, 19, tzinfo=data.MARKET_TZ))
        self.assertEqual(monday["status"], "success")
        self.assertEqual(monday["signal_date"], "2026-09-17")
        self.assertEqual(monday["execution_date"], "2026-09-22")
        self.assertEqual(monday["action"], "rebalance")
        self.assertEqual(changed["target_weights"], monday["target_weights"])
        self.assertEqual(changed["snapshot_id"], monday["snapshot_id"])

    def test_allocation_snapshot_matches_inputs_and_store_hash(self):
        import tempfile
        from pathlib import Path
        from qagent.store import Store
        calendar, frames, history = self.allocation_inputs()
        with patch.object(data, "get_calendar", return_value=calendar), patch.object(data, "get_history", side_effect=history):
            result = data.get_etf_allocation(datetime(2026, 9, 23, tzinfo=data.MARKET_TZ))
            frames["510300"].loc["2026-09-21":"2026-09-22", ["Open", "High", "Low", "Close"]] *= 10
            changed = data.get_etf_allocation(datetime(2026, 9, 23, tzinfo=data.MARKET_TZ))
        snapshot = result["_snapshot"]
        self.assertEqual(snapshot["dates"][-1], "2026-09-22")
        self.assertEqual(snapshot["calendar"][-1], "2026-09-28")
        self.assertEqual(snapshot["prices"]["513100"], frames["513100"].loc[snapshot["dates"]].to_numpy().tolist())
        self.assertEqual(snapshot["columns"], ["Open", "High", "Low", "Close", "Volume"])
        self.assertEqual(result["target_weights"], changed["target_weights"])
        self.assertNotEqual(result["snapshot_id"], changed["snapshot_id"])
        with tempfile.TemporaryDirectory() as tmp:
            store = Store(Path(tmp))
            try:
                self.assertEqual(store.save_snapshot(snapshot), result["snapshot_id"])
            finally:
                store.close()

    def test_allocation_blocks_missing_future_invalid_basis_and_calendar(self):
        calendar, frames, history = self.allocation_inputs()
        now = datetime(2026, 9, 23, tzinfo=data.MARKET_TZ)
        for corruption in ("missing", "future", "basis", "zero_volume", "stale"):
            def bad(symbol, start, end, adjust):
                frame = history(symbol, start, end, adjust)
                if symbol != "510300":
                    return frame
                if corruption == "missing":
                    return frame.iloc[1:]
                if corruption == "future":
                    return pd.concat([frame, frames[symbol].loc[[pd.Timestamp("2026-09-23")]]])
                if corruption == "basis":
                    frame.attrs["adjust"] = "qfq"
                elif corruption == "zero_volume":
                    frame.iloc[-1, frame.columns.get_loc("Volume")] = 0
                elif corruption == "stale":
                    return frame.iloc[:-1]
                return frame
            with self.subTest(corruption=corruption), \
                    patch.object(data, "get_calendar", return_value=calendar), \
                    patch.object(data, "get_history", side_effect=bad):
                result = data.get_etf_allocation(now)
                self.assertEqual(result["status"], "data_blocked")
                self.assertEqual(result["missing"], ["510300"])
                self.assertEqual(result["target_weights"], {})
                self.assertIsNone(result["cash_weight"])
                self.assertIsNone(result["snapshot_id"])
        for bad_calendar in (calendar[:30], calendar[calendar <= "2026-09-23"], calendar[::-1]):
            with patch.object(data, "get_calendar", return_value=bad_calendar), patch.object(data, "get_history") as provider:
                self.assertEqual(data.get_etf_allocation(now)["status"], "data_blocked")
                provider.assert_not_called()

    def test_screen_failure_does_not_shrink_pool_or_query_prices(self):
        calendar, _, history = self.allocation_inputs()
        def bad(symbol, start, end, adjust):
            if symbol == "510300":
                raise TimeoutError("synthetic timeout")
            return history(symbol, start, end, adjust)
        with patch.object(data, "get_calendar", return_value=calendar), patch.object(data, "get_history", side_effect=bad), \
                patch.object(data, "_now", return_value=datetime(2026, 9, 21, tzinfo=data.MARKET_TZ)), \
                patch.object(data, "get_quotes") as quotes:
            result = data.screen_etfs()
        self.assertEqual(result["status"], "data_blocked")
        self.assertEqual(result["data"], [])
        quotes.assert_not_called()

    def test_tencent_adjusted_history_never_falls_back_to_unadjusted(self):
        class Response:
            def __enter__(self):
                return self
            def __exit__(self, *args):
                return False
            def read(self):
                return json.dumps({"data": {"sh510300": {"day": [["2026-09-18", 1, 1, 1, 1, 100]]}}}).encode()
        with patch.object(data, "urlopen", return_value=Response()), self.assertRaisesRegex(ValueError, "unadjusted fallback"):
            data._fetch_tencent_daily("510300")


if __name__ == "__main__":
    unittest.main()
