#!/usr/bin/env python3
"""Generate `tests/fixtures/cases.json` for the strategy.py differential harness.

The fixtures are static inputs (JSON); the expected outputs are generated from the original
`qagent.strategy` by `tests/differential.py --write-golden` and committed as
`tests/golden/expected.jsonl`. Run from the repo: `.venv/Scripts/python.exe
rust/qagent-core/tests/make_fixtures.py`.
"""

from __future__ import annotations

import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "fixtures" / "cases.json"

NAN = "NaN"
INF = "Infinity"
NINF = "-Infinity"

SHORT = [
    "2024-01-01", "2024-01-02", "2024-01-03", "2024-01-04",
    "2024-01-08", "2024-01-09", "2024-01-10", "2024-01-11", "2024-01-12",
]
BASE = ["2024-01-02", "2024-01-03", "2024-01-04", "2024-01-05"]
COLS = ["Open", "High", "Low", "Close", "Volume"]
CASES: list[dict] = []


def add(name: str, fn: str, **args) -> None:
    CASES.append({"name": name, "fn": fn, "args": args})


def cal(values, *, other: bool = False) -> dict:
    if other:
        return {"kind": "other", "values": ["2024-01-02"]}
    return {"kind": "datetime", "values": list(values)}


def df_spec(index, columns, values) -> dict:
    return {"index": list(index), "columns": list(columns), "values": values}


def frame_spec(index, columns, values) -> dict:
    return {
        "kind": "dataframe",
        "index": {"kind": "datetime", "values": list(index)},
        "columns": list(columns),
        "values": values,
    }


def other_index_frame(columns, values) -> dict:
    return {
        "kind": "dataframe",
        "index": {"kind": "other", "values": []},
        "columns": list(columns),
        "values": values,
    }


def bracketed(index, columns, rows):
    return [[row[c] for c in columns] for row in rows]


def ohlcv(**over):
    base = {
        "Open": [1.0, 1.1, 1.2, 1.3],
        "High": [1.2, 1.3, 1.4, 1.5],
        "Low": [0.9, 1.0, 1.1, 1.2],
        "Close": [1.1, 1.2, 1.3, 1.4],
        "Volume": [100.0, 200.0, 300.0, 400.0],
    }
    base.update(over)
    return base


def make_frame(columns=None, **over):
    data = ohlcv(**over)
    columns = list(columns if columns is not None else COLS)
    rows = list(range(4))
    return [data[c][row] for row in rows for c in columns], data, columns


def fcase(index, columns, rows_by_col):
    names = list(columns)
    values = [[rows_by_col[c][i] for c in names] for i in range(4)]
    return frame_spec(index, names, values)


def rising_close(calendar, symbols=("510500", "510300")):
    values = [[10.0 + row for _ in symbols] for row in range(len(calendar))]
    return df_spec(calendar, list(symbols), values)


# --------------------------------------------------------------------------- calendar
add("cal: valid business days", "validate_calendar", calendar=cal(BASE))
add("cal: valid short week (original)", "validate_calendar", calendar=cal(SHORT))
add("cal: single normalized day", "validate_calendar", calendar=cal(["2024-01-02"]))
add("cal: explicit midnight accepted", "validate_calendar", calendar=cal(["2024-01-02 00:00:00", "2024-01-03 00:00:00"]))
add("cal: valid cross-year", "validate_calendar", calendar=cal(["2021-12-30", "2021-12-31", "2022-01-03"]))
add("cal: empty", "validate_calendar", calendar=cal([]))
add("cal: NaT present", "validate_calendar", calendar=cal(["2024-01-02", "NaT"]))
add("cal: NaT only", "validate_calendar", calendar=cal(["NaT"]))
add("cal: duplicate", "validate_calendar", calendar=cal(["2024-01-02", "2024-01-02"]))
add("cal: duplicate later", "validate_calendar", calendar=cal(["2024-01-02", "2024-01-03", "2024-01-03"]))
add("cal: unsorted", "validate_calendar", calendar=cal(["2024-01-03", "2024-01-02"]))
add("cal: unsorted with duplicate", "validate_calendar", calendar=cal(["2024-01-03", "2024-01-02", "2024-01-02"]))
add("cal: tz aware", "validate_calendar", calendar=cal(["2024-01-02T00:00:00+08:00"]))
add("cal: tz aware range", "validate_calendar", calendar=cal(["2024-01-02T00:00:00+08:00", "2024-01-03T00:00:00+08:00"]))
add("cal: tz aware non-normalized", "validate_calendar", calendar=cal(["2024-01-02T09:30:00+08:00"]))
add("cal: non-normalized time", "validate_calendar", calendar=cal(["2024-01-02 09:30"]))
add("cal: non-normalized among normalized", "validate_calendar", calendar=cal(["2024-01-02", "2024-01-03 09:30", "2024-01-04"]))
add("cal: unsorted non-normalized", "validate_calendar", calendar=cal(["2024-01-03 09:30", "2024-01-02"]))
add("cal: non-DatetimeIndex", "validate_calendar", calendar=cal([], other=True))

