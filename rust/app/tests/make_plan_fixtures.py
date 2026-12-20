"""Regenerate the plan-backed app fixtures and Python golden outputs for `rust/app`.

Run from the repository root:

    .venv\\Scripts\\python.exe rust\\app\\tests\\make_plan_fixtures.py

Writes:

    rust/app/tests/fixtures/plan-commands/*.json
    rust/app/tests/fixtures/plan-commands/review.db
    rust/app/tests/golden/plan-commands.json

Every case is executed by the ORIGINAL Python CLI (`qagent.cli.main`) in-process under
injected providers, clocks and ids (no network, no user home):

* `qagent.data._call` / `qagent.data.urlopen` serve the synthetic ETF history/calendar and
  Tencent GBK quote lines from the fixture document;
* `qagent.data._now` and `qagent.planning._now` pin the market instant;
* `qagent.store.uuid4` and `qagent.store._now` make run ids and timestamps deterministic.

The fixture documents are also what `rust/app` consumes through `QAGENT_APP_FIXTURE`, so the
Rust binary recomputes the same allocation/plan/review end to end (without Python). The
original Python source and the other crates are not modified.
"""

import contextlib
import io
import json
import os
import shutil
import sys
import tempfile
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / ".venv" / "Lib" / "site-packages"))
sys.path.insert(0, str(ROOT / "src"))

import pandas as pd  # noqa: E402

from qagent import cli, data, planning, strategy  # noqa: E402
from qagent import store as store_mod  # noqa: E402
from qagent.store import Store  # noqa: E402

FIXTURE_DIR = ROOT / "rust" / "app" / "tests" / "fixtures" / "plan-commands"
GOLDEN = ROOT / "rust" / "app" / "tests" / "golden" / "plan-commands.json"
CONFIG = ROOT / "rust" / "missing-config.json"
SCHEMA = "qagent/app-plan-fixture@1"

MARKET_TZ = timezone(timedelta(hours=8))
UTC = timezone.utc
STORE_BASE = datetime(2026, 9, 21, 8, 0, 0, 123456, tzinfo=UTC)
STORE_STEP = 1

NOW_REBALANCE = datetime(2026, 9, 21, 10, 0, 0, tzinfo=MARKET_TZ)
NOW_EXPIRED = datetime(2026, 9, 21, 15, 0, 0, tzinfo=MARKET_TZ)
NOW_WAIT = datetime(2026, 9, 23, 10, 0, 0, tzinfo=MARKET_TZ)
NOW_REVIEW = datetime(2026, 9, 22, 10, 0, 0, tzinfo=MARKET_TZ)

CALENDAR = [day.strftime("%Y-%m-%d") for day in pd.bdate_range("2026-05-01", "2026-10-02")]
SYMBOLS = list(data.ETF_UNIVERSE)
SLOPES = {symbol: -0.1 for symbol in SYMBOLS}
SLOPES.update({"513100": 1.0, "512480": 0.8, "510500": 0.6})
BASE_PRICES = {symbol: 1.0 for symbol in SYMBOLS}
BASE_PRICES.update({"513100": 2.0, "512480": 1.5})


# ---------------------------------------------------------------------------
# Fixture construction
# ---------------------------------------------------------------------------


def load_merged(path):
    """Same shallow `extends` merge as `rust/app/src/units/fixture.rs`."""
    value = json.loads(Path(path).read_text(encoding="utf-8"))
    if isinstance(value, dict) and "extends" in value:
        parent = load_merged(Path(path).parent / value["extends"])
        merged = dict(parent)
        for key, item in value.items():
            if key != "extends":
                merged[key] = item
        return merged
    return value


def write_fixture(name, value):
    (FIXTURE_DIR / name).write_text(
        json.dumps(value, ensure_ascii=False, separators=(",", ":")) + "\n",
        encoding="utf-8",
        newline="\n",
    )


