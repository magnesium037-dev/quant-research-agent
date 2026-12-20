"""Regenerate the `paper` app fixtures, seeded states and Python golden outputs for `rust/app`.

Run from the repository root:

    .venv\\Scripts\\python.exe rust\\app\\tests\\make_paper_fixtures.py

Writes:

    rust/app/tests/fixtures/paper-commands/_base.json
    rust/app/tests/fixtures/paper-commands/<case>.json
    rust/app/tests/fixtures/paper-commands/state-*.json
    rust/app/tests/fixtures/paper-commands/bad-state.json
    rust/app/tests/golden/paper-commands.json

Every case is executed by the ORIGINAL Python CLI (`qagent.cli.main`) in-process under injected
providers, clocks and ids (no network, no user home):

* `qagent.data._call` serves the synthetic ten-ETF history/calendar from the fixture document;
* `qagent.data._now`, `qagent.paper.datetime` and `qagent.paper.uuid` pin fetched_at, `_today`
  and the session id;
* `qagent.store.uuid4` / `qagent.store._now` make the paper-creation run id and timestamps
  deterministic.

The fixture documents are also what `rust/app` consumes through `QAGENT_APP_FIXTURE`, so the
Rust binary recomputes the same list/status/export/step/create outputs, state files, export
files, run rows and exit codes end to end (without Python or the network). The original Python
source and the other crates are not modified.
"""

import contextlib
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

from qagent import cli, data, strategy  # noqa: E402
from qagent import paper as paper_mod  # noqa: E402
from qagent import store as store_mod  # noqa: E402
from qagent.store import Store  # noqa: E402

FIXTURE_DIR = ROOT / "rust" / "app" / "tests" / "fixtures" / "paper-commands"
GOLDEN = ROOT / "rust" / "app" / "tests" / "golden" / "paper-commands.json"
CONFIG = ROOT / "rust" / "missing-config.json"
SCHEMA = "qagent/app-plan-fixture@1"

MARKET_TZ = timezone(timedelta(hours=8))
UTC = timezone.utc
STORE_BASE = datetime(2026, 4, 27, 1, 0, 0, 200000, tzinfo=UTC)
STORE_STEP = 1
NOW = datetime(2026, 4, 27, 10, 0, 0, tzinfo=MARKET_TZ)
START = "2026-04-20"
END = "2026-04-24"

CALENDAR = [day.strftime("%Y-%m-%d") for day in pd.bdate_range("2026-01-05", "2026-04-27")]
SYMBOLS = sorted(data.ETF_UNIVERSE)

SID_ACTIVE = "0a000000000000000000000000000001"
SID_PROGRESS = "0b000000000000000000000000000002"
SID_COMPLETED = "0c000000000000000000000000000003"
SID_CREATE_DEFAULT = "0d000000000000000000000000000004"
SID_CREATE_CASH = "0e000000000000000000000000000005"
SID_CREATE_BAD_DATE = "0f000000000000000000000000000006"
SID_CREATE_CALENDAR = "10000000000000000000000000000007"
SID_CREATE_HISTORY = "11000000000000000000000000000008"
SID_CREATE_BAD_CASH = "12000000000000000000000000000009"
MISSING_SID = "ffffffffffffffffffffffffffffffff"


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


def expected_dates():
    days = pd.DatetimeIndex(pd.to_datetime(CALENDAR))
    first, last = date.fromisoformat(START), date.fromisoformat(END)
    evaluation = days[(days >= pd.Timestamp(first)) & (days <= pd.Timestamp(last))]
    prior = [(s, e) for s, e in strategy.weekly_schedule(days) if e <= evaluation[0]]
    warmup = days.get_loc(prior[-1][0]) - strategy.LOOKBACK
    final = days.get_loc(evaluation[-1])
    return [day.date().isoformat() for day in days[warmup : final + 1]]


def build_history(expected):
    calendar_index = {day: index for index, day in enumerate(CALENDAR)}
    history = {}
    for order, symbol in enumerate(SYMBOLS):
        base = 1.0 + 0.2 * order
        slope = (-0.0006 + 0.0014 * order / (len(SYMBOLS) - 1)) * 100.0
        amplitude = 0.04 + 0.004 * order
        phase = 0.7 * order
        rows = []
        for day in expected:
            i = calendar_index[day]
            close = base * (1.0 + (slope / 100.0) * i + amplitude * math.sin(i / 8.0 + phase))
            close = round(close, 4)
            opening = round(close * (1.0 + 0.002 * math.sin(i * 0.6 + phase)), 4)
            high = round(max(opening, close) * 1.01, 4)
            low = round(min(opening, close) * 0.99, 4)
            rows.append(
                {
                    "日期": day,
                    "开盘": opening,
                    "最高": high,
                    "最低": low,
                    "收盘": close,
                    "成交量": 1000.0 + (i % 11) * 10.0,
                }
            )
        history[symbol] = rows
    return history


