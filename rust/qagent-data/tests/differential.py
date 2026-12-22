"""Offline Python <-> Rust differential for rust/qagent-data.

Default: generates the Python side from the ORIGINAL `qagent.data` / `qagent.paper_data`
(and real AKShare 1.18.96 parsing with HTTP/network mocked offline), compares every
output line byte-for-byte with `data-driver.exe`, and writes/refreshes the golden file.

  .venv\\Scripts\\python.exe rust\\qagent-data\\tests\\differential.py
  .venv\\Scripts\\python.exe rust\\qagent-data\\tests\\differential.py --write-golden
  .venv\\Scripts\\python.exe rust\\qagent-data\\tests\\differential.py --rust-bin PATH

No network is used. The only Python-side patches are the provider boundary (`data._call`
or the AKShare module's `requests.get` / `data.urlopen` / `paper_data.urlopen`), `_now`,
and the market functions for the deterministic allocation scenarios. Everything else is
the original implementation.
"""

import argparse
import contextlib
import datetime
import hashlib
import json
import subprocess
import sys
import tempfile
import threading
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
CRATE = HERE.parent
REPO = CRATE.parent.parent
FIXTURES = HERE / "fixtures"
GOLDEN = HERE / "golden" / "expected.jsonl"
sys.path.insert(0, str(REPO / "src"))

import pandas as pd  # noqa: E402

import akshare as ak  # noqa: E402
from qagent import data, paper_data  # noqa: E402
from qagent.store import Store  # noqa: E402

MARKET_TZ = datetime.timezone(datetime.timedelta(hours=8))
UTC = datetime.timezone.utc

CASES = [
    "news_global",
    "news_stock",
    "disclosures_company",
    "disclosures_fund",
    "research",
    "history",
    "history_invalid",
    "calendar",
    "calendar_timeout",
    "calendar_provider_error",
    "quotes_success",
    "quotes_partial",
    "quotes_error",
    "tencent_hfq",
    "tencent_day_only",
    "tencent_daily_fallback",
    "parse_history",
    "alloc_rebalance",
    "alloc_wait",
    "alloc_integer_history",
    "alloc_short_week",
    "alloc_snapshot",
    "alloc_snapshot_changed",
    "alloc_blocked",
    "alloc_bad_calendar",
    "screen_ok",
    "screen_failure",
    "screen_quote_failure",
    "screen_no_selection",
    "tencent_hfq_oversize",
    "tencent_hfq_non_object",
    "history_data_null",
    "history_data_foo",
    "history_klines_str",
    "history_klines_obj",
    "history_ragged_rows",
    "fast_news_null_title",
    "fast_news_null_showtime",
    "fast_news_null_summary",
    "fast_news_null_code",
    "fast_news_missing_code",
    "stock_news_null_title",
    "stock_news_null_code",
    "stock_news_missing_code",
    "stock_news_multibyte_tail",
    "null_containers",
    "notice_multicode_without_a",
    "notice_page_with_bad_columns",
    "notice_missing_fields",
    "notice_numeric_codes",
    "research_all_null_forecast",
    "research_mixed_numeric",
    "research_precision",
    "research_inf_raw",
    "research_page2_data_null",
    "research_missing_infocode",
    "research_total_page_zero",
    "fund_short_row",
    "fund_data_null",
    "fund_numeric_id",
    "quotes_gbk_80",
    "quotes_gbk_a140",
    "quotes_gbk_fefe",
    "quotes_fullwidth_code",
    "parse_history_duplicate_nan",
    "parse_history_empty_numeric",
    "parse_history_nonmidnight_bound",
    "parse_history_bounds",
    "format_quotes_dupes",
    "utils_time_forms",
    "utils_date_forms",
    "research_page_dict_lists",
    "research_page_list_x",
    "research_page_empty_dict",
    "research_index_field",
    "research_bigint",
    "research_precision_edges",
    "fast_news_empty_object",
    "fast_news_dict_lists",
    "stock_news_numeric_title",
    "stock_news_numeric_code",
    "notice_columns_string",
    "notice_ann_type_int",
    "notice_ann_type_missing",
    "notice_codes_dict",
    "notice_codes_cols_missing",
    "notice_hits_fraction",
    "notice_hits_negative",
    "fund_dict_lists",
    "fund_mixed_dates",
    "quotes_fullwidth_fields",
    "format_quotes_empty_date",
    "utils_time_forms_2",
    "calendar_nonmidnight",
    "calendar_tzaware",
    "calendar_int_dates",
    "history_integer_strings",
    "parse_history_integer_strings",
    "parse_history_date_forms",
    "parse_history_bound_forms",
    "calendar_malformed_truncated",
    "calendar_malformed_illegal_char",
    "calendar_malformed_undefined",
    "calendar_malformed_wrong_dispatch",
    "parse_history_month_names",
    "parse_history_short_years",
    "parse_history_short_years_mdy",
    "parse_history_bound_month_names",
    "parse_history_format_mismatch_slash_dash",
    "parse_history_format_mismatch_month_order",
    "parse_history_format_extra_time",
    "parse_history_format_consistent_nonpadded",
    "parse_history_format_leading_null",
    "history_mixed_int_volume",
    "parse_history_mixed_int_volume",
    "alloc_integer_history_mixed",
    "research_numeric_unicode_digits",
    "research_precision_ties_extended",
    "calendar_quoted_payload",
    "fast_news_empty_dict_lists",
    "research_empty_dict_lists",
    "parse_history_full_month_names",
    "parse_history_full_month_nocomma",
    "parse_history_full_month_time",
    "parse_history_abbr_dot",
    "parse_history_mdy_4digit_year",
    "parse_history_rfc2822",
    "parse_history_tz_naive_mismatch",
    "parse_history_month_time_mismatch",
    "calendar_index_mixed_formats",
    "calendar_index_tz_naive",
    "calendar_index_mixed_offsets",
    "calendar_index_full_month",
    "calendar_index_jan",
    "calendar_index_short_year",
    "calendar_index_nanoseconds",
]


def fixture_bytes(name):
    return (FIXTURES / name).read_bytes()


def fixture_text(name):
    return fixture_bytes(name).decode("utf-8")


def fixture_json(name):
    return json.loads(fixture_text(name))


