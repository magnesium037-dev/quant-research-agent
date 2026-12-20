"""Regenerate the `backtest` app fixtures and Python golden outputs for `rust/app`.

Run from the repository root:

    .venv\\Scripts\\python.exe rust\\app\\tests\\make_backtest_fixtures.py

Writes:

    rust/app/tests/fixtures/backtest-commands/*.json
    rust/app/tests/fixtures/backtest-commands/overlap.db
    rust/app/tests/golden/backtest-commands.json

Every case is executed by the ORIGINAL Python CLI (`qagent.cli.main`) in-process under injected
providers, clocks and ids (no network, no user home):

* `qagent.data._call` serves the synthetic ETF history/calendar from the fixture document;
* `qagent.data._now` pins history `fetched_at`, and `qagent.backtest.datetime` pins the market
  date used for `last = min(end, yesterday)`;
* `qagent.store.uuid4` / `qagent.store._now` make run/experiment ids and timestamps deterministic.

The fixture documents are also what `rust/app` consumes through `QAGENT_APP_FIXTURE`, so the
Rust binary recomputes the same snapshot, experiment, report and stored run end to end (without
Python, vectorbt, or the network). The original Python source and the other crates are not
modified.
"""

import contextlib
import hashlib
import io
import json
import math
import os
import shutil
import sys
import tempfile
from datetime import date, datetime, timedelta, timezone
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / ".venv" / "Lib" / "site-packages"))
sys.path.insert(0, str(ROOT / "src"))

import pandas as pd  # noqa: E402

from qagent import backtest as backtest_mod, cli, data  # noqa: E402
from qagent import store as store_mod  # noqa: E402
from qagent.store import Store  # noqa: E402

FIXTURE_DIR = ROOT / "rust" / "app" / "tests" / "fixtures" / "backtest-commands"
GOLDEN = ROOT / "rust" / "app" / "tests" / "golden" / "backtest-commands.json"
CONFIG = ROOT / "rust" / "missing-config.json"
SCHEMA = "qagent/app-plan-fixture@1"  # shared fixture document schema (backtest uses calendar/history/store/now)

MARKET_TZ = timezone(timedelta(hours=8))
UTC = timezone.utc
STORE_BASE = datetime(2026, 10, 5, 1, 0, 0, 100000, tzinfo=UTC)
STORE_STEP = 1
NOW = datetime(2026, 10, 5, 10, 0, 0, tzinfo=MARKET_TZ)

CALENDAR = [day.strftime("%Y-%m-%d") for day in pd.bdate_range("2025-03-03", "2026-10-02")]
SYMBOLS = ["510300", "513100", "512480"]
# symbol -> (base, slope, amplitude, phase): deterministic positive prices with rotating momentum.
PRICE_PARAMS = {
    "510300": (4.0, 0.0008, 0.060, 0.0),
    "513100": (2.0, 0.0018, 0.100, 1.3),
    "512480": (1.5, 0.0006, 0.120, 2.1),
}


def write_fixture(name, value):
    (FIXTURE_DIR / name).write_text(
        json.dumps(value, ensure_ascii=False, separators=(",", ":")) + "\n",
        encoding="utf-8",
        newline="\n",
    )


def parse_args_for_fixture(args):
    args = args[1:] if args and args[0] == "backtest" else args
    params = {
        "symbols": [],
        "start": None,
        "end": None,
        "lookback": 60,
        "top_k": 2,
        "rebalance": "weekly",
        "initial_cash": 100000,
    }
    index = 0
    while index < len(args):
        word = args[index]
        if word == "--symbols":
            index += 1
            while index < len(args) and not args[index].startswith("-"):
                params["symbols"].append(args[index])
                index += 1
        else:
            name, value = word.split("=", 1) if "=" in word else (word, args[index + 1])
            if "=" not in word:
                index += 2
            else:
                index += 1
            key = name.lstrip("-").replace("-", "_")
            if key in ("lookback", "top_k"):
                params[key] = int(value)
            elif key in ("initial_cash",):
                params[key] = float(value)
            else:
                params[key] = value
    return params