def expected_dates(calendar, now):
    """The 60-session slice + signal session that `data.get_etf_allocation` requests."""
    index = pd.DatetimeIndex(pd.to_datetime(calendar))
    today = pd.Timestamp(now.astimezone(MARKET_TZ).date())
    schedule = strategy.weekly_schedule(index)
    previous = [(signal, execution) for signal, execution in schedule if execution <= today]
    upcoming = [(signal, execution) for signal, execution in schedule if execution > today]
    signal, _ = previous[-1]
    position = index.get_loc(signal)
    completed = index[index < today]
    return [
        day.date().isoformat()
        for day in index[position - strategy.LOOKBACK : index.get_loc(completed[-1]) + 1]
    ]


def make_history(calendar, now):
    wanted = set(expected_dates(calendar, now))
    history = {}
    for symbol in SYMBOLS:
        rows = []
        for index, day in enumerate(calendar):
            if day not in wanted:
                continue
            value = 100.0 + SLOPES[symbol] * index
            rows.append(
                {
                    "日期": day,
                    "开盘": float(value),
                    "最高": float(value + 1.0),
                    "最低": float(value - 1.0),
                    "收盘": float(value),
                    "成交量": 1000.0,
                }
            )
        history[symbol] = rows
    return history


def quote_line(symbol, price, stamp, change_pct=0.1):
    fields = [""] * 88
    fields[1] = data.ETF_UNIVERSE[symbol]
    fields[2] = symbol
    fields[3] = f"{price:.2f}"
    fields[6] = "100"
    fields[30] = stamp.strftime("%Y%m%d%H%M%S")
    fields[32] = f"{change_pct:.2f}"
    prefix = "sh" if symbol.startswith("5") else "sz"
    return f'v_{prefix}{symbol}="' + "~".join(fields) + '";'


def quotes_doc(stamp, prices):
    lines = [quote_line(symbol, prices[symbol], stamp) for symbol in sorted(prices)]
    raw = ("\n".join(lines) + "\n").encode("gbk")
    return {"hex": raw.hex()}


def store_doc(run_id):
    return {
        "clock_base": STORE_BASE.isoformat(),
        "clock_step_seconds": STORE_STEP,
        "run_ids": [run_id],
    }


def base_document(now, run_ids=()):
    return {
        "schema": SCHEMA,
        "now": now.isoformat(),
        "store": {
            "clock_base": STORE_BASE.isoformat(),
            "clock_step_seconds": STORE_STEP,
            "run_ids": list(run_ids),
        },
        "calendar": CALENDAR,
        "history": make_history(CALENDAR, now),
        "history_errors": {},
        "quotes": quotes_doc(now, BASE_PRICES),
    }


def extended(run_id, base, *, now=None, history=None, history_errors=None, calendar=None,
             calendar_error=None, quotes=None):
    doc = {"schema": SCHEMA, "extends": base, "store": store_doc(run_id)}
    if now is not None:
        doc["now"] = now.isoformat()
    if history is not None:
        doc["history"] = history
    if history_errors is not None:
        doc["history_errors"] = history_errors
    if calendar is not None:
        doc["calendar"] = calendar
    if calendar_error is not None:
        doc["calendar_error"] = calendar_error
    if quotes is not None:
        doc["quotes"] = quotes
    return doc


def standalone(run_id, now, *, quotes=None):
    doc = {
        "schema": SCHEMA,
        "now": now.isoformat(),
        "store": store_doc(run_id),
        "calendar": [],
        "history": {},
        "history_errors": {},
    }
    if quotes is not None:
        doc["quotes"] = quotes
    return doc


def mutate_history(base_history, symbol, mutation):
    history = json.loads(json.dumps(base_history))
    rows = history[symbol]
    if mutation == "missing":
        rows = [row for row in rows if row["日期"] != "2026-09-17"]
    elif mutation == "zero_volume":
        for row in rows:
            if row["日期"] == "2026-09-18":
                row["成交量"] = 0.0
    elif mutation == "out_of_range":
        rows.append(
            {
                "日期": "2026-09-21",
                "开盘": 200.0,
                "最高": 201.0,
                "最低": 199.0,
                "收盘": 200.0,
                "成交量": 1000.0,
            }
        )
    else:
        raise AssertionError(mutation)
    history[symbol] = rows
    return history