# --------------------------------------------------------------------------- weekly schedule
add("weekly: short week (original)", "weekly_schedule", calendar=cal(SHORT))
add("weekly: two full weeks", "weekly_schedule",
    calendar=cal(["2024-01-01", "2024-01-02", "2024-01-03", "2024-01-04", "2024-01-05",
                  "2024-01-08", "2024-01-09", "2024-01-10", "2024-01-11", "2024-01-12"]))
add("weekly: one day", "weekly_schedule", calendar=cal(["2024-01-02"]))
add("weekly: empty", "weekly_schedule", calendar=cal([]))
add("weekly: tz calendar", "weekly_schedule", calendar=cal(["2024-01-02T00:00:00+08:00", "2024-01-03T00:00:00+08:00"]))
add("weekly: duplicate calendar", "weekly_schedule", calendar=cal(["2024-01-02", "2024-01-02"]))
add("weekly: non-DatetimeIndex", "weekly_schedule", calendar=cal([], other=True))
add("weekly: fri to sat", "weekly_schedule", calendar=cal(["2024-01-05", "2024-01-06"]))
add("weekly: sat to sun same W-FRI", "weekly_schedule", calendar=cal(["2024-01-06", "2024-01-07"]))
add("weekly: sat to mon same W-FRI", "weekly_schedule", calendar=cal(["2024-01-06", "2024-01-08"]))
add("weekly: sun to mon same W-FRI", "weekly_schedule", calendar=cal(["2024-01-07", "2024-01-08"]))
add("weekly: fri to mon", "weekly_schedule", calendar=cal(["2024-01-05", "2024-01-08"]))
add("weekly: cross-year fri to mon", "weekly_schedule", calendar=cal(["2021-12-31", "2022-01-03"]))
add("weekly: cross-year mon to tue same W-FRI", "weekly_schedule", calendar=cal(["2024-12-30", "2024-12-31"]))
add("weekly: cross-year week ending 2025-01-03", "weekly_schedule",
    calendar=cal(["2024-12-30", "2024-12-31", "2025-01-01", "2025-01-02", "2025-01-03", "2025-01-06"]))
add("weekly: thursday to friday same week", "weekly_schedule", calendar=cal(["2024-01-04", "2024-01-05"]))
add("weekly: thursday holiday friday missing", "weekly_schedule", calendar=cal(["2024-01-04", "2024-01-08"]))
add("weekly: sat to next mon", "weekly_schedule", calendar=cal(["2024-01-06", "2024-01-08", "2024-01-09", "2024-01-15"]))

# --------------------------------------------------------------------------- rank momentum
def rank(name, momentum, top_k):
    add(f"rank: {name}", "rank_momentum", momentum=momentum, top_k=top_k)


