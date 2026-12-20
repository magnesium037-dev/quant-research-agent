#!/usr/bin/env python3
"""Generate `tests/fixtures/cases.json` for the qagent-backtest differential.

Every case is concrete synthetic market data (no network, no real quotes). `differential.py`
runs the original Python `qagent.backtest` on the same cases and records the golden output;
the Rust `backtest-driver` must reproduce it.

Usage (from the repo root):
  .venv/Scripts/python.exe rust/qagent-backtest/tests/make_fixtures.py
"""

from __future__ import annotations

import json
from datetime import date, datetime, timedelta, timezone
from pathlib import Path

import numpy as np
import pandas as pd

HERE = Path(__file__).resolve().parent
FIXTURES = HERE / "fixtures" / "cases.json"
TZ8 = timezone(timedelta(hours=8))
NOW = "2024-02-01T15:00:00+08:00"
OHLCV = ["Open", "High", "Low", "Close", "Volume"]
NAN = "NaN"


def iso(d):
    return d.strftime("%Y-%m-%d")


def calendar(start="2023-10-01", end="2024-03-01", drop=()):
    dates = pd.bdate_range(start, end)
    if drop:
        dates = dates.difference(pd.DatetimeIndex([pd.Timestamp(x) for x in drop]))
    return [iso(d) for d in dates]


def expected_dates(cal, start, end, lookback, now=NOW):
    first, last = date.fromisoformat(start), date.fromisoformat(end)
    now_dt = datetime.fromisoformat(now).astimezone(TZ8)
    last = min(last, (now_dt.date() - timedelta(days=1)))
    dates = [date.fromisoformat(d) for d in cal]
    evaluation = [d for d in dates if first <= d <= last]
    pos = dates.index(evaluation[0])
    endpos = dates.index(evaluation[-1])
    return [iso(d) for d in dates[pos - lookback - 1 : endpos + 1]]


def frame_spec(dates, columns, values):
    return {"dates": dates, "columns": columns, "values": values}


def history_spec(start, end, lookback=20, now=NOW, cal=None, base=10.0, step=0.01,
                 close_override=None, open_override=None, volume=1000.0, attrs=None,
                 columns=None, values_fn=None):
    """Linear OHLCV history over the `expected` sessions of `cal`."""
    cal = cal if cal is not None else calendar()
    dates = expected_dates(cal, start, end, lookback, now)
    n = len(dates)
    value = np.arange(n) * step + base
    close = np.asarray(close_override if close_override is not None else value, dtype=float)
    opening = np.asarray(open_override if open_override is not None else close, dtype=float)
    if values_fn is not None:
        rows = values_fn(dates, close, opening)
    else:
        rows = [
            [float(opening[i]), float(max(opening[i], close[i]) + 0.1), float(min(opening[i], close[i]) - 0.1), float(close[i]), float(volume)]
            for i in range(n)
        ]
    cols = columns or OHLCV
    return {"index": {"kind": "datetime", "values": dates}, "columns": cols, "values": rows, "attrs": attrs or {}}


def run_case(name, symbols, start, end, lookback=60, top_k=2, rebalance="weekly",
             initial_cash=100000, calendar_spec=None, histories=None, store=False,
             runs=None, now=NOW, extra_provider=None):
    return {
        "name": name, "kind": "run", "now": now,
        "symbols": symbols, "start": start, "end": end,
        "lookback": lookback, "top_k": top_k, "rebalance": rebalance,
        "initial_cash": initial_cash, "store": store,
        "runs": runs or [{}],
        "provider": {
            "calendar": calendar_spec or {"kind": "datetime", "values": calendar()},
            "histories": histories or {},
            **(extra_provider or {}),
        },
    }


def both_histories(cal, symbols, start, end, lookback, now=NOW, **kwargs):
    return {s: history_spec(start, end, lookback, now, cal=cal, base=10.0 + i * 0.0, **kwargs)
            for i, s in enumerate(sorted(symbols))}