# ---------------------------------------------------------------------------
# Original-CLI harness
# ---------------------------------------------------------------------------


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


class FakeUrlResponse:
    def __init__(self, raw):
        self.raw = raw

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False

    def read(self):
        return self.raw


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


def fake_urlopen(fixture):
    def urlopen(request, timeout=None):
        quotes = fixture.get("quotes") or {}
        kind = quotes.get("transport_error")
        if kind:
            if kind == "TimeoutError":
                raise TimeoutError("synthetic quote timeout")
            if kind == "URLError":
                raise data.URLError("synthetic quote network error")
            raise OSError("synthetic quote error")
        return FakeUrlResponse(bytes.fromhex(quotes.get("hex", "")))

    return urlopen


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


@contextlib.contextmanager
def store_patches(clock, ids):
    with contextlib.ExitStack() as stack:
        stack.enter_context(patch.object(store_mod, "uuid4", lambda: SimpleNamespace(hex=next(ids))))
        stack.enter_context(patch.object(store_mod, "_now", clock))
        yield


@contextlib.contextmanager
def data_patches(fixture):
    now = datetime.fromisoformat(fixture["now"])
    with contextlib.ExitStack() as stack:
        stack.enter_context(patch.object(data, "_now", lambda: now.astimezone(UTC)))
        stack.enter_context(patch.object(planning, "_now", lambda: now))
        stack.enter_context(patch.object(data, "_call", side_effect=fake_call(fixture)))
        stack.enter_context(patch.object(data, "urlopen", side_effect=fake_urlopen(fixture)))
        yield


def run_cli_in_home(args, fixture, stdout=None, stderr=None):
    with data_patches(fixture), contextlib.redirect_stdout(stdout or io.StringIO()), \
            contextlib.redirect_stderr(stderr or io.StringIO()):
        return cli.main(args)


# ---------------------------------------------------------------------------
# Golden case runner
# ---------------------------------------------------------------------------


def run_case(name, args, fixture_name, initial_db, expected_run_id):
    fixture = load_merged(FIXTURE_DIR / fixture_name)
    assert fixture["store"]["run_ids"] == [expected_run_id], name
    with tempfile.TemporaryDirectory(prefix="qagent-plan-golden-") as temp:
        home = Path(temp) / "home"
        home.mkdir()
        if initial_db:
            shutil.copy2(FIXTURE_DIR / initial_db, home / "research.db")
        clock = StoreClock()
        ids = iter([expected_run_id])
        out, err = Sink(), Sink()
        with temp_env(home), store_patches(clock, ids), data_patches(fixture), \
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
            run = store.get_run(expected_run_id)
            report_path = home / "reports" / f"{expected_run_id}.md"
            report = (
                report_path.read_bytes().decode("utf-8") if report_path.is_file() else None
            )
            if (home / "reports").is_dir():
                assert sorted(p.name for p in (home / "reports").iterdir()) == (
                    [f"{expected_run_id}.md"] if report is not None else []
                ), name
            snapshot_id = None
            result = run["result"]
            if isinstance(result, dict):
                plans = result.get("action_plans") or []
                if isinstance(plans, list) and plans and isinstance(plans[-1], dict):
                    snapshot_id = plans[-1].get("snapshot_id")
                if isinstance(snapshot_id, str):
                    # `get_snapshot` checks sha256(payload) == snapshot_id.
                    store.get_snapshot(snapshot_id)
            assert run["events"] == [] and run["experiments"] == [], name
            run_document = {
                "id": run["id"],
                "question": run["question"],
                "kind": run["kind"],
                "status": run["status"],
                "created_at": run["created_at"],
                "updated_at": run["updated_at"],
                "result": result,
            }
            run_count = len(runs)
        finally:
            store.close()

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
            "snapshot_id": snapshot_id,
            "run_count": run_count,
        }
        print(
            f"{name}: code={code} run={run_document['status']} "
            f"stdout={len(stdout.encode('utf-8'))}B stderr={len(stderr.encode('utf-8'))}B "
            f"report={0 if report is None else len(report.encode('utf-8'))}B"
        )
        return document