rank("ties use symbol order top_k=1 (original)", {"510500": 0.1, "510300": 0.1, "159915": -0.1}, 1)
rank("empty slots stay cash top_k=2 (original)", {"510300": 0.1, "510500": 0.0, "159915": -0.1}, 2)
rank("empty slots stay cash top_k=5", {"510300": 0.1, "510500": 0.0, "159915": -0.1}, 5)
rank("all nonpositive stay cash", {"510300": -0.1, "510500": 0.0}, 2)
rank("negative ties stay cash", {"a": -0.1, "b": -0.1, "c": -0.2}, 2)
rank("nan value fails", {"510300": NAN}, 2)
rank("inf value fails", {"510300": INF}, 2)
rank("-inf value fails", {"510300": NINF}, 2)
rank("nan among values fails", {"a": 0.1, "b": NAN, "c": 0.2}, 2)
rank("negative zero and tiny positive", {"a": -0.0, "b": 5e-324, "c": 0.0, "d": 1.0}, 2)
rank("int bool mixed values", {"a": 1, "b": True, "c": False, "d": 2}, 2)
rank("numeric string values", {"a": "1.5", "b": "0.5"}, 2)
rank("tiny positive only eligible", {"a": 5e-324, "b": 0.0}, 1)
rank("top_k exceeds universe", {"a": 1.0, "b": 0.5}, 10)
rank("k=3 float repr", {"a": 1.0, "b": 1.0, "c": 1.0, "d": 1.0}, 3)
rank("k=7 float repr", {str(i): 1.0 for i in range(10)}, 7)
rank("k=100 float repr", {"a": 0.1, "b": 0.1}, 100)
rank("score float repr", {"a": 0.30000000000000004, "b": 1e16, "c": 1e-7, "d": -0.0}, 2)
rank("unicode and digit code order", {"b": 1.0, "A": 1.0, "a": 1.0, "10": 1.0, "2": 1.0, "中": 1.0, "😀": 1.0}, 10)
rank("escaped symbols", {"q\"uote": 0.3, "back\\slash": 0.2, "line\nbreak": 0.1, "tab\t": 0.0, "中文": -0.1, "slash/": 0.05}, 2)
rank("empty momentum", {}, 1)
rank("empty momentum bool top_k", {}, True)
rank("pairs duplicate symbol", [["a", 0.1], ["a", 0.2]], 1)
rank("pairs unsorted tie", [["b", 0.2], ["a", 0.2], ["c", 0.1]], 2)
rank("pairs order and ties", [["c", 0.0], ["a", 0.2], ["b", 0.2]], 1)
rank("bool top_k true", {"a": 0.1}, True)
rank("bool top_k false", {"a": 0.1}, False)
rank("top_k zero", {"a": 0.1}, 0)
rank("top_k negative", {"a": 0.1}, -1)
rank("top_k float 2.0", {"a": 0.1}, 2.0)
rank("top_k scientific float", {"a": 0.1}, 1e2)
rank("top_k string", {"a": 0.1}, "2")
rank("top_k null", {"a": 0.1}, None)
rank("top_k list", {"a": 0.1}, [2])
rank("top_k dict", {"a": 0.1}, {"k": 2})
rank("top_k 10**19", {"a": 0.1, "b": 0.1}, 10 ** 19)
rank("top_k 10**20", {"a": 0.1, "b": 0.1}, 10 ** 20)
rank("top_k 10**21", {"a": 0.1, "b": 0.1}, 10 ** 21)
rank("top_k 2**63", {"a": 0.1}, 2 ** 63)
rank("top_k 2**64", {"a": 0.1}, 2 ** 64)
rank("top_k i64 max", {"a": 0.1}, 2 ** 63 - 1)
rank("top_k 10**308", {"a": 0.1, "b": 0.1}, 10 ** 308)
rank("top_k 10**309 overflow", {"a": 0.1}, 10 ** 309)
rank("top_k 10**400 overflow", {"a": 0.1}, 10 ** 400)
rank("top_k 10**400 nonpositive lazy", {"a": -1.0, "b": 0.0}, 10 ** 400)
rank("top_k 10**400 empty lazy", {}, 10 ** 400)
rank("top_k 10**400 negative-only with nan fails values first", {"a": NAN}, 10 ** 400)

# --------------------------------------------------------------------------- rotation targets
def rot(name, close, calendar, lookback, top_k, rebalance):
    add(f"rotation: {name}", "rotation_targets", close=close, calendar=calendar,
        lookback=lookback, top_k=top_k, rebalance=rebalance)


def close_with(index, symbols=("510500", "510300"), values=None):
    if values is None:
        values = [[10.0 + row for _ in symbols] for row in range(len(index))]
    return df_spec(index, list(symbols), values)