def build_cases():
    cases = []
    # ------------------------------------------------------------------ simulate
    days4 = ["2024-01-01", "2024-01-02", "2024-01-03", "2024-01-04"]
    cases.append({
        "name": "sim_shared_cash_next_open_sell_before_buy_and_cost", "kind": "simulate",
        "close": frame_spec(days4, ["a", "b"], [[10, 10]] * 4),
        "opening": frame_spec(days4, ["a", "b"], [[10, 10]] * 4),
        "targets": frame_spec(days4, ["a", "b"], [[NAN, NAN], [.99, 0], [0, .99], [0, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_gap_uses_prior_close_quantity_and_partial_fill", "kind": "simulate",
        "close": frame_spec(["2024-01-01", "2024-01-02"], ["a", "b"], [[10, 10], [20, 10]]),
        "opening": frame_spec(["2024-01-01", "2024-01-02"], ["a", "b"], [[10, 10], [20, 10]]),
        "targets": frame_spec(["2024-01-01", "2024-01-02"], ["a", "b"], [[NAN, NAN], [.99, 0]]),
        "initial_cash": 100, "fee": .001,
    })
    d2 = ["2024-01-01", "2024-01-02"]
    for fee in (0.0, 0.0005):
        cases.append({
            "name": f"sim_equal_weight_fee_{str(fee).replace('.', '_')}", "kind": "simulate",
            "close": frame_spec(d2, ["a", "b"], [[10, 10], [10.5, 11.5]]),
            "opening": frame_spec(d2, ["a", "b"], [[10, 10], [10.5, 11.5]]),
            "targets": frame_spec(d2, ["a", "b"], [[NAN, NAN], [.5, .5]]),
            "initial_cash": 1000, "fee": fee,
        })
    cases.append({
        "name": "sim_partial_nan_target_row", "kind": "simulate",
        "close": frame_spec(days4, ["a", "b"], [[10, 10], [10, 10], [10.5, 9.5], [10.5, 9.5]]),
        "opening": frame_spec(days4, ["a", "b"], [[10, 10], [10, 10], [10.5, 9.5], [10.5, 9.5]]),
        "targets": frame_spec(days4, ["a", "b"], [[NAN, NAN], [.5, NAN], [0, 0], [0, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_row0_target_ignored_prior_close_valuation", "kind": "simulate",
        "close": frame_spec(days4, ["a", "b"], [[10, 10], [10, 10], [10, 10], [10, 10]]),
        "opening": frame_spec(days4, ["a", "b"], [[10, 10], [10, 10], [10, 10], [10, 10]]),
        "targets": frame_spec(days4, ["a", "b"], [[.5, .5], [.5, .5], [0, 0], [0, 0]]),
        "initial_cash": 100.5, "fee": .0005,
    })
    cases.append({
        "name": "sim_gap_open_differs_from_close", "kind": "simulate",
        "close": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a", "b"],
                            [[10, 10], [9, 9], [9.5, 9.5]]),
        "opening": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a", "b"],
                              [[10, 10], [8, 9], [9.5, 9.5]]),
        "targets": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a", "b"],
                              [[NAN, NAN], [.99, 0], [0, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_no_orders_all_cash", "kind": "simulate",
        "close": frame_spec(d2, ["a", "b"], [[10, 10], [10, 10]]),
        "opening": frame_spec(d2, ["a", "b"], [[10, 10], [10, 10]]),
        "targets": frame_spec(d2, ["a", "b"], [[NAN, NAN], [0, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_missing_target_row_nan", "kind": "simulate",
        "close": frame_spec(d2, ["a", "b"], [[10, 10], [10, 10]]),
        "opening": frame_spec(d2, ["a", "b"], [[10, 10], [10, 10]]),
        "targets": frame_spec(d2, ["a", "b"], [[NAN, NAN], [NAN, NAN]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_single_row_zero_division_error", "kind": "simulate",
        "close": frame_spec(["2024-01-01"], ["a", "b"], [[10, 10]]),
        "opening": frame_spec(["2024-01-01"], ["a", "b"], [[10, 10]]),
        "targets": frame_spec(["2024-01-01"], ["a", "b"], [[NAN, NAN]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_sell_before_buy_gap_switch", "kind": "simulate",
        "close": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a", "b"],
                            [[10, 10], [11, 10], [11, 10]]),
        "opening": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a", "b"],
                              [[10, 10], [11, 10], [11, 10]]),
        "targets": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a", "b"],
                              [[NAN, NAN], [.99, 0], [0, .99]]),
        "initial_cash": 100, "fee": .0005,
    })

    # ------------------------------------------------------------------ split
    cases.append({"name": "split_index_boundaries", "kind": "split",
                  "ns": list(range(4, 21)) + [50, 70, 100, 101, 500, 1000, 1250]})

    # ------------------------------------------------------------------ run: public scenarios
    cal = calendar()
    public_hist = both_histories(cal, ["510300", "510500"], "2024-01-01", "2024-01-31", 20)
    public_args = dict(symbols=["510300", "510500"], start="2024-01-01", end="2024-01-31",
                       lookback=20, rebalance="daily")
    cases.append(run_case("run_public_no_store", calendar_spec={"kind": "datetime", "values": cal},
                          histories=public_hist, **public_args))
    cases.append(run_case("run_public_store_repeat", calendar_spec={"kind": "datetime", "values": cal},
                          histories=public_hist, store=True, runs=[{}, {}], **public_args))
    cases.append(run_case("run_public_store_float_cash", calendar_spec={"kind": "datetime", "values": cal},
                          histories=public_hist, store=True, initial_cash=100000.0, **public_args))
    cases.append(run_case("run_public_no_store_float_cash", calendar_spec={"kind": "datetime", "values": cal},
                          histories=public_hist, initial_cash=100000.0, **public_args))

    # attrs with unicode + extra keys (metadata affects the snapshot hash; keys sorted)
    attrs_hist = both_histories(cal, ["510300", "510500"], "2024-01-01", "2024-01-31", 20)
    attrs_hist["510300"]["attrs"] = {"source": "合成 fixture source 中文", "fetched_at": "2024-01-31T15:00:00+08:00",
                                     "adjust": "hfq", "symbol": "510300", "note": "α/β", "z": 1}
    attrs_hist["510500"]["attrs"] = {"source": "AKShare/fund_etf_hist_em", "fetched_at": "2024-01-31T15:00:00+08:00",
                                     "adjust": "hfq", "symbol": "510500", "b": True, "a": None}
    cases.append(run_case("run_attrs_unicode_store", calendar_spec={"kind": "datetime", "values": cal},
                          histories=attrs_hist, store=True, **public_args))

    # ------------------------------------------------------------------ run: short week / negative momentum
    short_cal = calendar(drop=["2024-01-05"])
    neg_hist = {}
    for symbol in ("510300", "510500"):
        spec = history_spec("2024-01-01", "2024-01-31", 20, cal=short_cal)
        n = len(spec["values"])
        for i, row in enumerate(spec["values"]):
            val = 30.0 - i * 0.02
            spec["values"][i] = [val, val + 0.1, val - 0.1, val, 1000.0]
        neg_hist[symbol] = spec
    cases.append(run_case("run_short_week_negative_momentum", symbols=["510300", "510500"],
                          start="2024-01-01", end="2024-01-31", lookback=20, top_k=2,
                          rebalance="weekly", calendar_spec={"kind": "datetime", "values": short_cal},
                          histories=neg_hist))

    # ------------------------------------------------------------------ run: supported lookbacks + tie break / fixed slots
    long_cal = calendar("2023-01-01", "2024-06-01")
    for lookback in (20, 60, 120):
        hist = both_histories(long_cal, ["510300", "510500"], "2024-01-01", "2024-02-29", lookback)
        cases.append(run_case(f"run_lookback_{lookback}_tie_break", symbols=["510300", "510500"],
                              start="2024-01-01", end="2024-02-29", lookback=lookback, top_k=1,
                              rebalance="daily", calendar_spec={"kind": "datetime", "values": long_cal},
                              histories=hist))

    # ------------------------------------------------------------------ run: 70/30 split boundaries
    for start, label in (("2024-01-26", "eval4"), ("2024-01-25", "eval5"), ("2024-01-23", "eval7"),
                         ("2024-01-18", "eval10"), ("2024-01-04", "eval20")):
        hist = both_histories(cal, ["510300", "510500"], start, "2024-01-31", 20)
        cases.append(run_case(f"run_split_{label}", symbols=["510300", "510500"], start=start,
                              end="2024-01-31", lookback=20, rebalance="daily",
                              calendar_spec={"kind": "datetime", "values": cal}, histories=hist))

    # ------------------------------------------------------------------ run: end truncation / calendar failures
    trunc_hist = both_histories(cal, ["510300", "510500"], "2024-01-01", "2024-01-31", 20,
                                now="2024-01-15T15:00:00+08:00")
    cases.append(run_case("run_end_truncated_by_yesterday", symbols=["510300", "510500"],
                          start="2024-01-01", end="2024-01-31", lookback=20, rebalance="daily",
                          now="2024-01-15T15:00:00+08:00",
                          calendar_spec={"kind": "datetime", "values": cal}, histories=trunc_hist))
    cal_until_jan31 = calendar("2023-10-01", "2024-01-31")
    h_until = both_histories(cal_until_jan31, ["510300", "510500"], "2024-01-01", "2024-01-31", 20)
    cases.append(run_case("run_end_equals_yesterday_no_next_session", symbols=["510300", "510500"],
                          start="2024-01-01", end="2024-01-31", lookback=20, rebalance="daily",
                          calendar_spec={"kind": "datetime", "values": cal_until_jan31},
                          histories=h_until))
    cal_after = calendar("2024-01-02", "2024-03-01")
    cases.append(run_case("run_calendar_starts_after_start", symbols=["510300", "510500"],
                          start="2024-01-01", end="2024-01-31", lookback=20, rebalance="daily",
                          calendar_spec={"kind": "datetime", "values": cal_after}, histories={}))
    cases.append(run_case("run_fewer_than_4_sessions", symbols=["510300", "510500"],
                          start="2024-01-29", end="2024-01-31", lookback=20, rebalance="daily",
                          calendar_spec={"kind": "datetime", "values": cal}, histories={}))
    cal_short = calendar("2024-01-01", "2024-03-01")
    cases.append(run_case("run_insufficient_warmup_store_failed", symbols=["510300", "510500"],
                          start="2024-01-01", end="2024-01-31", lookback=20, rebalance="daily",
                          store=True, calendar_spec={"kind": "datetime", "values": cal_short},
                          histories={}))
    # invalid calendar shapes (all -> same coverage message, no history calls)
    base_dates = cal[:5]
    dup = [base_dates[0], base_dates[0], base_dates[1], base_dates[2], base_dates[3]]
    nonmono = [base_dates[1], base_dates[0], base_dates[2], base_dates[3], base_dates[4]]
    nonmid = ["2024-01-02T09:30:00", "2024-01-03T09:30:00", "2024-01-04T09:30:00", "2024-01-05T09:30:00", "2024-01-08T09:30:00"]
    tz = ["2024-01-02T00:00:00+08:00", "2024-01-03T00:00:00+08:00", "2024-01-04T00:00:00+08:00", "2024-01-05T00:00:00+08:00", "2024-01-08T00:00:00+08:00"]
    nat = ["NaT", "2024-01-03", "2024-01-04", "2024-01-05", "2024-01-08"]
    for label, spec in (
        ("not_datetime_index", {"kind": "not_datetime_index", "values": base_dates}),
        ("empty", {"kind": "datetime", "values": []}),
        ("duplicate", {"kind": "datetime", "values": dup}),
        ("non_monotonic", {"kind": "datetime", "values": nonmono}),
        ("non_midnight", {"kind": "datetime", "values": nonmid}),
        ("tz_aware", {"kind": "datetime", "values": tz}),
        ("nat", {"kind": "datetime", "values": nat}),
    ):
        cases.append(run_case(f"run_calendar_invalid_{label}", symbols=["510300", "510500"],
                              start="2024-01-01", end="2024-01-31", lookback=20, rebalance="daily",
                              calendar_spec=spec, histories={}))

    # ------------------------------------------------------------------ run: parameter validation
    def bad(name, **overrides):
        case = run_case(name, symbols=["510300", "510500"], start="2024-01-01", end="2024-01-31",
                        lookback=20, rebalance="daily", calendar_spec={"kind": "datetime", "values": cal},
                        histories={})
        case.update(overrides)
        return case

    cases.append(bad("run_bad_symbols_single", symbols=["510300"]))
    cases.append(bad("run_bad_symbols_format", symbols=["51030", "510300"]))
    cases.append(bad("run_bad_symbols_duplicate", symbols=["510300", "510300"]))
    cases.append(bad("run_bad_symbols_too_many", symbols=[f"{500000 + i}" for i in range(21)]))
    cases.append(bad("run_bad_lookback_range", lookback=30))
    cases.append(bad("run_bad_lookback_zero", lookback=0))
    cases.append(bad("run_bad_topk_range", top_k=3))
    cases.append(bad("run_bad_topk_zero", top_k=0))
    cases.append(bad("run_bad_rebalance", rebalance="month"))
    cases.append(bad("run_bad_cash_zero", initial_cash=0))
    cases.append(bad("run_bad_cash_negative", initial_cash=-5))
    cases.append(bad("run_bad_cash_float_zero", initial_cash=0.0))
    cases.append(bad("run_bad_cash_nan", initial_cash="NaN", store=False))
    cases.append(bad("run_bad_cash_inf", initial_cash="Infinity", store=False))
    cases.append(bad("run_bad_cash_nan_store", initial_cash="NaN", store=True))
    cases.append(bad("run_bad_start_after_end", start="2024-02-01", end="2024-01-31"))
    cases.append(bad("run_bad_start_format", start="2024/01/01"))
    cases.append(bad("run_bad_start_day", start="2024-02-30"))
    cases.append(bad("run_bad_rebalance_beats_calendar", rebalance="month",
                     calendar_spec={"kind": "datetime", "values": []}))
    cases.append(bad("run_huge_initial_cash_overflow", initial_cash=10 ** 400))
    # compact ISO date accepted; parameters keep the original strings (also tests expected/calls)
    compact_hist = both_histories(cal, ["510300", "510500"], "2024-01-01", "2024-01-31", 20)
    cases.append(run_case("run_compact_iso_dates_ok", symbols=["510300", "510500"],
                          start="20240101", end="20240131", lookback=20, rebalance="daily",
                          calendar_spec={"kind": "datetime", "values": cal}, histories=compact_hist))

    # ------------------------------------------------------------------ run: history failures
    valid_hist = both_histories(cal, ["510300", "510500"], "2024-01-01", "2024-01-31", 20)

    def hist_case(name, mutate, store=False):
        histories = {s: json.loads(json.dumps(spec)) for s, spec in valid_hist.items()}
        mutate(histories)
        return run_case(name, symbols=["510300", "510500"], start="2024-01-01", end="2024-01-31",
                        lookback=20, rebalance="daily", store=store,
                        calendar_spec={"kind": "datetime", "values": cal}, histories=histories)

    def provider_error(histories):
        histories["510500"] = {"error": {"class": "ValueError",
                                         "message": "AKShare fund_etf_hist_em failed (ConnectionError); no data available"}}
    cases.append(hist_case("run_history_provider_error_store_failed", provider_error, store=True))

    def missing_row(histories):
        spec = histories["510500"]
        spec["index"]["values"] = spec["index"]["values"][1:]
        spec["values"] = spec["values"][1:]
    cases.append(hist_case("run_history_missing_first_row_store_failed", missing_row, store=True))

    def missing_middle(histories):
        spec = histories["510300"]
        del spec["index"]["values"][10]
        del spec["values"][10]
    cases.append(hist_case("run_history_missing_middle_row", missing_middle))

    def zero_volume(histories):
        histories["510300"]["values"][0][4] = 0.0
    cases.append(hist_case("run_history_zero_volume_store_failed", zero_volume, store=True))

    def high_zero(histories):
        histories["510300"]["values"][0][1] = 0.0
    cases.append(hist_case("run_history_high_zero_store_failed", high_zero, store=True))

    def illegal_ohlc(histories):
        histories["510300"]["values"][0][1] = 5.0  # High below Close (10.0)
    cases.append(hist_case("run_history_illegal_ohlc", illegal_ohlc))

    def nan_price(histories):
        histories["510300"]["values"][0][2] = "NaN"  # Low NaN
    cases.append(hist_case("run_history_nan_price", nan_price))

    def missing_column(histories):
        spec = histories["510300"]
        spec["columns"] = ["Open", "High", "Low", "Close"]
        spec["values"] = [row[:4] for row in spec["values"]]
    cases.append(hist_case("run_history_missing_volume_column", missing_column))

    def duplicate_dates(histories):
        spec = histories["510300"]
        spec["index"]["values"][1] = spec["index"]["values"][0]
    cases.append(hist_case("run_history_duplicate_dates", duplicate_dates))

    def not_datetime_index(histories):
        histories["510300"]["index"] = {"kind": "not_datetime_index"}
    cases.append(hist_case("run_history_not_datetime_index", not_datetime_index))

    def permuted_extra_columns(histories):
        spec = histories["510300"]
        spec["columns"] = ["Volume", "Close", "Low", "High", "Open", "Extra"]
        spec["values"] = [[row[4], row[3], row[2], row[1], row[0], 999.0] for row in spec["values"]]
    cases.append(hist_case("run_history_permuted_extra_columns_store", permuted_extra_columns, store=True))

    # failure after the snapshot was saved: momentum overflows to inf at i=20
    over_hist = {}
    exp = expected_dates(cal, "2024-01-01", "2024-01-31", 20)
    n = len(exp)
    for symbol in ("510300", "510500"):
        rows = []
        for i in range(n):
            close = 10.0
            if i == 0:
                close = 1e-300
            elif i == 20:
                close = 1e300
            rows.append([close, close * 1.001, close * 0.999, close, 1000.0])
        over_hist[symbol] = {"index": {"kind": "datetime", "values": exp}, "columns": OHLCV,
                             "values": rows, "attrs": {}}
    cases.append(run_case("run_failure_after_snapshot_momentum_overflow_store", symbols=["510300", "510500"],
                          start="2024-01-01", end="2024-01-31", lookback=20, rebalance="daily",
                          store=True, calendar_spec={"kind": "datetime", "values": cal},
                          histories=over_hist))

    # ------------------------------------------------------------------ review F1: min_size=1e-8 (shares)
    cases.append({
        "name": "sim_min_size_buy_9_9e_9", "kind": "simulate",
        "close": frame_spec(d2, ["a0", "a1"], [[1e10, 10], [10, 10]]),
        "opening": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
        "targets": frame_spec(d2, ["a0", "a1"], [[NAN, NAN], [.99, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_min_size_sell_5e_9", "kind": "simulate",
        "close": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                            [[9.9e9, 10], [10, 10], [10, 10]]),
        "opening": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                              [[10, 10], [10, 10], [10, 10]]),
        "targets": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                              [[NAN, NAN], [.99, 0], [5e-10, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_tiny_cash_1e_9", "kind": "simulate",
        "close": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
        "opening": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
        "targets": frame_spec(d2, ["a0", "a1"], [[NAN, NAN], [.99, 0]]),
        "initial_cash": 1e-9, "fee": .0005,
    })
    cases.append({
        "name": "sim_min_size_boundary_9_9e9", "kind": "simulate",
        "close": frame_spec(d2, ["a0", "a1"], [[9.9e9, 10], [10, 10]]),
        "opening": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
        "targets": frame_spec(d2, ["a0", "a1"], [[NAN, NAN], [.99, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_min_size_just_below_9_900001e9", "kind": "simulate",
        "close": frame_spec(d2, ["a0", "a1"], [[9.900001e9, 10], [10, 10]]),
        "opening": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
        "targets": frame_spec(d2, ["a0", "a1"], [[NAN, NAN], [.99, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    # run: first evaluation day target is 5e-9 shares (previous close 1e13); rejected, and
    # later momentum is 0 so no other order fills.
    min_size_expected = expected_dates(cal, "2024-01-01", "2024-01-31", 20)
    min_size_close = [10.0] * len(min_size_expected)
    min_size_close[20] = 1e13
    min_size_hist = {
        s: history_spec("2024-01-01", "2024-01-31", 20, cal=cal, base=10.0, step=0.0,
                        close_override=min_size_close, open_override=min_size_close)
        for s in ("510300", "510500")
    }
    for store_flag, label in ((False, "run_min_size_prev_close_1e13_nostore"),
                              (True, "run_min_size_prev_close_1e13_store")):
        cases.append(run_case(label, symbols=["510300", "510500"], start="2024-01-01",
                              end="2024-01-31", lookback=20, rebalance="daily", store=store_flag,
                              calendar_spec={"kind": "datetime", "values": cal},
                              histories=min_size_hist))

    # ------------------------------------------------------------------ review F2: fillna_close / skipna
    cases.append({
        "name": "sim_nan_close_held_2rows", "kind": "simulate",
        "close": frame_spec(d2, ["a0", "a1"], [[10, 10], [NAN, 10]]),
        "opening": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
        "targets": frame_spec(d2, ["a0", "a1"], [[NAN, NAN], [.99, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_nan_close_mid_other_cols", "kind": "simulate",
        "close": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                            [[10, 10], [NAN, 10], [10, 10]]),
        "opening": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                              [[10, 10], [10, 10], [10, 10]]),
        "targets": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                              [[NAN, NAN], [.99, 0], [0, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_nan_close_final_held", "kind": "simulate",
        "close": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                            [[10, 10], [10.5, 10], [NAN, 10]]),
        "opening": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                              [[10, 10], [10, 10], [10, 10]]),
        "targets": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                              [[NAN, NAN], [.99, 0], [.99, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_nan_opening_2rows", "kind": "simulate",
        "close": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
        "opening": frame_spec(d2, ["a0", "a1"], [[10, 10], [NAN, 10]]),
        "targets": frame_spec(d2, ["a0", "a1"], [[NAN, NAN], [.99, 0]]),
        "initial_cash": 100, "fee": .0005,
    })

    # ------------------------------------------------------------------ review F3: >=8 columns grouped reductions
    eight = [f"s{i}" for i in range(8)]
    cases.append({
        "name": "sim_8col_hold_2rows", "kind": "simulate",
        "close": frame_spec(d2, eight, [[10] * 8, [10.1] * 8]),
        "opening": frame_spec(d2, eight, [[10] * 8, [10] * 8]),
        "targets": frame_spec(d2, eight, [[NAN] * 8, [0.125] * 8]),
        "initial_cash": 1000, "fee": .0005,
    })
    cols21 = [f"s{i}" for i in range(21)]
    cases.append({
        "name": "sim_21col_equal_weight", "kind": "simulate",
        "close": frame_spec(d2, cols21, [[10] * 21, [10.1] * 21]),
        "opening": frame_spec(d2, cols21, [[10] * 21, [10] * 21]),
        "targets": frame_spec(d2, cols21, [[NAN] * 21, [1 / 21] * 21]),
        "initial_cash": 1000, "fee": .0005,
    })
    for count in (8, 9, 10, 16, 20):
        symbols = [f"{510000 + i}" for i in range(count)]
        hist = {}
        for i, s in enumerate(symbols):
            hist[s] = history_spec("2024-01-01", "2024-01-31", 20, cal=cal,
                                   base=10.0 + 0.7 * i, step=0.01 * (i + 1))
        for store_flag, suffix in ((False, "nostore"), (True, "store")) if count == 8 else ((False, ""),):
            label = f"run_symbols_{count}" + (f"_{suffix}" if suffix else "")
            cases.append(run_case(label, symbols=symbols, start="2024-01-01", end="2024-01-31",
                                  lookback=20, rebalance="daily", store=store_flag,
                                  calendar_spec={"kind": "datetime", "values": cal}, histories=hist))

    # ------------------------------------------------------------------ review F4: int 0/1 InitCashMode + infinite cash
    cases.append(run_case("run_cash_int1_store_failed", symbols=["510300", "510500"],
                          start="2024-01-01", end="2024-01-31", lookback=20, rebalance="daily",
                          initial_cash=1, store=True,
                          calendar_spec={"kind": "datetime", "values": cal},
                          histories=public_hist))
    cases.append(run_case("run_cash_int1_nostore", symbols=["510300", "510500"],
                          start="2024-01-01", end="2024-01-31", lookback=20, rebalance="daily",
                          initial_cash=1, store=False,
                          calendar_spec={"kind": "datetime", "values": cal},
                          histories=public_hist))
    for label, cash, targets in (
        ("sim_cash_int1_target", 1, [[NAN, NAN], [.99, 0]]),
        ("sim_cash_int1_nan", 1, [[NAN, NAN], [NAN, NAN]]),
        ("sim_cash_int0_target", 0, [[NAN, NAN], [.99, 0]]),
        ("sim_cash_int0_no_orders", 0, [[NAN, NAN], [NAN, NAN]]),
        ("sim_cash_int0_negative_target", 0, [[NAN, NAN], [-.5, 0]]),
        ("sim_cash_float0_nan_target", 0.0, [[NAN, NAN], [NAN, NAN]]),
        ("sim_cash_float0_target", 0.0, [[NAN, NAN], [.99, 0]]),
        ("sim_cash_float1_target", 1.0, [[NAN, NAN], [.99, 0]]),
        ("sim_cash_inf_target", "Infinity", [[NAN, NAN], [.99, 0]]),
        ("sim_cash_inf_nan", "Infinity", [[NAN, NAN], [NAN, NAN]]),
        ("sim_cash_int0_reverse_weights", 0, [[NAN, NAN], [.5, .5]]),
        ("sim_cash_inf_negative_target", "Infinity", [[NAN, NAN], [-.5, 0]]),
    ):
        cases.append({
            "name": label, "kind": "simulate",
            "close": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
            "opening": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
            "targets": frame_spec(d2, ["a0", "a1"], targets),
            "initial_cash": cash, "fee": .0005,
        })

    # ------------------------------------------------------------------ review F5: float repr tie
    for label, cash in (("sim_float_tie_cash_16digits", 971153242725972.2),
                        ("sim_float_tie_cash_17digits", 971153242725972.25)):
        cases.append({
            "name": label, "kind": "simulate",
            "close": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
            "opening": frame_spec(d2, ["a0", "a1"], [[10, 10], [10, 10]]),
            "targets": frame_spec(d2, ["a0", "a1"], [[NAN, NAN], [NAN, NAN]]),
            "initial_cash": cash, "fee": 0.0,
        })
    tie_hist = {s: json.loads(json.dumps(spec)) for s, spec in public_hist.items()}
    tie_hist["510300"]["attrs"] = {"x": 971153242725972.2, "y": 971153242725972.25}
    for store_flag, suffix in ((False, "nostore"), (True, "store")):
        cases.append(run_case(f"run_attrs_float_tie_{suffix}", symbols=["510300", "510500"],
                              start="2024-01-01", end="2024-01-31", lookback=20, rebalance="daily",
                              store=store_flag, calendar_spec={"kind": "datetime", "values": cal},
                              histories=tie_hist))

    # ------------------------------------------------------------------ review F6/F7: NaN max_drawdown, zero-mean turnover text
    cases.append({
        "name": "sim_overflow_maxdd", "kind": "simulate",
        "close": frame_spec(d2, ["a0", "a1"], [[1e-11, 10], [1e308, 10]]),
        "opening": frame_spec(d2, ["a0", "a1"], [[1e-11, 10], [1e-11, 10]]),
        "targets": frame_spec(d2, ["a0", "a1"], [[NAN, NAN], [.99, 0]]),
        "initial_cash": 100, "fee": .0005,
    })
    cases.append({
        "name": "sim_overflow_mid_then_recover", "kind": "simulate",
        "close": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                            [[10, 10], [1e308, 10], [10, 10]]),
        "opening": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                              [[10, 10], [10, 10], [10, 10]]),
        "targets": frame_spec(["2024-01-01", "2024-01-02", "2024-01-03"], ["a0", "a1"],
                              [[NAN, NAN], [.99, 0], [.99, 0]]),
        "initial_cash": 100, "fee": .0005,
    })

    # ------------------------------------------------------------------ review F8: date parsing (week forms)
    week_hist = both_histories(cal, ["510300", "510500"], "2024-01-01", "2024-01-31", 20)
    for start, label in (("2024-W01", "run_weekonly_2024-W01"),
                         ("2024W01", "run_weekonly_2024W01")):
        cases.append(run_case(label, symbols=["510300", "510500"], start=start,
                              end="2024-01-31", lookback=20, rebalance="daily",
                              calendar_spec={"kind": "datetime", "values": cal},
                              histories=week_hist))
    cases.append(run_case("run_weekonly_2020-W53_coverage", symbols=["510300", "510500"],
                          start="2020-W53", end="2024-01-31", lookback=20, rebalance="daily",
                          calendar_spec={"kind": "datetime", "values": cal}, histories={}))
    for start, label in (
        ("2024-W01-8", "run_weekday8_2024-W01-8"),
        ("2024-W01-9", "run_weekday9_2024-W01-9"),
        ("2024-W01-0", "run_weekday0_2024-W01-0"),
        ("9999-W52-5", "run_week9999_W52_5_start_gt_end"),
        ("9999-W52-6", "run_week9999_W52_6_year10000"),
        ("9999-W52-7", "run_week9999_W52_7_year10000"),
        ("9999-W53-1", "run_week9999_W53_1_invalid"),
        ("0000-W01-1", "run_week0000_W01_1_invalid"),
    ):
        end = "2024-01-31"
        cases.append(run_case(label, symbols=["510300", "510500"], start=start, end=end,
                              lookback=20, rebalance="daily",
                              calendar_spec={"kind": "datetime", "values": cal}, histories={}))

    return {"cases": cases}


def main():
    payload = build_cases()
    FIXTURES.parent.mkdir(parents=True, exist_ok=True)
    FIXTURES.write_text(json.dumps(payload, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    print(f"wrote {len(payload['cases'])} cases to {FIXTURES} ({FIXTURES.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