# ---------------------------------------------------------------------------
# Review archive DB
# ---------------------------------------------------------------------------


def build_review_db():
    with tempfile.TemporaryDirectory(prefix="qagent-review-db-") as temp:
        home = Path(temp) / "home"
        home.mkdir()
        clock = StoreClock()
        ids = iter(
            [
                "arch-rebalance",
                "arch-wait",
                "arch-no-plans",
                "arch-running",
                "arch-string-result",
                "arch-bad-action",
            ]
        )
        fixture_rebalance = load_merged(FIXTURE_DIR / "_base-rebalance.json")
        fixture_wait = load_merged(FIXTURE_DIR / "_base-wait.json")
        with temp_env(home), store_patches(clock, ids):
            run_cli_in_home(
                [
                    "plan",
                    "--cash",
                    "10000",
                    "--position",
                    "513100:1000:1000",
                    "--position",
                    "512480:100:100",
                ],
                fixture_rebalance,
            )
            run_cli_in_home(["plan", "--cash", "10000"], fixture_wait)
            store = Store(home)
            store.create_run("旧记录没有方案", "plan")
            store.finish_run("arch-no-plans", {"report": "旧记录没有行动方案"}, "completed")
            store.create_run("运行中的记录", "plan")
            store.create_run("字符串结果", "plan")
            store.finish_run("arch-string-result", "原始结果", "completed")
            store.create_run("缺少动作的记录", "plan")
            store.finish_run(
                "arch-bad-action",
                {
                    "action_plans": [
                        {
                            "plan_id": "plan-x",
                            "reference_prices": {
                                "513100": {
                                    "price": 2.0,
                                    "quote_time": "2026-09-21T10:00:00+08:00",
                                }
                            },
                        }
                    ]
                },
                "completed",
            )
            store.close()
            shutil.copy2(home / "research.db", FIXTURE_DIR / "review.db")
            # Sanity: the archived plans used by review cases exist with the expected refs.
            reader = Store(home)
            try:
                archived = reader.get_run("arch-rebalance")
                plans = archived["result"]["action_plans"]
                refs = plans[-1]["reference_prices"]
                assert sorted(refs) == ["512480", "513100"], refs
                assert refs["513100"]["price"] == 2.0
                assert refs["512480"]["price"] == 1.5
                assert refs["513100"]["quote_time"] == "2026-09-21T10:00:00+08:00"
                assert reader.get_run("arch-wait")["result"]["action_plans"][-1][
                    "reference_prices"
                ] == {}
            finally:
                reader.close()


# ---------------------------------------------------------------------------
# Case definitions and fixtures
# ---------------------------------------------------------------------------