SC = cal(SHORT)
rot("original short week weekly", close_with(SHORT), SC, 1, 1, "weekly")
rot("original column order reversed weekly", close_with(SHORT, ("510300", "510500")), SC, 1, 1, "weekly")
rot("original daily", close_with(SHORT), SC, 1, 1, "daily")
rot("weekly two weeks lookback 2 top_k 2", close_with(SHORT), SC, 2, 2, "weekly")
rot("weekly midweek start", close_with(["2024-01-08", "2024-01-09", "2024-01-10", "2024-01-11", "2024-01-12", "2024-01-15", "2024-01-16", "2024-01-17", "2024-01-18", "2024-01-19"]),
    cal(["2024-01-08", "2024-01-09", "2024-01-10", "2024-01-11", "2024-01-12", "2024-01-15", "2024-01-16", "2024-01-17", "2024-01-18", "2024-01-19"]), 2, 1, "weekly")
year_dates = ["2021-12-27", "2021-12-28", "2021-12-29", "2021-12-30", "2021-12-31", "2022-01-03", "2022-01-04", "2022-01-05", "2022-01-06", "2022-01-07"]
rot("weekly year boundary", close_with(year_dates, ("a", "b"), [[10.0, 19.0], [11.0, 18.0], [12.0, 17.0], [13.0, 16.0], [14.0, 15.0], [15.0, 14.0], [16.0, 13.0], [17.0, 12.0], [18.0, 11.0], [19.0, 10.0]]), cal(year_dates), 1, 1, "weekly")
weekend = ["2024-01-05", "2024-01-06", "2024-01-08", "2024-01-09"]
rot("weekly weekend calendar", close_with(weekend, ("a", "b"), [[10.0, 13.0], [11.0, 12.0], [12.0, 11.0], [13.0, 10.0]]), cal(weekend), 1, 1, "weekly")
rot("daily weekend calendar", close_with(weekend, ("a", "b"), [[10.0, 13.0], [11.0, 12.0], [12.0, 11.0], [13.0, 10.0]]), cal(weekend), 1, 1, "daily")
dec_dates = ["2024-01-01", "2024-01-02", "2024-01-03", "2024-01-04", "2024-01-08", "2024-01-09", "2024-01-10", "2024-01-11", "2024-01-12", "2024-01-15", "2024-01-16"]
rot("daily all nonpositive", close_with(dec_dates, ("a", "b"), [[20.0 - row, 10.0 - row] for row in range(len(dec_dates))]), cal(dec_dates), 1, 1, "daily")
rot("daily top_k exceeds columns", close_with(SHORT), SC, 1, 5, "daily")
rot("daily short 2 rows no iteration bad top_k", close_with(SHORT[:2]), cal(SHORT[:2]), 1, True, "daily")
rot("daily short 1 row no iteration zero top_k", close_with(SHORT[:1]), cal(SHORT[:1]), 5, 0, "daily")
one_week = ["2024-01-01", "2024-01-02", "2024-01-03", "2024-01-04", "2024-01-05"]
rot("weekly all skip bad top_k true", close_with(one_week, ("a", "b")), cal(one_week), 1, True, "weekly")
rot("weekly all skip bad top_k 2.0", close_with(one_week, ("a", "b")), cal(one_week), 1, 2.0, "weekly")
rot("weekly all skip zero top_k", close_with(one_week, ("a", "b")), cal(one_week), 1, 0, "weekly")
rot("daily invalid top_k true", close_with(one_week, ("a", "b")), cal(one_week), 1, True, "daily")
rot("daily invalid top_k float 2.0", close_with(one_week, ("a", "b")), cal(one_week), 1, 2.0, "daily")
rot("daily invalid top_k zero", close_with(one_week, ("a", "b")), cal(one_week), 1, 0, "daily")
rot("daily invalid top_k null", close_with(one_week, ("a", "b")), cal(one_week), 1, None, "daily")
for label, lb in [("zero", 0), ("negative", -1), ("true", True), ("float 1.0", 1.0), ("string", "1"), ("null", None), ("empty list", [])]:
    rot(f"invalid lookback {label}", close_with(SHORT), SC, lb, 1, "weekly")
for label, rb in [("Daily", "Daily"), ("month", "month"), ("null", None), ("true", True), ("empty", ""), ("daily space", "daily "), ("weekly upper", "WEEKLY"), ("list", ["daily"])]:
    rot(f"invalid rebalance {label}", close_with(SHORT), SC, 1, 1, rb)