class FakeResponse:
    def __init__(self, payload=None, text=None):
        self._payload = payload
        self._text = text

    def json(self):
        return self._payload

    @property
    def text(self):
        return self._text


def fake_get(responses):
    """Patch a module's `requests.get` with a sequence of ('json'|'text', payload)."""
    seq = list(responses)

    def get(url=None, params=None, headers=None, timeout=None, **kwargs):
        kind, payload = seq.pop(0)
        if kind == "json":
            return FakeResponse(payload=payload)
        return FakeResponse(text=payload)

    return get


def ak_call(name, **kwargs):
    return getattr(ak, name)(**kwargs)


def error_of(exc):
    if isinstance(exc, ValueError):  # includes JSONDecodeError / DateParseError subclasses
        return {"error": {"class": type(exc).__name__, "message": str(exc)}}
    if isinstance(exc, TimeoutError):
        return {"error": {"class": "TimeoutError", "message": str(exc)}}
    return {"error": {"class": type(exc).__name__, "message": str(exc)}}


def capture(fn):
    try:
        return fn()
    except Exception as exc:  # noqa: BLE001 - report the original exception type/message
        return error_of(exc)


def frame_payload(frame):
    return {
        "index": [day.strftime("%Y-%m-%d") for day in frame.index],
        "columns": list(frame.columns),
        "values": frame.to_numpy().tolist(),
        "attrs": dict(frame.attrs),
    }


class Response:
    def __init__(self, payload):
        self.payload = payload

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False

    def read(self, n=None):
        return self.payload if n is None else self.payload[:n]


def urlopen_with(payload):
    return lambda request, timeout=None: Response(payload)


def patched_now(now):
    return patch.object(data, "_now", lambda: now)


def original_call():
    return patch.object(data, "_call", side_effect=ak_call)


def with_ak_module(module, responses):
    """Patch only the HTTP boundary (`module.requests.get`) and restore afterwards.

    `data._call` stays the ORIGINAL implementation, so provider exceptions are wrapped into
    `ValueError("AKShare {api} failed ({type}); no data available")` exactly like
    production and like the Rust `_call` boundary.
    """
    stack = contextlib.ExitStack()
    stack.enter_context(patch.object(module.requests, "get", fake_get(responses)))
    return stack


# ---------------------------------------------------------------------------
# Case implementations (Python original)
# ---------------------------------------------------------------------------