def build_fixtures():
    if FIXTURE_DIR.exists():
        shutil.rmtree(FIXTURE_DIR)
    FIXTURE_DIR.mkdir(parents=True)

    rebalance = base_document(NOW_REBALANCE)
    wait = base_document(NOW_WAIT)
    write_fixture("_base-rebalance.json", rebalance)
    write_fixture("_base-wait.json", wait)

    rebalance_history = rebalance["history"]
    review_quotes = quotes_doc(NOW_REVIEW, {"513100": 2.20, "512480": 1.37})
    review_stale_quotes = {
        "hex": (
            quote_line("513100", 2.20, NOW_REVIEW)
            + "\n"
            + quote_line("512480", 1.37, datetime(2026, 9, 21, 10, 0, 0, tzinfo=MARKET_TZ))
            + "\n"
        ).encode("gbk").hex()
    }
    review_missing_quotes = {"hex": (quote_line("513100", 2.20, NOW_REVIEW) + "\n").encode("gbk").hex()}
    plan_missing_quotes = {"hex": (quote_line("513100", 2.0, NOW_REBALANCE) + "\n").encode("gbk").hex()}
    plan_stale_quotes = quotes_doc(
        datetime(2026, 9, 18, 15, 0, 0, tzinfo=MARKET_TZ), BASE_PRICES
    )

    fixtures = {
        # allocation cases
        "alloc-rebalance.json": extended("run-alloc-rebalance", "_base-rebalance.json"),
        "alloc-wait.json": extended("run-alloc-wait", "_base-wait.json"),
        "alloc-expired.json": extended(
            "run-alloc-expired", "_base-rebalance.json", now=NOW_EXPIRED
        ),
        "alloc-blocked-missing.json": extended(
            "run-alloc-blocked-missing",
            "_base-rebalance.json",
            history=mutate_history(rebalance_history, "510300", "missing"),
        ),
        "alloc-blocked-zero-volume.json": extended(
            "run-alloc-blocked-zero-volume",
            "_base-rebalance.json",
            history=mutate_history(rebalance_history, "510300", "zero_volume"),
        ),
        "alloc-blocked-out-of-range.json": extended(
            "run-alloc-blocked-out-of-range",
            "_base-rebalance.json",
            history=mutate_history(rebalance_history, "510300", "out_of_range"),
        ),
        "alloc-blocked-provider.json": extended(
            "run-alloc-blocked-provider",
            "_base-rebalance.json",
            history_errors={"510300": "TimeoutError"},
        ),
        "alloc-blocked-calendar-short.json": extended(
            "run-alloc-blocked-calendar-short",
            "_base-rebalance.json",
            calendar=CALENDAR[:30],
        ),
        "alloc-blocked-calendar-error.json": extended(
            "run-alloc-blocked-calendar-error",
            "_base-rebalance.json",
            calendar_error="ConnectionError",
        ),
        # plan cases
        "plan-rebalance.json": extended("run-plan-rebalance", "_base-rebalance.json"),
        "plan-rebalance-no-positions.json": extended(
            "run-plan-rebalance-no-positions", "_base-rebalance.json"
        ),
        "plan-fee-options.json": extended("run-plan-fee-options", "_base-rebalance.json"),
        "plan-wait.json": extended("run-plan-wait", "_base-wait.json"),
        "plan-expired.json": extended(
            "run-plan-expired", "_base-rebalance.json", now=NOW_EXPIRED
        ),
        "plan-data-blocked.json": extended(
            "run-plan-data-blocked",
            "_base-rebalance.json",
            history=mutate_history(rebalance_history, "510300", "missing"),
        ),
        "plan-quotes-error.json": extended(
            "run-plan-quotes-error",
            "_base-rebalance.json",
            quotes={"transport_error": "TimeoutError"},
        ),
        "plan-quotes-missing.json": extended(
            "run-plan-quotes-missing", "_base-rebalance.json", quotes=plan_missing_quotes
        ),
        "plan-quotes-stale.json": extended(
            "run-plan-quotes-stale", "_base-rebalance.json", quotes=plan_stale_quotes
        ),
        "plan-invalid-position.json": extended(
            "run-plan-invalid-position", "_base-rebalance.json"
        ),
        "plan-invalid-position-int.json": extended(
            "run-plan-invalid-position-int", "_base-rebalance.json"
        ),
        "plan-invalid-position-count.json": extended(
            "run-plan-invalid-position-count", "_base-rebalance.json"
        ),
        "plan-invalid-cash.json": extended("run-plan-invalid-cash", "_base-rebalance.json"),
        "plan-invalid-fee.json": extended("run-plan-invalid-fee", "_base-rebalance.json"),
        "plan-negative-fee.json": extended("run-plan-negative-fee", "_base-rebalance.json"),
        "plan-bad-position-bounds.json": extended(
            "run-plan-bad-position-bounds", "_base-rebalance.json"
        ),
        "plan-bad-symbol.json": extended("run-plan-bad-symbol", "_base-rebalance.json"),
        "plan-cash-too-large.json": extended(
            "run-plan-cash-too-large", "_base-rebalance.json"
        ),
        "plan-cash-nan.json": extended("run-plan-cash-nan", "_base-rebalance.json"),
        # review cases
        "review-ok.json": standalone(
            "run-review-success", NOW_REVIEW, quotes=review_quotes
        ),
        "review-stale.json": standalone(
            "run-review-partial-stale", NOW_REVIEW, quotes=review_stale_quotes
        ),
        "review-missing.json": standalone(
            "run-review-partial-missing", NOW_REVIEW, quotes=review_missing_quotes
        ),
        "review-error.json": standalone(
            "run-review-error", NOW_REVIEW, quotes={"transport_error": "TimeoutError"}
        ),
        "review-no-ref.json": standalone("run-review-no-reference", NOW_REVIEW),
        "review-missing-run.json": standalone("run-review-missing-run", NOW_REVIEW),
        "review-no-plans.json": standalone("run-review-no-plans", NOW_REVIEW),
        "review-running.json": standalone("run-review-running", NOW_REVIEW),
        "review-string-result.json": standalone("run-review-string-result", NOW_REVIEW),
        "review-bad-action.json": standalone(
            "run-review-bad-action", NOW_REVIEW, quotes=review_quotes
        ),
    }
    for name, document in fixtures.items():
        write_fixture(name, document)
    return fixtures