def base_fixture():
    return {
        "schema": SCHEMA,
        "now": NOW.isoformat(),
        "store": {
            "clock_base": STORE_BASE.isoformat(),
            "clock_step_seconds": STORE_STEP,
            "run_ids": [],
        },
        "calendar": CALENDAR,
        "history": build_history(expected_dates()),
        "history_errors": {},
    }


def case_fixture(run_ids=(), paper_session_id=None, calendar_error=None, history_errors=None,
                 calendar=None):
    document = {
        "schema": SCHEMA,
        "extends": "_base.json",
        "store": {
            "clock_base": STORE_BASE.isoformat(),
            "clock_step_seconds": STORE_STEP,
            "run_ids": list(run_ids),
        },
    }
    if paper_session_id is not None:
        document["paper_session_id"] = paper_session_id
    if calendar_error is not None:
        document["calendar_error"] = calendar_error
    if history_errors is not None:
        document["history_errors"] = history_errors
    if calendar is not None:
        document["calendar"] = calendar
    return document


class StoreClock:
    def __init__(self):
        self.seconds = 0

    def __call__(self):
        value = (STORE_BASE + timedelta(seconds=self.seconds * STORE_STEP)).isoformat()
        self.seconds += 1
        return value


class Sink:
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


@contextlib.contextmanager
def data_patches(fixture):
    with contextlib.ExitStack() as stack:
        stack.enter_context(patch.object(data, "_now", lambda: NOW.astimezone(UTC)))
        stack.enter_context(patch.object(data, "_call", side_effect=fake_call(fixture)))
        yield


@contextlib.contextmanager
def paper_patches(session_id):
    with contextlib.ExitStack() as stack:
        stack.enter_context(patch.object(paper_mod, "datetime", FixedDateTime))
        stack.enter_context(
            patch.object(
                paper_mod,
                "uuid",
                SimpleNamespace(uuid4=lambda: SimpleNamespace(hex=session_id)),
            )
        )
        yield


@contextlib.contextmanager
def store_patches(clock, ids):
    with contextlib.ExitStack() as stack:
        stack.enter_context(patch.object(store_mod, "uuid4", lambda: SimpleNamespace(hex=next(ids))))
        stack.enter_context(patch.object(store_mod, "_now", clock))
        yield


def run_cli(args, fixture, *, session_id=None, ids=(), home=None, stdout=None, stderr=None):
    with contextlib.ExitStack() as stack:
        if home is not None:
            stack.enter_context(temp_env(home))
        stack.enter_context(data_patches(fixture))
        if session_id is not None:
            stack.enter_context(paper_patches(session_id))
        stack.enter_context(store_patches(StoreClock(), iter(ids)))
        stack.enter_context(contextlib.redirect_stdout(stdout or io.StringIO()))
        stack.enter_context(contextlib.redirect_stderr(stderr or io.StringIO()))
        return cli.main(args)


def make_state(seed_name, session_id, steps, fixture):
    with tempfile.TemporaryDirectory(prefix="qagent-paper-seed-") as temp:
        home = Path(temp) / "home"
        home.mkdir()
        out, err = Sink(), Sink()
        code = run_cli(
            ["paper", "create", "--start", START, "--end", END],
            fixture,
            session_id=session_id,
            ids=[f"seed-run-{seed_name}"],
            home=home,
            stdout=out.text,
            stderr=err.text,
        )
        assert code == 0, err.bytes().decode("utf-8")
        for action, summary in steps:
            out, err = Sink(), Sink()
            code = run_cli(
                ["paper", "step", session_id, "--action", action, "--summary", summary],
                fixture,
                session_id=session_id,
                home=home,
                stdout=out.text,
                stderr=err.text,
            )
            assert code == 0, err.bytes().decode("utf-8")
        shutil.copy2(home / "paper" / f"{session_id}.json", FIXTURE_DIR / seed_name)