rot("invalid calendar empty wins over bad lookback", close_with(SHORT), cal([]), 0, 1, "bad")
rot("invalid calendar tz wins over bad rebalance", close_with(SHORT), cal(["2024-01-02T00:00:00+08:00", "2024-01-03T00:00:00+08:00"]), 1, 1, "bad")
rot("invalid calendar non-DatetimeIndex", close_with(SHORT), cal([], other=True), 1, 1, "weekly")
for label, lb in [("10**19", 10 ** 19), ("2**63", 2 ** 63), ("i64 max+1", 2 ** 63), ("10**400", 10 ** 400)]:
    rot(f"lookback {label} overflow", close_with(SHORT), SC, lb, 1, "daily")
rot("lookback i64 max no overflow", close_with(SHORT), SC, 2 ** 63 - 1, True, "weekly")
rot("lookback 10**10 no overflow", close_with(SHORT), SC, 10 ** 10, 1, "daily")
rot("lookback 10**19 empty close no overflow", close_with([]), SC, 10 ** 19, 1, "daily")
rot("lookback 10**19 zero columns no overflow", df_spec(SHORT, [], [[] for _ in SHORT]), SC, 10 ** 19, 1, "daily")
rot("lookback 10**19 bad rebalance wins", close_with(SHORT), SC, 10 ** 19, 1, "bad")
rot("lookback 10**19 overflow beats bad top_k", close_with(SHORT), SC, 10 ** 19, True, "daily")
rot("lookback 10**19 one-row close overflow", close_with(SHORT[:1]), cal(SHORT[:1]), 10 ** 19, 1, "daily")

