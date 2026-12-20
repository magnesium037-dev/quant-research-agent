"""Regenerate the `episode status|export|assess` app fixtures and Python golden outputs.

Run from the repository root:

    .venv\\Scripts\\python.exe rust\\app\\tests\\make_episode_fixtures.py

Writes:

    rust/app/tests/fixtures/episode-commands/state-active.json
    rust/app/tests/fixtures/episode-commands/state-completed.json
    rust/app/tests/fixtures/episode-commands/bad-state.json
    rust/app/tests/golden/episode-commands.json

The two episode state files are produced by the ORIGINAL Python `qagent.episode` API with a
synthetic 67-session history/calendar and pinned clock/uuid (`create_episode`, then one
`decide_episode` wait step for the completed state). Every golden row is the original
`qagent.cli.main` output on a temporary home seeded with those files (no network, no model,
no user home). Export files are recorded byte for byte; temp-home paths are templated as
`{HOME}`.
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
sys.path.insert(0, str(ROOT / "tests"))

import pandas as pd  # noqa: E402

from qagent import cli, episode as episode_mod  # noqa: E402
from qagent import store as store_mod  # noqa: E402

FIXTURE_DIR = ROOT / "rust" / "app" / "tests" / "fixtures" / "episode-commands"
GOLDEN = ROOT / "rust" / "app" / "tests" / "golden" / "episode-commands.json"
CONFIG = ROOT / "rust" / "missing-config.json"

MARKET_TZ = timezone(timedelta(hours=8))
UTC = timezone.utc
FIXED_NOW = datetime(2025, 3, 11, 10, 0, 0, tzinfo=MARKET_TZ)
START = "2025-03-10"
END = "2025-03-10"

ID_ACTIVE = "a1000000000000000000000000000001"
ID_COMPLETED = "a2000000000000000000000000000002"
ID_BAD = "a3000000000000000000000000000003"
ID_MISSING = "ffffffffffffffffffffffffffffffff"
STEP_WAIT = "b2000000000000000000000000000002"


class FixedDateTime(datetime):
    @classmethod
    def now(cls, tz=None):
        return FIXED_NOW.astimezone(tz) if tz is not None else FIXED_NOW.replace(tzinfo=None)


class Sink:
    def __init__(self):
        self._raw = io.BytesIO()
        self.text = io.TextIOWrapper(self._raw, encoding="utf-8", newline=os.linesep)

    def bytes(self):
        self.text.flush()
        return self._raw.getvalue()


def calendar_dates():
    return pd.bdate_range("2024-09-02", "2025-03-12")


def build_history(expected):
    rows = []
    for index, day in enumerate(expected):
        close = round(4.0 + 0.01 * index + 0.05 * ((index % 7) - 3), 4)
        opening = round(close * 0.998, 4)
        high = round(max(opening, close) * 1.004, 4)
        low = round(min(opening, close) * 0.996, 4)
        rows.append(
            {
                "Open": opening,
                "High": high,
                "Low": low,
                "Close": close,
                "Volume": 1000.0 + (index % 9) * 10.0,
            }
        )
    frame = pd.DataFrame(rows)
    frame.index = pd.DatetimeIndex(pd.to_datetime(expected))
    frame.attrs = {
        "source": "fixture-synthetic",
        "adjust": "hfq",
        "fetched_at": FIXED_NOW.astimezone(UTC).isoformat(),
    }
    return frame


def expected_days(calendar):
    days = pd.DatetimeIndex(calendar)
    first_pos = days.get_loc(pd.Timestamp(START))
    final_pos = days.get_loc(pd.Timestamp(END))
    assert first_pos >= 66
    return days[first_pos - 66 : final_pos + 1]


WAIT_DECISION = {
    "action": "wait",
    "symbol": None,
    "target_weight": None,
    "reasoning_summary": "合成等待决策：当前证据不足以承担风险，保留现金等待更多确认。",
    "hypothesis": "等待更多当时可见的证据再决定是否入场。",
    "alternatives": [
        {"action": "buy", "reason": "若价格与量能同时确认则入场，但当前缺少确认。"},
        {"action": "wait", "reason": "保留现金，等待下一时点的证据。"},
        {"action": "hold", "reason": "当前没有持仓，持有与等待等价但等待更明确。"},
    ],
    "risk_plan": {"max_loss_pct": 5},
    "management": {"status": "none"},
    "uncertainties": ["合成测试数据不代表真实市场。"],
    "evidence_ids": [],
    "metric_refs": [],
}


@contextlib.contextmanager
def temp_env(home):
    names = (
        "QAGENT_HOME",
        "QAGENT_CONFIG",
        "LLM_API_KEY",
        "LLM_MODEL",
        "LLM_BASE_URL",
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
def episode_patches(ids):
    with contextlib.ExitStack() as stack:
        stack.enter_context(patch.object(episode_mod, "datetime", FixedDateTime))
        stack.enter_context(
            patch.object(
                episode_mod,
                "uuid",
                SimpleNamespace(uuid4=lambda: SimpleNamespace(hex=next(ids))),
            )
        )
        yield


def create_states():
    calendar = calendar_dates()
    expected = [day.date().isoformat() for day in expected_days(calendar)]
    history = build_history(expected)
    opportunity = {
        "event": "合成事件：测试用候选机会线索。",
        "hypothesis": "合成假设：测试用待验证命题。",
        "discovery_scope": "user_supplied_research_lead",
    }

    with tempfile.TemporaryDirectory(prefix="qagent-episode-seed-") as temp:
        home = Path(temp) / "home"
        home.mkdir()
        ids = iter([ID_ACTIVE])
        with episode_patches(ids):
            created = episode_mod.create_episode(
                home,
                START,
                END,
                symbols=["510300"],
                initial_cash=100000,
                histories={"510300": history},
                calendar=calendar,
                sources=[],
                opportunity=opportunity,
            )
            assert created["episode_id"] == ID_ACTIVE, created["episode_id"]
        shutil.copy2(home / "episodes" / f"{ID_ACTIVE}.json", FIXTURE_DIR / "state-active.json")

    with tempfile.TemporaryDirectory(prefix="qagent-episode-seed-") as temp:
        home = Path(temp) / "home"
        home.mkdir()
        ids = iter([ID_COMPLETED, STEP_WAIT])
        with episode_patches(ids):
            created = episode_mod.create_episode(
                home,
                START,
                END,
                symbols=["510300"],
                initial_cash=100000,
                histories={"510300": history},
                calendar=calendar,
                sources=[],
                opportunity=opportunity,
            )
            assert created["episode_id"] == ID_COMPLETED, created["episode_id"]
            decided = episode_mod.decide_episode(home, ID_COMPLETED, WAIT_DECISION)
            assert decided["status"] == "completed", decided["status"]
        shutil.copy2(
            home / "episodes" / f"{ID_COMPLETED}.json", FIXTURE_DIR / "state-completed.json"
        )

    (FIXTURE_DIR / "bad-state.json").write_text(
        json.dumps({"version": 1, "episode_id": ID_BAD}, ensure_ascii=False) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(
        "states written:",
        ", ".join(
            f"{name}={len((FIXTURE_DIR / name).read_bytes())}B"
            for name in ("state-active.json", "state-completed.json", "bad-state.json")
        ),
    )


def run_case(name, args, state_files):
    with tempfile.TemporaryDirectory(prefix="qagent-episode-golden-") as temp:
        home = Path(temp) / "home"
        home.mkdir()
        for relative, source in state_files.items():
            target = home.joinpath(*relative.split("/"))
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(FIXTURE_DIR / source, target)
        out, err = Sink(), Sink()
        with temp_env(home), contextlib.redirect_stdout(out.text), contextlib.redirect_stderr(
            err.text
        ):
            code = cli.main(args)
        stdout = out.bytes().decode("utf-8")
        stderr = err.bytes().decode("utf-8")
        resolved_home = str(home.resolve())
        escaped_home = resolved_home.replace("\\", "\\\\")
        stdout = stdout.replace(escaped_home, "{HOME}").replace(resolved_home, "{HOME}")
        stderr = stderr.replace(escaped_home, "{HOME}").replace(resolved_home, "{HOME}")

        document = {
            "name": name,
            "args": args,
            "state_files": state_files,
            "code": code,
            "stdout": stdout,
            "stderr": stderr,
        }
        if args[1:2] == ["export"]:
            export_files = {}
            exports = home / "episode_exports"
            if exports.is_dir():
                for path in sorted(exports.iterdir()):
                    if path.is_file():
                        export_files[f"episode_exports/{path.name}"] = path.read_bytes().decode(
                            "utf-8"
                        )
            document["export_files"] = export_files
        print(
            f"{name}: code={code} stdout={len(stdout.encode('utf-8'))}B "
            f"stderr={len(stderr.encode('utf-8'))}B"
        )
        return document


def main():
    if FIXTURE_DIR.exists():
        shutil.rmtree(FIXTURE_DIR)
    FIXTURE_DIR.mkdir(parents=True)
    create_states()

    active_files = {"episodes/" + ID_ACTIVE + ".json": "state-active.json"}
    completed_files = {"episodes/" + ID_COMPLETED + ".json": "state-completed.json"}
    bad_files = {"episodes/" + ID_BAD + ".json": "bad-state.json"}

    cases = [
        ("episode-status-invalid-id", ["episode", "status", "nonexistent"], {}),
        ("episode-status-valid-format-missing", ["episode", "status", ID_MISSING], {}),
        ("episode-status-active", ["episode", "status", ID_ACTIVE], active_files),
        ("episode-status-completed", ["episode", "status", ID_COMPLETED], completed_files),
        ("episode-status-bad-state", ["episode", "status", ID_BAD], bad_files),
        ("episode-export-invalid-id", ["episode", "export", "../escape"], {}),
        ("episode-export-missing", ["episode", "export", ID_MISSING], active_files),
        ("episode-export-active", ["episode", "export", ID_ACTIVE], active_files),
        ("episode-export-completed", ["episode", "export", ID_COMPLETED], completed_files),
        ("episode-export-bad-state", ["episode", "export", ID_BAD], bad_files),
        ("episode-assess-invalid-id", ["episode", "assess", "nonexistent"], {}),
        ("episode-assess-missing", ["episode", "assess", ID_MISSING], completed_files),
        ("episode-assess-active", ["episode", "assess", ID_ACTIVE], active_files),
        ("episode-assess-completed", ["episode", "assess", ID_COMPLETED], completed_files),
        ("episode-assess-bad-state", ["episode", "assess", ID_BAD], bad_files),
    ]
    documents = [run_case(name, args, files) for name, args, files in cases]
    GOLDEN.write_text(
        json.dumps({"schema": "qagent/app-episode-golden@1", "cases": documents}, ensure_ascii=False, indent=2)
        + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"golden: {len(documents)} cases, {GOLDEN.stat().st_size}B")


if __name__ == "__main__":
    main()