def run_case(name, args, fixture_name, paper_files):
    fixture = load_merged(FIXTURE_DIR / fixture_name)
    with tempfile.TemporaryDirectory(prefix="qagent-paper-golden-") as temp:
        home = Path(temp) / "home"
        home.mkdir()
        for relative, source in paper_files.items():
            target = home.joinpath(*relative.split("/"))
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(FIXTURE_DIR / source, target)
        out, err = Sink(), Sink()
        ids = fixture["store"]["run_ids"]
        session_id = fixture.get("paper_session_id")
        code = run_cli(
            args,
            fixture,
            session_id=session_id,
            ids=ids,
            home=home,
            stdout=out.text,
            stderr=err.text,
        )
        stdout = out.bytes().decode("utf-8")
        stderr = err.bytes().decode("utf-8")
        resolved_home = str(home.resolve())
        # JSON-encoded output (e.g. `paper export`'s path) carries doubled backslashes on Windows.
        escaped_home = resolved_home.replace("\\", "\\\\")
        stdout = stdout.replace(escaped_home, "{HOME}").replace(resolved_home, "{HOME}")
        stderr = stderr.replace(escaped_home, "{HOME}").replace(resolved_home, "{HOME}")

        store = Store(home)
        try:
            runs = [store.get_run(row["id"]) for row in store.list_runs()]
        finally:
            store.close()

        document = {
            "name": name,
            "args": args,
            "fixture": fixture_name,
            "paper_files": paper_files,
            "env": {"LLM_API_KEY": None, "FEISHU_APP_SECRET": None},
            "code": code,
            "stdout": stdout,
            "stderr": stderr,
            "runs": runs,
        }
        if name.startswith("paper-create") or name.startswith("paper-step"):
            state_files = {}
            paper_dir = home / "paper"
            if paper_dir.is_dir():
                for path in sorted(paper_dir.glob("*.json")):
                    state_files[f"paper/{path.name}"] = path.read_bytes().decode("utf-8")
            document["state_files"] = state_files
        if args[1:2] == ["export"]:
            export_files = {}
            exports_dir = home / "paper" / "exports"
            if exports_dir.is_dir():
                for path in sorted(exports_dir.iterdir()):
                    if path.is_file():
                        export_files[f"paper/exports/{path.name}"] = path.read_bytes().decode(
                            "utf-8"
                        )
            document["export_files"] = export_files
        print(
            f"{name}: code={code} runs={len(runs)} stdout={len(stdout.encode('utf-8'))}B "
            f"stderr={len(stderr.encode('utf-8'))}B"
        )
        return document