rot("missing calendar date in close", close_with(["2024-01-01", "2024-01-02", "2024-01-04", "2024-01-08", "2024-01-09", "2024-01-10", "2024-01-11", "2024-01-12"]), SC, 1, 1, "daily")
rot("close unsorted", close_with(list(reversed(SHORT))), SC, 1, 1, "daily")
rot("close duplicate next", close_with(["2024-01-01", "2024-01-02", "2024-01-02", "2024-01-04", "2024-01-08", "2024-01-09", "2024-01-10", "2024-01-11", "2024-01-12"]), SC, 1, 1, "daily")
rot("close date not in calendar visited", close_with(["2024-01-01", "2024-01-06", "2024-01-03", "2024-01-04", "2024-01-08", "2024-01-09", "2024-01-10", "2024-01-11", "2024-01-12"]), SC, 1, 1, "daily")
rot("close date not in calendar unvisited", close_with(["2024-01-01", "2024-01-06", "2024-01-03", "2024-01-04", "2024-01-08", "2024-01-09", "2024-01-10", "2024-01-11", "2024-01-12"]), SC, 2, 1, "daily")
rot("bogus prefix before lookback", close_with(["2030-01-01", "2030-01-02"] + SHORT[2:]), SC, 2, 1, "daily")
rot("close extra future date index error", close_with(SHORT + ["2024-01-15"]), SC, 1, 1, "daily")
rot("close shorter prefix than calendar", close_with(SHORT[:4]), SC, 1, 1, "daily")
rot("close missing last calendar day", close_with(SHORT[:8]), SC, 1, 1, "daily")
rot("close drops first day", close_with(SHORT[1:]), SC, 1, 1, "daily")
rot("close tail subset weekly", close_with(SHORT[3:]), SC, 1, 1, "weekly")
rot("close tail subset daily", close_with(SHORT[3:]), SC, 1, 1, "daily")
rot("calendar longer head and tail", close_with(SHORT), cal(["2023-12-25", "2023-12-26", "2023-12-27", "2023-12-28", "2023-12-29"] + SHORT + ["2024-01-15", "2024-01-16", "2024-01-17", "2024-01-18", "2024-01-19"]), 1, 1, "daily")
rot("calendar longer head weekly", close_with(SHORT), cal(["2023-12-25", "2023-12-26", "2023-12-27", "2023-12-28", "2023-12-29"] + SHORT + ["2024-01-15", "2024-01-16", "2024-01-17", "2024-01-18", "2024-01-19"]), 1, 1, "weekly")
timed = [d + " 09:30" for d in SHORT]
rot("close non-normalized index key error", close_with(timed), SC, 1, 1, "daily")
rot("close non-normalized index no iteration", close_with(timed[:2]), cal(SHORT[:2]), 1, 1, "daily")
zero_price = close_with(SHORT)
zero_price["values"][0][0] = 0.0
rot("zero lag price nonfinite momentum", zero_price, SC, 1, 1, "daily")
nan_price = close_with(SHORT)
nan_price["values"][1][0] = NAN
rot("nan close at visited row", nan_price, SC, 1, 1, "daily")
nan_skip = close_with(one_week, ("a", "b"))
nan_skip["values"][1][0] = NAN
rot("weekly skipped rows ignore nan prices", nan_skip, cal(one_week), 1, True, "weekly")
rot("duplicate columns iteration", df_spec(SHORT, ["a", "b", "a", "b"], [[10.0 + r, 20.0 + r, 30.0 + r, 40.0 + r] for r in range(len(SHORT))]), SC, 1, 1, "daily")
rot("duplicate columns no iteration", df_spec(SHORT[:2], ["a", "b", "a", "b"], [[10.0, 20.0, 30.0, 40.0], [11.0, 21.0, 31.0, 41.0]]), cal(SHORT[:2]), 1, 1, "daily")
rot("zero columns with iteration", df_spec(SHORT, [], [[] for _ in SHORT]), SC, 1, 1, "daily")
rot("zero columns invalid top_k", df_spec(SHORT, [], [[] for _ in SHORT]), SC, 1, True, "daily")
rot("zero columns huge top_k lazy", df_spec(SHORT, [], [[] for _ in SHORT]), SC, 1, 10 ** 400, "daily")
rot("empty close nonempty calendar", close_with([]), SC, 1, 1, "daily")
rot("empty close empty calendar invalid", close_with([]), cal([]), 1, 1, "daily")
rot("huge top_k all nonpositive", close_with(one_week, ("a", "b"), [[20.0 - r, 10.0 - r] for r in range(5)]), cal(one_week), 1, 10 ** 400, "daily")
rot("huge top_k positive overflow", close_with(one_week, ("a", "b")), cal(one_week), 1, 10 ** 400, "daily")
rot("lookback 7 len 9 daily", close_with(SHORT), SC, 7, 1, "daily")
rot("lookback 7 len 9 weekly", close_with(SHORT), SC, 7, 1, "weekly")
rot("lookback 8 len 9 daily", close_with(SHORT), SC, 8, 1, "daily")
rot("lookback 2 len 3", close_with(SHORT[:3]), cal(SHORT[:3]), 2, 1, "daily")

# --------------------------------------------------------------------------- validate frame
def frame_case(name, index, expected, columns=None, values=None, symbol="510300"):
    names = list(columns if columns is not None else COLS)
    if values is None:
        data = ohlcv()
        values = [[data[c][i] for c in names] for i in range(4)]
    add(f"frame: {name}", "validate_frame",
        frame=frame_spec(index, names, values), expected=expected, symbol=symbol)


frame_case("valid", BASE, cal(BASE))
frame_case("extra columns dropped", BASE, cal(BASE), columns=COLS + ["Extra"],
           values=[[1.0, 1.2, 0.9, 1.1, 100.0, 7.0], [1.1, 1.3, 1.0, 1.2, 200.0, 7.0], [1.2, 1.4, 1.1, 1.3, 300.0, 7.0], [1.3, 1.5, 1.2, 1.4, 400.0, 7.0]])
frame_case("reordered columns", BASE, cal(BASE), columns=["Volume", "Close", "Low", "High", "Open"],
           values=[[100.0, 1.1, 0.9, 1.2, 1.0], [200.0, 1.2, 1.0, 1.3, 1.1], [300.0, 1.3, 1.1, 1.4, 1.2], [400.0, 1.4, 1.2, 1.5, 1.3]])