CASES = [
    # name, args, fixture, initial_db, expected_run_id
    ("alloc-rebalance", ["allocation"], "alloc-rebalance.json", None, "run-alloc-rebalance"),
    ("alloc-wait", ["allocation"], "alloc-wait.json", None, "run-alloc-wait"),
    ("alloc-expired", ["allocation"], "alloc-expired.json", None, "run-alloc-expired"),
    (
        "alloc-blocked-missing",
        ["allocation"],
        "alloc-blocked-missing.json",
        None,
        "run-alloc-blocked-missing",
    ),
    (
        "alloc-blocked-zero-volume",
        ["allocation"],
        "alloc-blocked-zero-volume.json",
        None,
        "run-alloc-blocked-zero-volume",
    ),
    (
        "alloc-blocked-out-of-range",
        ["allocation"],
        "alloc-blocked-out-of-range.json",
        None,
        "run-alloc-blocked-out-of-range",
    ),
    (
        "alloc-blocked-provider",
        ["allocation"],
        "alloc-blocked-provider.json",
        None,
        "run-alloc-blocked-provider",
    ),
    (
        "alloc-blocked-calendar-short",
        ["allocation"],
        "alloc-blocked-calendar-short.json",
        None,
        "run-alloc-blocked-calendar-short",
    ),
    (
        "alloc-blocked-calendar-error",
        ["allocation"],
        "alloc-blocked-calendar-error.json",
        None,
        "run-alloc-blocked-calendar-error",
    ),
    (
        "plan-rebalance",
        [
            "plan",
            "--cash",
            "10000",
            "--position",
            "513100:5000:5000",
            "--position",
            "510300:200:200",
        ],
        "plan-rebalance.json",
        None,
        "run-plan-rebalance",
    ),
    (
        "plan-fee-options",
        [
            "plan",
            "--cash",
            "10000",
            "--position",
            "513100:5000:5000",
            "--fee-bps",
            "2.5",
            "--min-fee",
            "1",
        ],
        "plan-fee-options.json",
        None,
        "run-plan-fee-options",
    ),
    (
        "plan-rebalance-no-positions",
        ["plan", "--cash", "10000"],
        "plan-rebalance-no-positions.json",
        None,
        "run-plan-rebalance-no-positions",
    ),
    (
        "plan-wait",
        ["plan", "--cash", "10000", "--position", "513100:5000:5000"],
        "plan-wait.json",
        None,
        "run-plan-wait",
    ),
    (
        "plan-expired",
        ["plan", "--cash", "10000"],
        "plan-expired.json",
        None,
        "run-plan-expired",
    ),
    (
        "plan-data-blocked",
        ["plan", "--cash", "10000"],
        "plan-data-blocked.json",
        None,
        "run-plan-data-blocked",
    ),
    (
        "plan-quotes-error",
        ["plan", "--cash", "10000", "--position", "513100:5000:5000"],
        "plan-quotes-error.json",
        None,
        "run-plan-quotes-error",
    ),
    (
        "plan-quotes-missing",
        ["plan", "--cash", "10000", "--position", "513100:5000:5000"],
        "plan-quotes-missing.json",
        None,
        "run-plan-quotes-missing",
    ),
    (
        "plan-quotes-stale",
        ["plan", "--cash", "10000", "--position", "513100:5000:5000"],
        "plan-quotes-stale.json",
        None,
        "run-plan-quotes-stale",
    ),
    (
        "plan-invalid-position",
        ["plan", "--cash", "10000", "--position", "broken"],
        "plan-invalid-position.json",
        None,
        "run-plan-invalid-position",
    ),
    (
        "plan-invalid-position-int",
        ["plan", "--cash", "10000", "--position", "510300:x:y"],
        "plan-invalid-position-int.json",
        None,
        "run-plan-invalid-position-int",
    ),
    (
        "plan-invalid-position-count",
        ["plan", "--cash", "10000", "--position", "510300:1:1:1"],
        "plan-invalid-position-count.json",
        None,
        "run-plan-invalid-position-count",
    ),
    (
        "plan-invalid-cash",
        ["plan", "--cash=-5", "--position", "510300:100:100"],
        "plan-invalid-cash.json",
        None,
        "run-plan-invalid-cash",
    ),
    (
        "plan-cash-too-large",
        ["plan", "--cash", "10000000001", "--position", "510300:100:100"],
        "plan-cash-too-large.json",
        None,
        "run-plan-cash-too-large",
    ),
    (
        "plan-cash-nan",
        ["plan", "--cash", "nan"],
        "plan-cash-nan.json",
        None,
        "run-plan-cash-nan",
    ),
    (
        "plan-invalid-fee",
        ["plan", "--cash", "10000", "--fee-bps", "2000"],
        "plan-invalid-fee.json",
        None,
        "run-plan-invalid-fee",
    ),
    (
        "plan-negative-fee",
        ["plan", "--cash", "10000", "--fee-bps", "-5"],
        "plan-negative-fee.json",
        None,
        "run-plan-negative-fee",
    ),
    (
        "plan-bad-position-bounds",
        ["plan", "--cash", "10000", "--position", "510300:100:200"],
        "plan-bad-position-bounds.json",
        None,
        "run-plan-bad-position-bounds",
    ),
    (
        "plan-bad-symbol",
        ["plan", "--cash", "10000", "--position", "abc:100:100"],
        "plan-bad-symbol.json",
        None,
        "run-plan-bad-symbol",
    ),
    (
        "review-success",
        ["review", "arch-rebalance"],
        "review-ok.json",
        "review.db",
        "run-review-success",
    ),
    (
        "review-partial-stale",
        ["review", "arch-rebalance"],
        "review-stale.json",
        "review.db",
        "run-review-partial-stale",
    ),
    (
        "review-partial-missing",
        ["review", "arch-rebalance"],
        "review-missing.json",
        "review.db",
        "run-review-partial-missing",
    ),
    (
        "review-error",
        ["review", "arch-rebalance"],
        "review-error.json",
        "review.db",
        "run-review-error",
    ),
    (
        "review-no-reference",
        ["review", "arch-wait"],
        "review-no-ref.json",
        "review.db",
        "run-review-no-reference",
    ),
    (
        "review-missing-run",
        ["review", "no-such-run"],
        "review-missing-run.json",
        "review.db",
        "run-review-missing-run",
    ),
    (
        "review-no-plans",
        ["review", "arch-no-plans"],
        "review-no-plans.json",
        "review.db",
        "run-review-no-plans",
    ),
    (
        "review-running",
        ["review", "arch-running"],
        "review-running.json",
        "review.db",
        "run-review-running",
    ),
    (
        "review-string-result",
        ["review", "arch-string-result"],
        "review-string-result.json",
        "review.db",
        "run-review-string-result",
    ),
    (
        "review-missing-action",
        ["review", "arch-bad-action"],
        "review-bad-action.json",
        "review.db",
        "run-review-bad-action",
    ),
]


def main():
    build_fixtures()
    build_review_db()
    cases = []
    for name, args, fixture, initial_db, run_id in CASES:
        cases.append(run_case(name, args, fixture, initial_db, run_id))
    document = {
        "schema": "qagent/app-plan-golden@1",
        "generated_by": "rust/app/tests/make_plan_fixtures.py",
        "fixture_dir": "fixtures/plan-commands",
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