CASES = [
    ("paper-list-empty", ["paper", "list"], "_base.json", {}),
    (
        "paper-list-seeded",
        ["paper", "list"],
        "_base.json",
        {"paper/" + SID_PROGRESS + ".json": "state-progress.json"},
    ),
    (
        "paper-list-skips-invalid",
        ["paper", "list"],
        "_base.json",
        {
            "paper/" + SID_PROGRESS + ".json": "state-progress.json",
            "paper/notes.json": "bad-state.json",
            "paper/" + MISSING_SID + ".json": "bad-state.json",
        },
    ),
    (
        "paper-status-active",
        ["paper", "status", SID_ACTIVE],
        "_base.json",
        {"paper/" + SID_ACTIVE + ".json": "state-active.json"},
    ),
    (
        "paper-status-progress",
        ["paper", "status", SID_PROGRESS],
        "_base.json",
        {"paper/" + SID_PROGRESS + ".json": "state-progress.json"},
    ),
    (
        "paper-status-completed",
        ["paper", "status", SID_COMPLETED],
        "_base.json",
        {"paper/" + SID_COMPLETED + ".json": "state-completed.json"},
    ),
    ("paper-status-missing-valid", ["paper", "status", MISSING_SID], "_base.json", {}),
    ("paper-status-invalid-id", ["paper", "status", "nonexistent"], "_base.json", {}),
    (
        "paper-export-progress",
        ["paper", "export", SID_PROGRESS],
        "_base.json",
        {"paper/" + SID_PROGRESS + ".json": "state-progress.json"},
    ),
    (
        "paper-export-limit-one",
        ["paper", "export", SID_PROGRESS, "--limit", "1"],
        "_base.json",
        {"paper/" + SID_PROGRESS + ".json": "state-progress.json"},
    ),
    (
        "paper-export-limit-zero",
        ["paper", "export", SID_PROGRESS, "--limit", "0"],
        "_base.json",
        {"paper/" + SID_PROGRESS + ".json": "state-progress.json"},
    ),
    (
        "paper-export-invalid-id",
        ["paper", "export", "../escape"],
        "_base.json",
        {"paper/" + SID_PROGRESS + ".json": "state-progress.json"},
    ),
    (
        "paper-step-execute",
        ["paper", "step", SID_ACTIVE, "--action", "execute", "--summary", "首次调仓"],
        "_base.json",
        {"paper/" + SID_ACTIVE + ".json": "state-active.json"},
    ),
    (
        "paper-step-hold",
        ["paper", "step", SID_PROGRESS, "--action", "hold", "--summary", "继续等待"],
        "_base.json",
        {"paper/" + SID_PROGRESS + ".json": "state-progress.json"},
    ),
    (
        "paper-step-rejected-summary",
        ["paper", "step", SID_ACTIVE, "--action", "execute", "--summary", "长" * 601],
        "_base.json",
        {"paper/" + SID_ACTIVE + ".json": "state-active.json"},
    ),
    (
        "paper-step-completed",
        ["paper", "step", SID_COMPLETED, "--action", "hold", "--summary", "完成"],
        "_base.json",
        {"paper/" + SID_COMPLETED + ".json": "state-completed.json"},
    ),
    (
        "paper-step-missing",
        ["paper", "step", "nonexistent", "--action", "hold", "--summary", "等待"],
        "_base.json",
        {},
    ),
    (
        "paper-create-default",
        ["paper", "create", "--start", START, "--end", END],
        "create-default.json",
        {},
    ),
    (
        "paper-create-cash",
        [
            "paper", "create", "--start", START, "--end", END, "--initial-cash", "50000.5",
            "--source", "akshare",
        ],
        "create-cash.json",
        {},
    ),
    (
        "paper-create-bad-date",
        ["paper", "create", "--start", "bad-date", "--end", END],
        "create-bad-date.json",
        {},
    ),
    (
        "paper-create-calendar-error",
        ["paper", "create", "--start", START, "--end", END],
        "create-calendar-error.json",
        {},
    ),
    (
        "paper-create-history-error",
        ["paper", "create", "--start", START, "--end", END],
        "create-history-error.json",
        {},
    ),
    (
        "paper-create-bad-cash",
        ["paper", "create", "--start", START, "--end", END, "--initial-cash", "0"],
        "create-bad-cash.json",
        {},
    ),
]


def main():
    if FIXTURE_DIR.exists():
        shutil.rmtree(FIXTURE_DIR)
    FIXTURE_DIR.mkdir(parents=True)
    base = base_fixture()
    write_fixture("_base.json", base)
    write_fixture("create-default.json", case_fixture(
        run_ids=["run-paper-create-default"], paper_session_id=SID_CREATE_DEFAULT))
    write_fixture("create-cash.json", case_fixture(
        run_ids=["run-paper-create-cash"], paper_session_id=SID_CREATE_CASH))
    write_fixture("create-bad-date.json", case_fixture(
        run_ids=["run-paper-create-bad-date"], paper_session_id=SID_CREATE_BAD_DATE))
    write_fixture("create-calendar-error.json", case_fixture(
        run_ids=["run-paper-create-calendar-error"], paper_session_id=SID_CREATE_CALENDAR,
        calendar_error="ConnectionError"))
    write_fixture("create-history-error.json", case_fixture(
        run_ids=["run-paper-create-history-error"], paper_session_id=SID_CREATE_HISTORY,
        history_errors={"510300": "TimeoutError"}))
    write_fixture("create-bad-cash.json", case_fixture(
        run_ids=["run-paper-create-bad-cash"], paper_session_id=SID_CREATE_BAD_CASH))
    (FIXTURE_DIR / "bad-state.json").write_text("{not json\n", encoding="utf-8", newline="\n")

    make_state("state-active.json", SID_ACTIVE, [], base)
    make_state(
        "state-progress.json",
        SID_PROGRESS,
        [("execute", "首次调仓"), ("hold", "继续等待")],
        base,
    )
    make_state(
        "state-completed.json",
        SID_COMPLETED,
        [("execute", "首次调仓"), ("hold", "等待"), ("hold", "等待"), ("hold", "等待"), ("hold", "完成")],
        base,
    )

    cases = []
    for name, args, fixture_name, paper_files in CASES:
        cases.append(run_case(name, args, fixture_name, paper_files))
    document = {
        "schema": "qagent/app-paper-golden@1",
        "generated_by": "rust/app/tests/make_paper_fixtures.py",
        "fixture_dir": "fixtures/paper-commands",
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