add("frame: not a DataFrame", "validate_frame", frame={"kind": "not_frame"}, expected=cal(BASE), symbol="510300")
add("frame: index not DatetimeIndex", "validate_frame", frame=other_index_frame(COLS, [[1.0, 2.0, 1.0, 1.5, 100.0]] * 4), expected=cal(BASE), symbol="510300")
frame_case("NaT index", ["2024-01-02", "NaT", "2024-01-04", "2024-01-05"], cal(BASE))
frame_case("duplicate index", ["2024-01-02", "2024-01-02", "2024-01-03", "2024-01-04"], cal(BASE))
frame_case("duplicate index nonadjacent", ["2024-01-02", "2024-01-03", "2024-01-02", "2024-01-04"], cal(BASE))
frame_case("unsorted index", ["2024-01-05", "2024-01-04", "2024-01-03", "2024-01-02"], cal(BASE))
frame_case("tz-aware index", ["2024-01-02T00:00:00+08:00", "2024-01-03T00:00:00+08:00", "2024-01-04T00:00:00+08:00", "2024-01-05T00:00:00+08:00"], cal(BASE))
frame_case("tz-aware non-normalized index", ["2024-01-02T09:30:00+08:00", "2024-01-03T09:30:00+08:00", "2024-01-04T09:30:00+08:00", "2024-01-05T09:30:00+08:00"], cal(BASE))
frame_case("wrong dates", BASE, cal(BASE[:3] + ["2024-01-08"]))
frame_case("expected fewer dates", BASE, cal(BASE[:3]))
frame_case("expected reordered", BASE, cal(list(reversed(BASE))))
frame_case("expected NaT", BASE, cal(["2024-01-02", "NaT", "2024-01-04", "2024-01-05"]))
frame_case("expected tz-aware", BASE, cal(["2024-01-02T00:00:00+08:00", "2024-01-03T00:00:00+08:00", "2024-01-04T00:00:00+08:00", "2024-01-05T00:00:00+08:00"]))
add("frame: expected not DatetimeIndex", "validate_frame", frame=frame_spec(BASE, COLS, [[1.0, 1.2, 0.9, 1.1, 100.0], [1.1, 1.3, 1.0, 1.2, 200.0], [1.2, 1.4, 1.1, 1.3, 300.0], [1.3, 1.5, 1.2, 1.4, 400.0]]), expected=cal([], other=True), symbol="510300")
frame_case("expected non-normalized same", [d + " 09:30" for d in BASE], cal([d + " 09:30" for d in BASE]))
frame_case("expected non-normalized mismatch", [d + " 09:30" for d in BASE], cal([d + " 09:40" for d in BASE]))
frame_case("expected non-normalized vs normalized frame", BASE, cal([d + " 09:30" for d in BASE]))
frame_case("expected midnight vs non-normalized frame", [d + " 09:30" for d in BASE], cal(BASE))
add("frame: empty frame + empty expected", "validate_frame",
    frame=frame_spec([], COLS, []), expected=cal([]), symbol="510300")
add("frame: empty frame + non-index expected", "validate_frame",
    frame=frame_spec([], COLS, []), expected=cal([], other=True), symbol="510300")
frame_case("missing volume", BASE, cal(BASE), columns=["Open", "High", "Low", "Close"],
           values=[[1.0, 1.2, 0.9, 1.1], [1.1, 1.3, 1.0, 1.2], [1.2, 1.4, 1.1, 1.3], [1.3, 1.5, 1.2, 1.4]])
frame_case("lowercase open", BASE, cal(BASE), columns=["open", "High", "Low", "Close", "Volume"],
           values=[[1.0, 1.2, 0.9, 1.1, 100.0], [1.1, 1.3, 1.0, 1.2, 200.0], [1.2, 1.4, 1.1, 1.3, 300.0], [1.3, 1.5, 1.2, 1.4, 400.0]])
frame_case("only open", BASE, cal(BASE), columns=["Open"], values=[[1.0], [1.1], [1.2], [1.3]])
for label, col, row, value in [
    ("nan open", "Open", 1, NAN), ("inf open", "Open", 1, INF), ("ninf open", "Open", 1, NINF),
    ("zero open", "Open", 1, 0.0), ("negative open", "Open", 1, -1.0),
    ("nan close", "Close", 2, NAN), ("zero high", "High", 0, 0.0), ("negative low", "Low", 0, -0.5),
    ("zero volume", "Volume", 1, 0.0), ("negative volume", "Volume", 1, -1.0),
    ("negative zero volume", "Volume", 1, -0.0),
]:
    data = ohlcv()
    data[col][row] = value
    frame_case(label, BASE, cal(BASE), values=[[data[c][i] for c in COLS] for i in range(4)])