def case_news_global():
    with with_ak_module(
        ak.stock_feature.stock_info,
        [("json", fixture_json("fast_news.json"))],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(lambda: data.get_news(days=7, limit=20))


def case_news_stock():
    with with_ak_module(
        ak.news.news_stock,
        [("text", fixture_text("stock_news.txt"))],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(lambda: data.get_news(keyword="510300", days=7, limit=20))


def case_disclosures_company():
    with with_ak_module(
        ak.stock_fundamental.stock_notice,
        [
            ("json", fixture_json("notice_initial.json")),
            ("json", fixture_json("notice_page1.json")),
            ("json", fixture_json("notice_page2.json")),
        ],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(
            lambda: data.get_disclosures(
                "600519", kind="company", start="2026-09-01", end="2026-09-30", limit=20
            )
        )


def case_disclosures_fund():
    with with_ak_module(
        ak.fund.fund_announcement_em,
        [("json", fixture_json("fund_jjgg.json"))],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(lambda: data.get_disclosures("510300", kind="fund", limit=20))


def case_research():
    with with_ak_module(
        ak.stock_feature.stock_research_report_em,
        [
            ("json", fixture_json("research_initial.json")),
            ("json", fixture_json("research_page1.json")),
            ("json", fixture_json("research_page2.json")),
        ],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(lambda: data.get_research_reports("600519", limit=20))


def case_history():
    with with_ak_module(
        ak.fund.fund_etf_em,
        [("json", fixture_json("etf_history.json"))],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(
            lambda: frame_payload(
                data.get_history("510300", "2024-01-01", "2024-01-05", adjust="hfq")
            )
        )


def case_history_invalid():
    frame = pd.DataFrame(
        {
            "日期": ["2024-01-02", "2024-01-04"],
            "开盘": [1.0, 2.0],
            "最高": [2.0, 3.0],
            "最低": [1.0, 1.0],
            "收盘": [2.0, 2.0],
            "成交量": [100.0, 200.0],
        }
    )
    outputs = []
    for column, invalid in [("成交量", 0.0), ("最高", 0.1), ("收盘", float("nan"))]:
        broken = frame.copy()
        broken.loc[0, column] = invalid
        with patch.object(data, "_call", return_value=broken), patched_now(
            datetime.datetime(2026, 9, 17, tzinfo=UTC)
        ):
            outputs.append(
                capture(
                    lambda broken=broken: frame_payload(
                        data.get_history("510300", "2024-01-01", "2024-01-05", adjust="hfq")
                    )
                )
            )
    return outputs


def case_calendar():
    with with_ak_module(
        ak.tool.trade_date_hist,
        [("text", fixture_text("calendar.txt"))],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(
            lambda: [day.strftime("%Y-%m-%d") for day in data.get_calendar()]
        )


def case_calendar_timeout():
    slow = threading.Event()
    fake = SimpleNamespace(tool_trade_date_hist_sina=lambda **kwargs: slow.wait(5))
    try:
        with patch.object(data, "CALL_TIMEOUT", 0.05), patch.dict(
            "sys.modules", {"akshare": fake}
        ):
            return capture(lambda: data.get_calendar())
    finally:
        slow.set()


def case_calendar_provider_error():
    def boom(**kwargs):
        raise ConnectionError("ProxyError")

    fake = SimpleNamespace(tool_trade_date_hist_sina=boom)
    with patch.dict("sys.modules", {"akshare": fake}):
        return capture(lambda: data.get_calendar())


def case_quotes_success():
    raw = fixture_bytes("quotes.gbk")
    with patch.object(data, "urlopen", urlopen_with(raw)), patched_now(
        datetime.datetime(2026, 9, 18, tzinfo=UTC)
    ):
        return capture(lambda: data.get_quotes(["510300", "510500"]))


def case_quotes_partial():
    raw = bytes.fromhex(fixture_json("quotes_two.gbk.json")["hex"])
    with patch.object(data, "urlopen", urlopen_with(raw)), patched_now(
        datetime.datetime(2026, 9, 21, tzinfo=UTC)
    ):
        return capture(lambda: data.get_quotes(["510300", "510500"]))


def case_quotes_error():
    def boom(request, timeout=None):
        raise TimeoutError("timed out")

    with patch.object(data, "urlopen", boom), patched_now(
        datetime.datetime(2026, 9, 18, tzinfo=UTC)
    ):
        return capture(lambda: data.get_quotes(["510300"]))


def tencent_hfq_env():
    return (
        patch.object(paper_data, "urlopen", urlopen_with(fixture_bytes("tencent_hfq.json"))),
        patch.object(paper_data, "_now", lambda: datetime.datetime(2026, 9, 21, tzinfo=UTC)),
    )


def case_tencent_hfq():
    p1, p2 = tencent_hfq_env()
    with p1, p2:
        return capture(
            lambda: frame_payload(
                paper_data.get_tencent_history("510300", "2024-01-01", "2024-01-03")
            )
        )


def case_tencent_day_only():
    with patch.object(
        paper_data, "urlopen", urlopen_with(fixture_bytes("tencent_day_only.json"))
    ), patch.object(paper_data, "_now", lambda: datetime.datetime(2026, 9, 21, tzinfo=UTC)):
        return capture(
            lambda: frame_payload(
                paper_data.get_tencent_history("510300", "2024-01-01", "2024-01-03")
            )
        )


def case_tencent_daily_fallback():
    with patch.object(
        data, "urlopen", urlopen_with(fixture_bytes("tencent_day_only.json"))
    ), patched_now(datetime.datetime(2026, 9, 21, tzinfo=UTC)):
        return capture(lambda: data._fetch_tencent_daily("510300"))


def case_parse_history():
    with patch.object(
        paper_data, "_now", lambda: datetime.datetime(2026, 9, 21, tzinfo=UTC)
    ):
        valid = {
            "data": {
                "sh510300": {
                    "hfqday": [["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"]]
                }
            }
        }
        outputs = [
            capture(
                lambda: frame_payload(
                    paper_data._parse_history(valid, "510300", "2024-01-01", "2024-01-03")
                )
            )
        ]
        bads = [
            {"data": {"sh510300": {"day": [["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0]]}}},
            {"data": {"sh510300": {"qfqday": [["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0]]}}},
            {"data": {"sh510300": {"hfqday": [["2024-01-02", 10.0, 11.0, 9.0, 8.0, 100.0]]}}},
            {"data": {"sh510300": {"hfqday": [["2024-01-02", 10.0, "NaN", 12.0, 9.0, 100.0]]}}},
            {"data": {"sh510300": {"hfqday": [["2024-01-04", 10.0, 11.0, 12.0, 9.0, 100.0]]}}},
        ]
        for payload in bads:
            outputs.append(
                capture(
                    lambda payload=payload: frame_payload(
                        paper_data._parse_history(payload, "510300", "2024-01-01", "2024-01-03")
                    )
                )
            )
        return outputs


# --- Allocation / screen synthetic market -----------------------------------


class PyMarket:
    def __init__(self, now, excluded=(), no_selection=False):
        self.now = now
        calendar = pd.bdate_range("2026-05-01", "2026-10-02")
        if excluded:
            calendar = calendar.difference(pd.DatetimeIndex(excluded))
        self.calendar = calendar
        slopes = {symbol: -0.1 for symbol in data.ETF_UNIVERSE}
        if not no_selection:
            slopes.update({"513100": 1.0, "512480": 0.8, "510500": 0.6})
        self.frames = {}
        for symbol in data.ETF_UNIVERSE:
            values = pd.Series(
                [100 + slopes[symbol] * index for index in range(len(calendar))],
                index=calendar,
            )
            self.frames[symbol] = pd.DataFrame(
                {
                    "Open": values,
                    "High": values + 1,
                    "Low": values - 1,
                    "Close": values,
                    "Volume": 1000.0,
                }
            )
        self.corruption = None
        self.fail_symbol = None
        self.quote_failure = None
        self.history_calls = 0
        self.quote_calls = 0
        self.calendar_override = None

    def get_calendar(self):
        return self.calendar if self.calendar_override is None else self.calendar_override

    def get_history(self, symbol, start, end, adjust):
        self.history_calls += 1
        if self.fail_symbol == symbol:
            raise TimeoutError("synthetic timeout")
        frame = self.frames[symbol].loc[start:end].copy()
        if symbol == "510300" and self.corruption == "missing":
            frame = frame.iloc[1:]
        elif symbol == "510300" and self.corruption == "future":
            frame = pd.concat(
                [frame, self.frames[symbol].loc[[pd.Timestamp("2026-09-23")]]]
            )
        elif symbol == "510300" and self.corruption == "basis":
            frame.attrs["adjust"] = "qfq"
        elif symbol == "510300" and self.corruption == "zero_volume":
            frame.iloc[-1, frame.columns.get_loc("Volume")] = 0
        elif symbol == "510300" and self.corruption == "stale":
            frame = frame.iloc[:-1]
        return frame

    def get_quotes(self, symbols):
        self.quote_calls += 1
        if self.quote_failure:
            raise ValueError("Tencent realtime quotes failed (TimeoutError)")
        return {
            "data": [
                {
                    "symbol": symbol,
                    "name": data.ETF_UNIVERSE[symbol],
                    "latest_price": 1.0,
                    "change_pct": 0.1,
                    "quote_time": "2026-09-21T14:00:00+08:00",
                }
                for symbol in symbols
            ],
            "missing": [],
            "warnings": [],
            "source": "Tencent Finance/qt.gtimg.cn",
        }


def market_env(market):
    stack = contextlib.ExitStack()
    stack.enter_context(patch.object(data, "_now", lambda: market.now))
    stack.enter_context(patch.object(data, "get_calendar", side_effect=market.get_calendar))
    stack.enter_context(patch.object(data, "get_history", side_effect=market.get_history))
    stack.enter_context(patch.object(data, "get_quotes", side_effect=market.get_quotes))
    return stack


def run_allocation(now, configure):
    market = PyMarket(datetime.datetime(2026, 9, 21, 6, tzinfo=UTC))
    configure(market)
    with market_env(market):
        return capture(lambda: data.get_etf_allocation(now=now))


def run_screen(now, configure):
    market = PyMarket(now)
    configure(market)
    with market_env(market):
        return capture(lambda: data.screen_etfs(limit=3))


STORE_CHECKS = []


def case_alloc_rebalance():
    return run_allocation(datetime.datetime(2026, 9, 21, 18, tzinfo=MARKET_TZ), lambda m: None)


def case_alloc_wait():
    return run_allocation(datetime.datetime(2026, 9, 23, 18, tzinfo=MARKET_TZ), lambda m: None)


def case_alloc_integer_history():
    def configure(market):
        slopes = {symbol: -1 for symbol in data.ETF_UNIVERSE}
        slopes.update({"513100": 10, "512480": 8, "510500": 6})
        calendar = market.calendar
        frames = {}
        for symbol in data.ETF_UNIVERSE:
            values = [100 + slopes[symbol] * index for index in range(len(calendar))]
            frames[symbol] = pd.DataFrame(
                {
                    "Open": values,
                    "High": [value + 1 for value in values],
                    "Low": [value - 1 for value in values],
                    "Close": values,
                    "Volume": [1000 + index for index in range(len(calendar))],
                },
                index=calendar,
            )
        market.frames = frames

    return run_allocation(
        datetime.datetime(2026, 9, 21, 18, tzinfo=MARKET_TZ), configure
    )


def case_alloc_short_week():
    class ShortPyMarket(PyMarket):
        def __init__(self, now):
            super().__init__(now, excluded=["2026-09-18", "2026-09-21"])

    monday = ShortPyMarket(datetime.datetime(2026, 9, 21, 6, tzinfo=UTC))
    with market_env(monday):
        monday_result = data.get_etf_allocation(
            now=datetime.datetime(2026, 9, 22, 0, tzinfo=MARKET_TZ)
        )
        for frame in monday.frames.values():
            frame.loc["2026-09-22":, ["Open", "High", "Low", "Close"]] *= 10
        changed_result = data.get_etf_allocation(
            now=datetime.datetime(2026, 9, 22, 19, tzinfo=MARKET_TZ)
        )
    return {"monday": monday_result, "changed": changed_result}


def case_alloc_snapshot():
    result = run_allocation(
        datetime.datetime(2026, 9, 23, 0, tzinfo=MARKET_TZ), lambda m: None
    )
    if isinstance(result, dict) and "snapshot_id" in result:
        STORE_CHECKS.append(result)
    return result


def case_alloc_snapshot_changed():
    def configure(market):
        for column in ["Open", "High", "Low", "Close"]:
            market.frames["510300"].loc["2026-09-21":"2026-09-22", column] *= 10

    return run_allocation(
        datetime.datetime(2026, 9, 23, 0, tzinfo=MARKET_TZ), configure
    )


def case_alloc_blocked():
    now = datetime.datetime(2026, 9, 23, 0, tzinfo=MARKET_TZ)
    outputs = []
    for corruption in ["missing", "future", "basis", "zero_volume", "stale"]:

        def configure(market, corruption=corruption):
            market.corruption = corruption

        outputs.append(run_allocation(now, configure))
    return outputs


def case_alloc_bad_calendar():
    now = datetime.datetime(2026, 9, 23, 0, tzinfo=MARKET_TZ)
    outputs = []
    base = pd.bdate_range("2026-05-01", "2026-10-02")
    for mode in ["short", "through_today", "reversed"]:

        def configure(market, mode=mode):
            if mode == "short":
                market.calendar_override = base[:30]
            elif mode == "through_today":
                market.calendar_override = base[base <= "2026-09-23"]
            else:
                market.calendar_override = base[::-1]

        outputs.append(run_allocation(now, configure))
    return outputs


def case_screen_ok():
    return run_screen(datetime.datetime(2026, 9, 21, 6, tzinfo=UTC), lambda m: None)


def case_screen_failure():
    def configure(market):
        market.fail_symbol = "510300"

    return run_screen(datetime.datetime(2026, 9, 21, 0, tzinfo=UTC), configure)


def case_screen_quote_failure():
    def configure(market):
        market.quote_failure = True

    return run_screen(datetime.datetime(2026, 9, 21, 6, tzinfo=UTC), configure)


def case_screen_no_selection():
    class NoSelectionMarket(PyMarket):
        def __init__(self, now):
            super().__init__(now, no_selection=True)

    market = NoSelectionMarket(datetime.datetime(2026, 9, 21, 6, tzinfo=UTC))
    with market_env(market):
        return capture(lambda: data.screen_etfs(limit=3))


# --- REVIEW P0/P1 cases -------------------------------------------------------

TIME_INPUTS = [
    "2026-09-16T08:00:00.1234567",
    "2026-09-16T08:00:00,5",
    "20260916T080000",
    "20260916",
    "2026-09-16T08:00:00+08:00:00",
    "2026-09-16T08:00:00z",
    "2026-09-16Z",
    "2026-09-16+00:00",
    "2026-W01-1",
    "2026-W01",
    "2026-09-16 08:00",
    "unknown",
    "",
    "2026-09-16-05:00",
]

DATE_INPUTS = [
    "2024-W01",
    "2024W01",
    "20240101",
    "2024-W01-1",
    "2024-01-02",
    "2024/01/02",
    "not-a-date",
    "2024-02-30",
    "2024-13-01",
]


def _raw_news(name, keyword):
    with with_ak_module(
        ak.stock_feature.stock_info,
        [("json", fixture_json(name))],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(lambda: data.get_news(keyword=keyword, days=7, limit=20))


def _raw_stock_news(name):
    with with_ak_module(
        ak.news.news_stock,
        [("text", fixture_text(name))],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(lambda: data.get_news(keyword="510300", days=7, limit=20))


def _raw_history(name):
    with with_ak_module(
        ak.fund.fund_etf_em,
        [("json", fixture_json(name))],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(
            lambda: frame_payload(
                data.get_history("510300", "2024-01-01", "2024-01-05", adjust="hfq")
            )
        )


def _raw_disclosures(names, kind):
    with with_ak_module(
        ak.stock_fundamental.stock_notice,
        [("json", fixture_json(name)) for name in names],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(
            lambda: data.get_disclosures("600519", kind=kind, limit=20)
        )


def _raw_research(names):
    with with_ak_module(
        ak.stock_feature.stock_research_report_em,
        [("json", fixture_json(name)) for name in names],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(lambda: data.get_research_reports("600519", limit=20))


def _raw_fund(name):
    with with_ak_module(
        ak.fund.fund_announcement_em,
        [("json", fixture_json(name))],
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(lambda: data.get_disclosures("510300", kind="fund", limit=20))


def _raw_quotes(name, symbols):
    raw = fixture_bytes(name)
    with patch.object(data, "urlopen", urlopen_with(raw)), patched_now(
        datetime.datetime(2026, 9, 18, tzinfo=UTC)
    ):
        return capture(lambda: data.get_quotes(symbols))


def _tencent_payload(name):
    with patch.object(paper_data, "urlopen", urlopen_with(fixture_bytes(name))), patch.object(
        paper_data, "_now", lambda: datetime.datetime(2026, 9, 21, tzinfo=UTC)
    ):
        return capture(
            lambda: frame_payload(
                paper_data.get_tencent_history("510300", "2024-01-01", "2024-01-03")
            )
        )


def case_tencent_hfq_oversize():
    return _tencent_payload("tencent_hfq_oversize.bin")


def case_tencent_hfq_non_object():
    return [
        _tencent_payload(name)
        for name in ("tencent_null.json", "tencent_list.json", "tencent_str.json")
    ]


def case_history_data_null():
    return _raw_history("etf_history_data_null.json")


def case_history_data_foo():
    return _raw_history("etf_history_data_foo.json")


def case_history_klines_str():
    return _raw_history("etf_history_klines_str.json")


def case_history_klines_obj():
    return _raw_history("etf_history_klines_obj.json")


def case_history_ragged_rows():
    return _raw_history("etf_history_ragged.json")


def case_fast_news_null_title():
    return _raw_news("fast_news_null_title.json", "")


def case_fast_news_null_showtime():
    return _raw_news("fast_news_null_showtime.json", "")


def case_fast_news_null_summary():
    return _raw_news("fast_news_null_summary.json", "")


def case_fast_news_null_code():
    return _raw_news("fast_news_null_code.json", "")


def case_fast_news_missing_code():
    return _raw_news("fast_news_missing_code.json", "")


def case_stock_news_null_title():
    return _raw_stock_news("stock_news_null_title.txt")


def case_stock_news_null_code():
    return _raw_stock_news("stock_news_null_code.txt")


def case_stock_news_missing_code():
    return _raw_stock_news("stock_news_missing_code.txt")


def case_stock_news_multibyte_tail():
    return _raw_stock_news("stock_news_multibyte_tail.txt")


def case_null_containers():
    return [
        _raw_news("fast_news_data_null.json", ""),
        _raw_stock_news("stock_news_result_null.txt"),
        _raw_disclosures(["notice_data_null.json"], "company"),
    ]


def case_notice_multicode_without_a():
    return _raw_disclosures(["notice_mc_initial.json", "notice_mc_page1.json"], "company")


def case_notice_page_with_bad_columns():
    return _raw_disclosures(
        ["notice_bc_initial.json", "notice_bc_page1.json", "notice_bc_page2.json"],
        "company",
    )


def case_notice_missing_fields():
    return [
        _raw_disclosures(
            ["notice_mf_%s_initial.json" % label, "notice_mf_%s_page1.json" % label],
            "company",
        )
        for label in ("title", "date", "art")
    ]


def case_notice_numeric_codes():
    return _raw_disclosures(["notice_num_initial.json", "notice_num_page1.json"], "company")


def case_research_all_null_forecast():
    return _raw_research(
        ["research_all_null_forecast_initial.json", "research_all_null_forecast_page1.json"]
    )


def case_research_mixed_numeric():
    return _raw_research(["research_mixed_initial.json", "research_mixed_page1.json"])


def case_research_precision():
    return _raw_research(["research_precision_initial.json", "research_precision_page1.json"])


def case_research_inf_raw():
    return _raw_research(["research_inf_initial.json", "research_inf_page1.json"])


def case_research_page2_data_null():
    return _raw_research(
        [
            "research_page2_null_initial.json",
            "research_page2_null_page1.json",
            "research_page2_null_page2.json",
        ]
    )


def case_research_missing_infocode():
    return _raw_research(
        ["research_missing_infocode_initial.json", "research_missing_infocode_page1.json"]
    )


def case_research_total_page_zero():
    return _raw_research(["research_total_page_zero_initial.json"])


def case_fund_short_row():
    return _raw_fund("fund_short_row.json")


def case_fund_data_null():
    return _raw_fund("fund_data_null.json")


def case_fund_numeric_id():
    return _raw_fund("fund_numeric_id.json")


def case_quotes_gbk_80():
    return _raw_quotes("quotes_gbk_80.gbk", ["510300"])


def case_quotes_gbk_a140():
    return _raw_quotes("quotes_gbk_a140.gbk", ["510300"])


def case_quotes_gbk_fefe():
    return _raw_quotes("quotes_gbk_fefe.gbk", ["510300"])


def case_quotes_fullwidth_code():
    return _raw_quotes("quotes_fullwidth.gbk", ["510300"])


def _parse_history_case(hfqday, start, end):
    payload = {"data": {"sh510300": {"hfqday": hfqday}}}
    with patch.object(paper_data, "_now", lambda: datetime.datetime(2026, 9, 21, tzinfo=UTC)):
        return capture(
            lambda: frame_payload(
                paper_data._parse_history(payload, "510300", start, end)
            )
        )


def case_parse_history_duplicate_nan():
    return _parse_history_case(
        [
            ["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0],
            ["2024-01-02", 10.0, "NaN", 12.0, 9.0, 100.0],
        ],
        "2024-01-01",
        "2024-01-03",
    )


def case_parse_history_empty_numeric():
    return _parse_history_case(
        [["2024-01-02", 10.0, 11.0, "", 9.0, 100.0]], "2024-01-01", "2024-01-03"
    )


def case_parse_history_nonmidnight_bound():
    return _parse_history_case(
        [["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0]],
        "2024-01-02 12:00:00",
        "2024-01-03",
    )


def case_parse_history_bounds():
    valid = [["2024-01-02", 10.0, 11.0, 12.0, 9.0, 100.0]]
    bounds = [
        ("bogus", "2024-01-03"),
        ("2024-13-01", "2024-12-31"),
        ("2024-W01-1", "2024-01-03"),
        ("2024/01/02", "2024/01/03"),
        ("2024-01-02T00:00:00+08:00", "2024-01-03"),
        ("2024-01-02 24:00:00", "2024-01-03"),
    ]
    return [_parse_history_case(valid, start, end) for start, end in bounds]


def case_format_quotes_dupes():
    item = {
        "symbol": "510300",
        "name": "沪深300ETF",
        "latest_price": 1.0,
        "change_pct": 0.1,
        "volume": 100,
        "provider_discount_rate": None,
        "market_date": "2026-09-18",
        "quote_time": "2026-09-18T15:00:00+08:00",
        "data_quality": [],
        "source_type": "market_quote",
        "content_status": "summary",
    }
    return data.format_quotes_for_llm(
        [item],
        ["510300", "510300"],
        ["510500", "510500"],
        "S",
        "2026-09-18T00:00:00+00:00",
        ["w1"],
    )


def case_utils_time_forms():
    outputs = []
    for value in TIME_INPUTS + [20260916]:
        stamp = data._time(value)
        outputs.append(stamp.isoformat() if stamp else None)
    return outputs


def case_utils_date_forms():
    return [capture(lambda value=value: data._date(value)) for value in DATE_INPUTS]


TIME_INPUTS_2 = [
    "2026-09-16T08",
    "20260916T08",
    "2026-09-16t08:00:00",
    "2026-09-16_08:00:00",
    "2026-09-16T08Z",
    "2026-09-16T080000",
    "2026-09-16T8:00:00",
    "2026-09-16 08:00:00+08",
    "2026-09-16T00:00:00+0800",
    "2026-09-16 08:00:00.5",
    "2026-09-16T08:00:00.123456789",
    "2026-09-16T08:00:00+08:00:30",
]


def case_research_page_dict_lists():
    return _raw_research(
        [
            "research_page_dict_lists_initial.json",
            "research_page_dict_lists_page1.json",
            "research_page_dict_lists_page2.json",
        ]
    )


def case_research_page_list_x():
    return _raw_research(
        [
            "research_page_list_x_initial.json",
            "research_page_list_x_page1.json",
            "research_page_list_x_page2.json",
        ]
    )


def case_research_page_empty_dict():
    return _raw_research(
        [
            "research_page_empty_dict_initial.json",
            "research_page_empty_dict_page1.json",
            "research_page_empty_dict_page2.json",
        ]
    )


def case_research_index_field():
    return _raw_research(
        [
            "research_index_field_initial.json",
            "research_index_field_page1.json",
            "research_index_field_page2.json",
        ]
    )


def case_research_bigint():
    return _raw_research(["research_bigint_initial.json", "research_bigint_page1.json"])


def case_research_precision_edges():
    return _raw_research(
        ["research_precision_edges_initial.json", "research_precision_edges_page1.json"]
    )


def case_fast_news_empty_object():
    return _raw_news("fast_news_empty_object.json", "")


def case_fast_news_dict_lists():
    return _raw_news("fast_news_dict_lists.json", "")


def case_stock_news_numeric_title():
    return _raw_stock_news("stock_news_numeric_title.txt")


def case_stock_news_numeric_code():
    return _raw_stock_news("stock_news_numeric_code.txt")


def case_notice_columns_string():
    return _raw_disclosures(
        [
            "notice_columns_string_initial.json",
            "notice_columns_string_page1.json",
            "notice_columns_string_page2.json",
        ],
        "company",
    )


def case_notice_ann_type_int():
    return _raw_disclosures(
        ["notice_ann_type_int_initial.json", "notice_ann_type_int_page1.json"], "company"
    )


def case_notice_ann_type_missing():
    return _raw_disclosures(
        ["notice_ann_type_missing_initial.json", "notice_ann_type_missing_page1.json"],
        "company",
    )


def case_notice_codes_dict():
    return _raw_disclosures(
        ["notice_codes_dict_initial.json", "notice_codes_dict_page1.json"], "company"
    )


def case_notice_codes_cols_missing():
    return _raw_disclosures(
        [
            "notice_codes_cols_missing_initial.json",
            "notice_codes_cols_missing_page1.json",
        ],
        "company",
    )


def case_notice_hits_fraction():
    return _raw_disclosures(
        [
            "notice_hits_fraction_initial.json",
            "notice_hits_fraction_page1.json",
            "notice_hits_fraction_page2.json",
        ],
        "company",
    )


def case_notice_hits_negative():
    return _raw_disclosures(["notice_hits_negative_initial.json"], "company")


def case_fund_dict_lists():
    return _raw_fund("fund_dict_lists.json")


def case_fund_mixed_dates():
    return _raw_fund("fund_mixed_dates.json")


def case_quotes_fullwidth_fields():
    return _raw_quotes("quotes_fullwidth_fields.gbk", ["510300"])


def case_format_quotes_empty_date():
    def item(symbol, date):
        return {
            "symbol": symbol,
            "name": "N",
            "latest_price": None,
            "change_pct": None,
            "volume": None,
            "provider_discount_rate": None,
            "market_date": date,
            "quote_time": None,
            "data_quality": [],
            "source_type": "market_quote",
            "content_status": "summary",
        }

    return data.format_quotes_for_llm(
        [item("510300", ""), item("510500", None)],
        ["510500", "510300"],
        [],
        "S",
        "F",
        [],
    )


def case_utils_time_forms_2():
    outputs = []
    for value in TIME_INPUTS_2:
        stamp = data._time(value)
        outputs.append(stamp.isoformat() if stamp else None)
    return outputs


def _calendar_index_case(values):
    frame = pd.DataFrame({"trade_date": values})
    with patch.object(data, "_call", return_value=frame), patched_now(
        datetime.datetime(2026, 9, 17, tzinfo=UTC)
    ):
        return capture(lambda: [stamp.isoformat() for stamp in data.get_calendar()])


def case_calendar_nonmidnight():
    return _calendar_index_case(
        [pd.Timestamp("2026-09-16 09:30:00"), pd.Timestamp("2026-09-16 15:00:00")]
    )


def case_calendar_tzaware():
    return _calendar_index_case(
        [
            pd.Timestamp("2026-09-16 09:30:00", tz="Asia/Shanghai"),
            pd.Timestamp("2026-09-16 15:00:00", tz="Asia/Shanghai"),
        ]
    )


def case_calendar_int_dates():
    return _calendar_index_case([20260916, 1726444800000000000])


def case_history_integer_strings():
    return _raw_history("etf_history_integer.json")


def case_parse_history_integer_strings():
    return _parse_history_case(
        [["2024-01-02", "10", "11", "12", "9", "100"]], "2024-01-01", "2024-01-03"
    )


def case_parse_history_date_forms():
    return _parse_history_case(
        [
            ["2024/01/02", "10.0", "11.0", "12.0", "9.0", "100.0"],
            ["2024/01/03", "10.5", "11.5", "12.5", "9.5", "101.0"],
        ],
        "2024-01-01",
        "2024-01-05",
    )


def case_parse_history_bound_forms():
    payload = [["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"]]
    bounds = [
        ("2024-1-2", "2024-1-3"),
        ("2024/01/02", "2024/01/03"),
        ("2024-01-02 12", "2024-01-03"),
        ("2024-01-02 12:00:00,5", "2024-01-03"),
        ("20240102T120000", "2024-01-03"),
        ("2024-01-02 08:00:00+08:00", "2024-01-03"),
        ("2024-01-02 24:00:00", "2024-01-03"),
        ("2024-01-02 00:00:00.000", "2024-01-03"),
        ("2024-01-02", "2024-01-03 00:00:00"),
    ]
    return [_parse_history_case(payload, start, end) for start, end in bounds]


def _calendar_payload_case(payload):
    wrapper = 'var klc_td_sh="' + payload + '";'
    with with_ak_module(
        ak.tool.trade_date_hist, [("text", wrapper)]
    ), patched_now(datetime.datetime(2026, 9, 17, tzinfo=UTC)):
        return capture(
            lambda: [day.strftime("%Y-%m-%d") for day in data.get_calendar()]
        )


def case_calendar_malformed_truncated():
    return _calendar_payload_case("LC/j8CI9C/")


def case_calendar_malformed_illegal_char():
    return _calendar_payload_case("LC/j8CI9C/ZA#AAADAAW")


def case_calendar_malformed_undefined():
    return _calendar_payload_case("LC/")


def case_calendar_malformed_wrong_dispatch():
    return _calendar_payload_case("AAAA")


def case_parse_history_month_names():
    return _parse_history_case(
        [
            ["Jan 2 2024", "10.0", "11.0", "12.0", "9.0", "100.0"],
            ["Jan 3 2024", "10.5", "11.5", "12.5", "9.5", "101.0"],
        ],
        "2024-01-01",
        "2024-01-05",
    )


def case_parse_history_short_years():
    return _parse_history_case(
        [
            ["24-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"],
            ["24-01-03", "10.5", "11.5", "12.5", "9.5", "101.0"],
        ],
        "2002-01-01",
        "2003-12-31",
    )


def case_parse_history_short_years_mdy():
    return _parse_history_case(
        [
            ["02-01-24", "10.0", "11.0", "12.0", "9.0", "100.0"],
            ["12-31-24", "10.5", "11.5", "12.5", "9.5", "101.0"],
        ],
        "2024-01-01",
        "2024-12-31",
    )


def case_parse_history_bound_month_names():
    payload = [["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"]]
    bounds = [
        ("Jan 2 2024", "Jan 3 2024"),
        ("2-Jan-2024", "3-Jan-2024"),
        ("Jan 1 2024", "Jan 5 2024"),
    ]
    return [_parse_history_case(payload, start, end) for start, end in bounds]


def case_parse_history_format_mismatch_slash_dash():
    return _parse_history_case(
        [
            ["2024/01/02", "10.0", "11.0", "12.0", "9.0", "100.0"],
            ["2024-1-3", "10.5", "11.5", "12.5", "9.5", "101.0"],
        ],
        "2024-01-01",
        "2024-01-05",
    )


def case_parse_history_format_mismatch_month_order():
    return _parse_history_case(
        [
            ["Jan 2 2024", "10.0", "11.0", "12.0", "9.0", "100.0"],
            ["2 Jan 2024", "10.5", "11.5", "12.5", "9.5", "101.0"],
        ],
        "2024-01-01",
        "2024-01-05",
    )


def case_parse_history_format_extra_time():
    return _parse_history_case(
        [
            ["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"],
            ["2024-01-03 12:00:00", "10.5", "11.5", "12.5", "9.5", "101.0"],
        ],
        "2024-01-01",
        "2024-01-05",
    )


def case_parse_history_format_consistent_nonpadded():
    return _parse_history_case(
        [
            ["2024-1-3", "10.0", "11.0", "12.0", "9.0", "100.0"],
            ["2024-1-4", "10.5", "11.5", "12.5", "9.5", "101.0"],
        ],
        "2024-01-01",
        "2024-01-05",
    )


def case_parse_history_format_leading_null():
    return _parse_history_case(
        [
            [None, "10.0", "11.0", "12.0", "9.0", "100.0"],
            ["2024/01/02", "10.5", "11.5", "12.5", "9.5", "101.0"],
            ["2024-01-03", "10.5", "11.5", "12.5", "9.5", "102.0"],
        ],
        "2024-01-01",
        "2024-01-05",
    )


def case_history_mixed_int_volume():
    return _raw_history("etf_history_mixed.json")


def case_parse_history_mixed_int_volume():
    return _parse_history_case(
        [["2024-01-02", "1.0", "1.1", "1.2", "0.9", "100"]],
        "2024-01-01",
        "2024-01-03",
    )


def case_alloc_integer_history_mixed():
    def configure(market):
        slopes = {symbol: -0.1 for symbol in data.ETF_UNIVERSE}
        slopes.update({"513100": 1.0, "512480": 0.8, "510500": 0.6})
        calendar = market.calendar
        frames = {}
        for symbol in data.ETF_UNIVERSE:
            values = [100 + slopes[symbol] * index for index in range(len(calendar))]
            frames[symbol] = pd.DataFrame(
                {
                    "Open": [value + 0.25 for value in values],
                    "High": [value + 1.5 for value in values],
                    "Low": [value - 1.25 for value in values],
                    "Close": [value + 0.75 for value in values],
                    "Volume": [1000 + index for index in range(len(calendar))],
                },
                index=calendar,
            )
        market.frames = frames

    return run_allocation(
        datetime.datetime(2026, 9, 21, 18, tzinfo=MARKET_TZ), configure
    )


def case_research_numeric_unicode_digits():
    return _raw_research(
        ["research_unicode_digits_initial.json", "research_unicode_digits_page1.json"]
    )


def case_research_precision_ties_extended():
    return _raw_research(
        ["research_precision_ties_initial.json", "research_precision_ties_page1.json"]
    )


def case_calendar_quoted_payload():
    return _calendar_payload_case(
        'LC/j"CI9C/ZAAAAAAAAAAAAAAAEAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAACA'
    )


def case_fast_news_empty_dict_lists():
    return _raw_news("fast_news_empty_dict_lists.json", "")


def case_research_empty_dict_lists():
    return _raw_research(
        ["research_empty_dict_lists_initial.json", "research_empty_dict_lists_page1.json"]
    )


def _ph_dates(dates, start="2024-01-01", end="2024-01-05"):
    rows = [
        [date, "10.0", "11.0", "12.0", "9.0", "100.0"]
        if index == 0
        else [date, "10.5", "11.5", "12.5", "9.5", "101.0"]
        for index, date in enumerate(dates)
    ]
    return _parse_history_case(rows, start, end)


def case_parse_history_full_month_names():
    return _ph_dates(["January 2, 2024", "January 3, 2024"])


def case_parse_history_full_month_nocomma():
    return _ph_dates(["January 2 2024", "January 3 2024"])


def case_parse_history_full_month_time():
    return _ph_dates(["January 2, 2024 00:00:00", "January 3, 2024 00:00:00"])


def case_parse_history_abbr_dot():
    return _ph_dates(["Jan. 2 2024", "Jan. 3 2024"])


def case_parse_history_mdy_4digit_year():
    return _ph_dates(["02/01/2024", "03/01/2024"], "2024-01-01", "2024-12-31")


def case_parse_history_rfc2822():
    return _ph_dates(["Tue, 02 Jan 2024 00:00:00", "Wed, 03 Jan 2024 00:00:00"])


def case_parse_history_tz_naive_mismatch():
    return _ph_dates(["2024-01-02T00:00:00+08:00", "2024-01-03"])


def case_parse_history_month_time_mismatch():
    return _ph_dates(["Jan 2 2024", "Jan 3 2024 00:00:00"])


def case_calendar_index_mixed_formats():
    return _calendar_index_case(["2024-01-02", "2024/01/03"])


def case_calendar_index_tz_naive():
    return _calendar_index_case(["2024-01-02T00:00:00+08:00", "2024-01-03"])


def case_calendar_index_mixed_offsets():
    return _calendar_index_case(
        ["2024-01-02T00:00:00+05:30", "2024-01-03T00:00:00+08:00"]
    )


def case_calendar_index_full_month():
    return _calendar_index_case(["January 2, 2024"])


def case_calendar_index_jan():
    return _calendar_index_case(["Jan 2 2024", "Jan 3 2024"])


def case_calendar_index_short_year():
    return _calendar_index_case(["24-01-02"])


def case_calendar_index_nanoseconds():
    return _calendar_index_case(["2024-01-02T00:00:00.123456789Z"])


DISPATCH = {name: globals()["case_" + name] for name in CASES}


def python_outputs():
    outputs = {}
    for name in CASES:
        outputs[name] = DISPATCH[name]()
        if name in ("screen_ok", "screen_quote_failure"):
            result = outputs[name]
            if isinstance(result, dict) and "snapshot_id" in result and result.get("_snapshot"):
                STORE_CHECKS.append(result)
    return outputs


def check_store_hash(results):
    checked = 0
    for result in results:
        snapshot = result.get("_snapshot")
        if not snapshot or not result.get("snapshot_id"):
            continue
        with tempfile.TemporaryDirectory() as tmp:
            store = Store(Path(tmp))
            try:
                assert store.save_snapshot(snapshot) == result["snapshot_id"]
            finally:
                store.close()
        checked += 1
    return checked


def dumps_line(case, output):
    line = {"id": case, "output": output}
    try:
        return json.dumps(line, ensure_ascii=False, separators=(",", ":"), allow_nan=False)
    except TypeError:
        return json.dumps(line, ensure_ascii=False, separators=(",", ":"), allow_nan=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--rust-bin", default=str(CRATE / "target" / "debug" / "data-driver.exe"))
    parser.add_argument("--write-golden", action="store_true")
    parser.add_argument("--no-store-check", action="store_true")
    args = parser.parse_args()

    outputs = python_outputs()
    store_checked = 0 if args.no_store_check else check_store_hash(STORE_CHECKS)
    golden_lines = [dumps_line(name, outputs[name]) for name in CASES]

    rust = subprocess.run(
        [args.rust_bin, "all"], capture_output=True, text=True, encoding="utf-8", check=False
    )
    if rust.returncode != 0:
        print("rust driver failed:", rust.returncode, rust.stderr)
        return 2
    rust_lines = [line for line in rust.stdout.splitlines() if line.strip()]
    rust_by_id = {}
    for line in rust_lines:
        parsed = json.loads(line)
        rust_by_id[parsed["id"]] = line

    mismatches = []
    for name, expected in zip(CASES, golden_lines):
        actual = rust_by_id.get(name)
        if actual is None:
            mismatches.append((name, "missing from rust output"))
        elif actual != expected:
            mismatches.append((name, "diff"))
    extra = set(rust_by_id) - set(CASES)
    if extra:
        mismatches.append(("extra", sorted(extra)))

    if args.write_golden:
        GOLDEN.parent.mkdir(parents=True, exist_ok=True)
        GOLDEN.write_text("\n".join(golden_lines) + "\n", encoding="utf-8")

    ok = sum(1 for name in CASES if name not in [m[0] for m in mismatches])
    errors = sum(1 for name in CASES if "error" in outputs[name])
    print(f"cases: {len(CASES)}; ok: {ok}; mismatches: {len(mismatches)}; errors: {errors}")
    print(f"store_hash_checked: {store_checked}; golden_lines: {len(golden_lines)}")
    for name, reason in mismatches:
        print(f"MISMATCH {name}: {reason}")
        if reason == "diff":
            expected = golden_lines[CASES.index(name)]
            actual = rust_by_id.get(name, "")
            print("  py:", expected[:600])
            print("  rs:", actual[:600])
    return 0 if not mismatches else 1


if __name__ == "__main__":
    sys.exit(main())