def expected_dates(args):
    params = parse_args_for_fixture(args)
    symbols = params["symbols"]
    try:
        if (
            len(symbols) < 2
            or len(symbols) > 20
            or any(not isinstance(s, str) or len(s) != 6 or not s.isdigit() for s in symbols)
            or len(set(symbols)) != len(symbols)
            or params["lookback"] not in (20, 60, 120)
            or params["top_k"] not in (1, 2)
            or params["rebalance"] not in ("daily", "weekly")
            or not math.isfinite(params["initial_cash"])
            or params["initial_cash"] <= 0
        ):
            return None
        first, last = date.fromisoformat(params["start"]), date.fromisoformat(params["end"])
        if first > last:
            return None
        last = min(last, NOW.date() - timedelta(days=1))
        calendar = pd.DatetimeIndex(pd.to_datetime(CALENDAR))
        evaluation = calendar[(calendar >= pd.Timestamp(first)) & (calendar <= pd.Timestamp(last))]
        if len(evaluation) < 4:
            return None
        pos = calendar.get_loc(evaluation[0])
        if pos < params["lookback"] + 1:
            return None
        expected = calendar[pos - params["lookback"] - 1 : calendar.get_loc(evaluation[-1]) + 1]
        return [day.date().isoformat() for day in expected]
    except (OverflowError, TypeError, KeyError, ValueError):
        return None


def build_history(expected, symbols=SYMBOLS):
    if not expected:
        return {}
    calendar_index = {day: index for index, day in enumerate(CALENDAR)}
    history = {}
    for symbol in symbols:
        base, slope, amplitude, phase = PRICE_PARAMS[symbol]
        rows = []
        for day in expected:
            i = calendar_index[day]
            close = base * (1.0 + slope * i + amplitude * math.sin(i / 9.0 + phase))
            close = round(close, 4)
            opening = round(close * (1.0 + 0.003 * math.sin(i * 0.7 + phase)), 4)
            high = round(max(opening, close) * 1.01, 4)
            low = round(min(opening, close) * 0.99, 4)
            volume = 1000.0 + (i % 13) * 10.0
            rows.append(
                {
                    "日期": day,
                    "开盘": opening,
                    "最高": high,
                    "最低": low,
                    "收盘": close,
                    "成交量": volume,
                }
            )
        history[symbol] = rows
    return history