for label, col, row, value in [
    ("high too low", "High", 1, 1.0), ("high below close", "High", 1, 1.1),
    ("low too high", "Low", 1, 1.5), ("low above open", "Low", 1, 1.11),
    ("high below low", "High", 0, 0.5), ("low above high", "Low", 0, 2.0),
]:
    data = ohlcv()
    data[col][row] = value
    frame_case(label, BASE, cal(BASE), values=[[data[c][i] for c in COLS] for i in range(4)])
frame_case("high equals close is legal", BASE, cal(BASE), values=[[1.0, 1.2, 0.9, 1.1, 100.0], [1.1, 1.2, 1.0, 1.2, 200.0], [1.2, 1.4, 1.1, 1.3, 300.0], [1.3, 1.5, 1.2, 1.4, 400.0]])
frame_case("low equals open is legal", BASE, cal(BASE), values=[[1.0, 1.2, 0.9, 1.1, 100.0], [1.1, 1.3, 1.1, 1.2, 200.0], [1.2, 1.4, 1.1, 1.3, 300.0], [1.3, 1.5, 1.3, 1.4, 400.0]])
frame_case("tiny positive volume", BASE, cal(BASE), values=[[1.0, 1.2, 0.9, 1.1, 5e-324], [1.1, 1.3, 1.0, 1.2, 200.0], [1.2, 1.4, 1.1, 1.3, 300.0], [1.3, 1.5, 1.2, 1.4, 400.0]])
frame_case("precision preserved", BASE, cal(BASE), values=[[1.0000000000000002, 1.2, 0.9, 1.1, 100.0], [1.1, 1.3, 1.0, 1.2, 200.0], [1.2, 1.4, 1.1, 1.3, 300.0], [1.3, 1.5, 1.2, 1.4, 400.0]])
frame_case("int values", BASE, cal(BASE), values=[[1, 2, 1, 1, 100], [1, 2, 1, 1, 100], [1, 2, 1, 1, 100], [1, 2, 1, 1, 100]])
frame_case("bool values", BASE, cal(BASE), values=[[True, True, True, True, True]] * 4)
frame_case("numeric string values", BASE, cal(BASE), values=[["1.0", "2.0", "1.0", "1.5", "100"]] * 4)
data = ohlcv()
data["High"][0] = 1.0
data["Volume"][3] = -1.0
frame_case("nonfinite beats illegal ohlc", BASE, cal(BASE), values=[[data[c][i] for c in COLS] for i in range(4)])
frame_case("missing column beats nonfinite", BASE, cal(BASE), columns=["Open", "High", "Low", "Close"],
           values=[[NAN, 1.2, 0.9, 1.1], [1.1, 1.3, 1.0, 1.2], [1.2, 1.4, 1.1, 1.3], [1.3, 1.5, 1.2, 1.4]])
frame_case("invalid dates beat wrong expected", ["2024-01-05", "2024-01-04", "2024-01-03", "2024-01-02"], cal(["2030-01-02"]))
frame_case("tz beats wrong expected", ["2024-01-02T00:00:00+08:00", "2024-01-03T00:00:00+08:00", "2024-01-04T00:00:00+08:00", "2024-01-05T00:00:00+08:00"], cal(["2030-01-02"]))
frame_case("explicit midnight time accepted", [d + " 00:00:00" for d in BASE], cal(BASE))
frame_case("symbol with spaces", BASE, cal(["2030-01-02"]), symbol=" a ")
frame_case("symbol unicode", BASE, cal(["2030-01-02"]), symbol="沪深300")
frame_case("symbol empty", BASE, cal(["2030-01-02"]), symbol="")
frame_case("empty symbol valid", BASE, cal(BASE), symbol="")

OUT.parent.mkdir(parents=True, exist_ok=True)
OUT.write_bytes((json.dumps(CASES, ensure_ascii=False, indent=1) + "\n").encode("utf-8"))
print(f"wrote {len(CASES)} cases to {OUT}")