def fixture_document(args, run_id, exp_id, *, mutation=None, calendar=None,
                     calendar_error=None, history_errors=None):
    expected = expected_dates(args)
    history = build_history(expected, [s for s in SYMBOLS if not history_errors or s not in history_errors])
    if mutation and expected and "510300" in history:
        rows = history["510300"]
        if mutation == "missing":
            drop = expected[len(expected) // 2]
            rows = [row for row in rows if row["日期"] != drop]
        elif mutation == "zero_volume":
            rows[0]["成交量"] = 0.0
        elif mutation == "out_of_range":
            index = CALENDAR.index(expected[0])
            previous = CALENDAR[index - 1]
            rows = [
                {
                    "日期": previous,
                    "开盘": 10.0,
                    "最高": 10.1,
                    "最低": 9.9,
                    "收盘": 10.0,
                    "成交量": 1000.0,
                },
                *rows,
            ]
        else:
            raise AssertionError(mutation)
        history["510300"] = rows
    document = {
        "schema": SCHEMA,
        "now": NOW.isoformat(),
        "store": {
            "clock_base": STORE_BASE.isoformat(),
            "clock_step_seconds": STORE_STEP,
            "run_ids": [run_id, exp_id],
        },
        "calendar": CALENDAR if calendar is None else calendar,
        "history": history,
        "history_errors": history_errors or {},
    }
    if calendar_error:
        document["calendar_error"] = calendar_error
    return document


class StoreClock:
    def __init__(self):
        self.seconds = 0

    def __call__(self):
        value = (STORE_BASE + timedelta(seconds=self.seconds * STORE_STEP)).isoformat()
        self.seconds += 1
        return value


class Sink:
    """Text stdout/stderr with the platform newline translation of `print`."""

    def __init__(self):
        self._raw = io.BytesIO()
        self.text = io.TextIOWrapper(self._raw, encoding="utf-8", newline=os.linesep)

    def bytes(self):
        self.text.flush()
        return self._raw.getvalue()


def fake_call(fixture):
    def call(name, **kwargs):
        if name == "tool_trade_date_hist_sina":
            detail = fixture.get("calendar_error")
            if detail:
                raise ValueError(f"AKShare {name} failed ({detail}); no data available")
            return pd.DataFrame({"trade_date": fixture.get("calendar", [])})
        if name == "fund_etf_hist_em":
            symbol = kwargs["symbol"]
            detail = fixture.get("history_errors", {}).get(symbol)
            if detail:
                raise ValueError(f"AKShare {name} failed ({detail}); no data available")
            rows = fixture.get("history", {}).get(symbol, [])
            return pd.DataFrame(rows) if rows else pd.DataFrame()
        raise ValueError("Unknown data API")

    return call


class FixedDateTime(datetime):
    @classmethod
    def now(cls, tz=None):
        return NOW.astimezone(tz) if tz is not None else NOW.replace(tzinfo=None)


@contextlib.contextmanager
def temp_env(home):
    names = (
        "QAGENT_HOME",
        "QAGENT_CONFIG",
        "LLM_API_KEY",
        "FEISHU_APP_SECRET",
        "RUST_ANYTHING_MODE",
        "RUST_ANYTHING_FALLBACK_LOG",
        "RUST_ANYTHING_FALLBACK_JOURNAL",
    )
    saved = {name: os.environ.pop(name, None) for name in names}
    os.environ["QAGENT_HOME"] = str(home)
    os.environ["QAGENT_CONFIG"] = str(CONFIG)
    try:
        yield
    finally:
        for name in names:
            os.environ.pop(name, None)
            if saved[name] is not None:
                os.environ[name] = saved[name]


def run_case(name, args, fixture_name, initial_db, run_id):
    fixture = json.loads((FIXTURE_DIR / fixture_name).read_text(encoding="utf-8"))
    assert fixture["store"]["run_ids"][0] == run_id, name
    with tempfile.TemporaryDirectory(prefix="qagent-backtest-golden-") as temp:
        home = Path(temp) / "home"
        home.mkdir()
        if initial_db:
            shutil.copy2(FIXTURE_DIR / initial_db, home / "research.db")
        clock = StoreClock()
        ids = iter(fixture["store"]["run_ids"])
        out, err = Sink(), Sink()
        with temp_env(home), \
                patch.object(store_mod, "uuid4", lambda: SimpleNamespace(hex=next(ids))), \
                patch.object(store_mod, "_now", clock), \
                patch.object(data, "_now", lambda: NOW.astimezone(UTC)), \
                patch.object(data, "_call", side_effect=fake_call(fixture)), \
                patch.object(backtest_mod, "datetime", FixedDateTime), \
                contextlib.redirect_stdout(out.text), contextlib.redirect_stderr(err.text):
            code = cli.main(args)
        stdout = out.bytes().decode("utf-8")
        stderr = err.bytes().decode("utf-8")
        resolved_home = str(home.resolve())
        stdout = stdout.replace(resolved_home, "{HOME}")
        stderr = stderr.replace(resolved_home, "{HOME}")

        store = Store(home)
        try:
            runs = store.list_runs()
            run = store.get_run(run_id)
            report_path = home / "reports" / f"{run_id}.md"
            report = report_path.read_bytes().decode("utf-8") if report_path.is_file() else None
            if (home / "reports").is_dir():
                assert sorted(p.name for p in (home / "reports").iterdir()) == (
                    [f"{run_id}.md"] if report is not None else []
                ), name
            snapshot_ids = set()
            if isinstance(run["result"], dict) and isinstance(run["result"].get("snapshot_id"), str):
                snapshot_ids.add(run["result"]["snapshot_id"])
            for experiment in run["experiments"]:
                if isinstance(experiment.get("snapshot_id"), str):
                    snapshot_ids.add(experiment["snapshot_id"])
                assert experiment["params"] is not None
                if isinstance(experiment.get("result"), dict) and isinstance(
                    experiment["result"].get("snapshot_id"), str
                ):
                    snapshot_ids.add(experiment["result"]["snapshot_id"])
            for snapshot_id in snapshot_ids:
                payload = store.get_snapshot(snapshot_id)
                assert isinstance(payload, dict)
            run_document = {
                "id": run["id"],
                "question": run["question"],
                "kind": run["kind"],
                "status": run["status"],
                "created_at": run["created_at"],
                "updated_at": run["updated_at"],
                "result": run["result"],
            }
            experiments = run["experiments"]
            run_count = len(runs)
        finally:
            store.close()
        if name == "backtest-default":
            shutil.copy2(home / "research.db", FIXTURE_DIR / "overlap.db")

        document = {
            "name": name,
            "args": args,
            "fixture": fixture_name,
            "initial_db": initial_db,
            "env": {"LLM_API_KEY": None, "FEISHU_APP_SECRET": None},
            "code": code,
            "stdout": stdout,
            "stderr": stderr,
            "report": report,
            "run": run_document,
            "experiments": experiments,
            "snapshot_ids": sorted(snapshot_ids),
            "run_count": run_count,
        }
        print(
            f"{name}: code={code} run={run_document['status']} experiments={len(experiments)} "
            f"stdout={len(stdout.encode('utf-8'))}B stderr={len(stderr.encode('utf-8'))}B "
            f"report={0 if report is None else len(report.encode('utf-8'))}B"
        )
        return document


# name, args, fixture options
CASES = [
    (
        "backtest-default",
        ["backtest", "--symbols", "510300", "513100", "512480", "--start", "2026-07-01", "--end", "2026-09-30"],
        {},
        None,
    ),
    (
        "backtest-lookback20-top1-daily",
        [
            "backtest", "--symbols", "510300", "513100", "512480", "--start", "2026-08-03",
            "--end", "2026-09-30", "--lookback", "20", "--top-k", "1", "--rebalance", "daily",
            "--initial-cash", "50000.5",
        ],
        {},
        None,
    ),
    (
        "backtest-lookback120-float-cash",
        [
            "backtest", "--symbols", "510300", "513100", "512480", "--start", "2026-07-01",
            "--end", "2026-09-30", "--lookback", "120", "--top-k", "2", "--rebalance", "weekly",
            "--initial-cash", "100000",
        ],
        {},
        None,
    ),
    (
        "backtest-overlap-viewed",
        ["backtest", "--symbols", "510300", "513100", "512480", "--start", "2026-07-01", "--end", "2026-09-30"],
        {},
        "overlap.db",
    ),
    (
        "backtest-invalid-symbols-one",
        ["backtest", "--symbols", "510300", "--start", "2026-07-01", "--end", "2026-09-30"],
        {},
        None,
    ),
    (
        "backtest-invalid-symbols-duplicate",
        ["backtest", "--symbols", "510300", "510300", "--start", "2026-07-01", "--end", "2026-09-30"],
        {},
        None,
    ),
    (
        "backtest-invalid-symbols-nondigit",
        ["backtest", "--symbols", "510300", "ABC123", "--start", "2026-07-01", "--end", "2026-09-30"],
        {},
        None,
    ),
    (
        "backtest-invalid-cash-zero",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-07-01", "--end", "2026-09-30", "--initial-cash", "0"],
        {},
        None,
    ),
    (
        "backtest-invalid-cash-nan",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-07-01", "--end", "2026-09-30", "--initial-cash", "nan"],
        {},
        None,
    ),
    (
        "backtest-start-after-end",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-09-30", "--end", "2026-07-01"],
        {},
        None,
    ),
    (
        "backtest-invalid-date",
        ["backtest", "--symbols", "510300", "513100", "--start", "bad-date", "--end", "2026-09-30"],
        {},
        None,
    ),
    (
        "backtest-short-evaluation",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-09-28", "--end", "2026-09-30"],
        {},
        None,
    ),
    (
        "backtest-insufficient-warmup",
        ["backtest", "--symbols", "510300", "513100", "--start", "2025-06-02", "--end", "2025-06-30", "--lookback", "120"],
        {},
        None,
    ),
    (
        "backtest-calendar-too-short",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-07-01", "--end", "2026-09-30"],
        {"calendar": CALENDAR[:250]},
        None,
    ),
    (
        "backtest-calendar-provider-error",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-07-01", "--end", "2026-09-30"],
        {"calendar_error": "ConnectionError"},
        None,
    ),
    (
        "backtest-history-provider-error",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-07-01", "--end", "2026-09-30"],
        {"history_errors": {"510300": "TimeoutError"}},
        None,
    ),
    (
        "backtest-history-missing",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-07-01", "--end", "2026-09-30"],
        {"mutation": "missing"},
        None,
    ),
    (
        "backtest-history-zero-volume",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-07-01", "--end", "2026-09-30"],
        {"mutation": "zero_volume"},
        None,
    ),
    (
        "backtest-history-out-of-range",
        ["backtest", "--symbols", "510300", "513100", "--start", "2026-07-01", "--end", "2026-09-30"],
        {"mutation": "out_of_range"},
        None,
    ),
]


def main():
    if FIXTURE_DIR.exists():
        shutil.rmtree(FIXTURE_DIR)
    FIXTURE_DIR.mkdir(parents=True)
    fixtures = {}
    for name, args, options, _initial_db in CASES:
        run_id = f"run-{name}"
        exp_id = f"exp-{name}"
        fixtures[name] = fixture_document(args, run_id, exp_id, **options)
    for name, document in fixtures.items():
        write_fixture(f"{name}.json", document)
    cases = []
    for name, args, _options, initial_db in CASES:
        cases.append(run_case(name, args, f"{name}.json", initial_db, f"run-{name}"))
    document = {
        "schema": "qagent/app-backtest-golden@1",
        "generated_by": "rust/app/tests/make_backtest_fixtures.py",
        "fixture_dir": "fixtures/backtest-commands",
        "cases": cases,
    }
    GOLDEN.parent.mkdir(parents=True, exist_ok=True)
    GOLDEN.write_text(
        json.dumps(document, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"cases={len(cases)} golden={GOLDEN.stat().st_size}B")


if __name__ == "__main__":
    main()
