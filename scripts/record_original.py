"""CLI launcher used by rust-anything app recording.

Uses the repository's locked Python environment without installing the package
or relying on an absolute PYTHONPATH in recorded cases.

When `QAGENT_APP_FIXTURE` is set, installs the same offline fixture seams as
`rust/app/tests/make_*_fixtures.py` (and `rust/app`'s `fixture.rs`) so the
original CLI can be recorded for network/model-backed commands without sockets.
Unset means the plain original CLI, unchanged.

The optional fixture `materials` block is handled by
`rust/app/tests/material_fixture_recorder.py` (imported at runtime): it starts a
loopback HTTP fixture server and runs the real `materials._fetch`/`_parse` worker
against it, so only the URL→loopback DNS step is substituted.
"""
import contextlib
import json
import os
import subprocess
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / ".venv" / "Lib" / "site-packages"))
sys.path.insert(0, str(ROOT / "src"))

from qagent.cli import main
from qagent import cli as cli_mod


def _load_merged_fixture(path):
    value = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(value, dict):
        return value
    extend = value.get("extends")
    if isinstance(extend, str):
        parent = _load_merged_fixture(path.parent / extend)
        if isinstance(parent, dict):
            merged = dict(parent)
            merged.update(value)
            value = merged
        value.pop("extends", None)
    return value


def _substitute_workdir(value, cwd):
    """Replace `{WORKDIR}` in fixture model responses with the current run directory.

    Tool-call `arguments` is itself JSON text, so the path is JSON-escaped there; every
    other string takes the raw path (mirrors `rust/app/src/units/fixture.rs`).
    """
    if isinstance(value, str):
        return value.replace("{WORKDIR}", cwd)
    if isinstance(value, list):
        return [_substitute_workdir(item, cwd) for item in value]
    if isinstance(value, dict):
        escaped = json.dumps(cwd, ensure_ascii=False)[1:-1]
        result = {}
        for key, item in value.items():
            if key == "arguments" and isinstance(item, str):
                result[key] = item.replace("{WORKDIR}", escaped)
            else:
                result[key] = _substitute_workdir(item, cwd)
        return result
    return value


def _fixture_patches(fixture):
    sys.path.insert(0, str(ROOT / "rust" / "app" / "tests"))
    import material_fixture_recorder

    from qagent import agent as agent_mod
    from qagent import backtest as backtest_mod
    from qagent import data, episode as episode_mod, paper as paper_mod, paper_data as paper_data_mod, planning, store as store_mod

    now = datetime.fromisoformat(str(fixture["now"]).replace("Z", "+00:00"))
    if now.tzinfo is None:
        now = now.replace(tzinfo=timezone.utc)
    store_obj = fixture.get("store") or {}
    base = datetime.fromisoformat(str(store_obj["clock_base"]).replace("Z", "+00:00"))
    step = store_obj.get("clock_step_seconds", 1)
    ids = list(store_obj.get("run_ids") or [])
    state = {"tick": 0, "id_index": 0}

    def clock():
        value = (base + timedelta(seconds=state["tick"] * step)).isoformat()
        state["tick"] += 1
        return value

    def next_id():
        index = state["id_index"]
        state["id_index"] += 1
        name = ids[index] if index < len(ids) else f"fixture-run-{index}"
        return SimpleNamespace(hex=name)

    def fake_call(name, **kwargs):
        import pandas as pd

        if name == "tool_trade_date_hist_sina":
            detail = fixture.get("calendar_error")
            if detail:
                raise ValueError(f"AKShare {name} failed ({detail}); no data available")
            return pd.DataFrame({"trade_date": fixture.get("calendar", [])})
        if name == "fund_etf_hist_em":
            symbol = kwargs["symbol"]
            detail = (fixture.get("history_errors") or {}).get(symbol)
            if detail:
                raise ValueError(f"AKShare {name} failed ({detail}); no data available")
            rows = (fixture.get("history") or {}).get(symbol, [])
            return pd.DataFrame(rows) if rows else pd.DataFrame()
        # Post-AKShare rows for the catalog tools (`get_news`, `get_disclosures`,
        # `get_research_reports`). Every row uses the canonical `_item`/`_pick` column
        # names, so `pd.DataFrame(rows).to_json(orient="records", ...)` round-trips the
        # fixture rows unchanged when all rows share the same columns and value types
        # (times are strings). `fund_disclosures` falls back to `disclosures` when absent
        # or null; an explicit empty list is an empty fund feed.
        if name in ("stock_info_global_em", "stock_news_em"):
            rows = fixture.get("news") or []
            return pd.DataFrame(rows) if rows else pd.DataFrame()
        if name == "stock_individual_notice_report":
            rows = fixture.get("disclosures") or []
            return pd.DataFrame(rows) if rows else pd.DataFrame()
        if name == "fund_announcement_report_em":
            rows = fixture.get("fund_disclosures")
            if rows is None:
                rows = fixture.get("disclosures") or []
            return pd.DataFrame(rows) if rows else pd.DataFrame()
        if name == "stock_research_report_em":
            rows = fixture.get("reports") or []
            return pd.DataFrame(rows) if rows else pd.DataFrame()
        raise ValueError("Unknown data API")

    class FakeUrlResponse:
        def __init__(self, raw):
            self.raw = raw

        def __enter__(self):
            return self

        def __exit__(self, *args):
            return False

        def read(self, *args):
            return self.raw

    def fake_urlopen(request, timeout=None):
        quotes = fixture.get("quotes") or {}
        kind = quotes.get("transport_error")
        if kind:
            if kind == "TimeoutError":
                raise TimeoutError("synthetic quote timeout")
            if kind == "URLError":
                raise data.URLError("synthetic quote network error")
            raise OSError("synthetic quote error")
        return FakeUrlResponse(bytes.fromhex(quotes.get("hex", "")))

    class FixedDateTime(datetime):
        @classmethod
        def now(cls, tz=None):
            return now.astimezone(tz) if tz is not None else now.replace(tzinfo=None)

    def ns(value):
        if isinstance(value, dict):
            return SimpleNamespace(**{key: ns(item) for key, item in value.items()})
        if isinstance(value, list):
            return [ns(item) for item in value]
        return value

    class FakeClient:
        def __init__(self, responses):
            self.responses = iter(responses)
            self.chat = SimpleNamespace(completions=SimpleNamespace(create=self.create))

        def close(self):
            return None

        def create(self, **kwargs):
            item = next(self.responses)
            if isinstance(item, dict) and "error" in item:
                error = item["error"]
                mapping = {
                    "ValueError": ValueError,
                    "RuntimeError": RuntimeError,
                    "TimeoutError": TimeoutError,
                    "KeyboardInterrupt": KeyboardInterrupt,
                }
                raise mapping.get(error["class"], type(error["class"], (Exception,), {}))(
                    error["message"]
                )
            if isinstance(item, dict) and item.get("cancelled"):
                raise KeyboardInterrupt()
            if isinstance(item, dict) and isinstance(item.get("stream"), dict):
                # `agent.streamed_message(..., stream=True)` consumes an OpenAI chunk iterator
                # and closes it in `finally`. The fixture item pairs `chunks` (for Python) with
                # `events`+`message` (for Rust's ScriptedModelClient stream path).
                chunks = item["stream"].get("chunks") or []
                return FakeStream([ns(chunk) for chunk in chunks])
            return ns(item)

    class FakeStream:
        def __init__(self, chunks):
            self._iter = iter(chunks)
            self.closed = False

        def __iter__(self):
            return self

        def __next__(self):
            return next(self._iter)

        def close(self):
            self.closed = True

    stack = contextlib.ExitStack()
    material_fixture = material_fixture_recorder.start_material_fixture(fixture)
    if material_fixture is not None:
        stack.callback(material_fixture_recorder.stop_material_fixture, material_fixture)
    # Fixture-only: `qagent.materials` fetches HTTP(S) material through a
    # `python -m qagent.materials` worker. The recorder runs under the bare system
    # Python in the per-case run directory, so point that worker at this checkout's
    # venv and source tree (what an installed CLI has on its path).
    from qagent import materials as materials_mod

    real_run = subprocess.run
    worker_python = ROOT / ".venv" / ("Scripts" if os.name == "nt" else "bin") / (
        "python.exe" if os.name == "nt" else "python"
    )

    def _run_material_worker(command, *args, **kwargs):
        if material_fixture is not None:
            return material_fixture_recorder.run_material_worker(
                real_run, worker_python, material_fixture, command, args, kwargs
            )
        if (
            isinstance(command, (list, tuple))
            and len(command) >= 4
            and command[1] == "-m"
            and command[2] == "qagent.materials"
        ):
            env = dict(kwargs.get("env") or os.environ)
            source = str(ROOT / "src")
            env["PYTHONPATH"] = source + (
                os.pathsep + env["PYTHONPATH"] if env.get("PYTHONPATH") else ""
            )
            return real_run(
                [str(worker_python), *command[1:]], *args, **{**kwargs, "env": env}
            )
        return real_run(command, *args, **kwargs)

    stack.enter_context(
        patch.object(materials_mod.subprocess, "run", side_effect=_run_material_worker)
    )
    # Test seam for the read-only expert knowledge library: the Rust app resolves
    # `QAGENT_KNOWLEDGE_DIR` itself; the original module keeps its paths as constants.
    knowledge_raw = os.environ.get("QAGENT_KNOWLEDGE_DIR")
    if knowledge_raw:
        from qagent import expert as expert_mod

        knowledge = Path(knowledge_raw).expanduser().resolve()
        stack.enter_context(patch.object(expert_mod, "KNOWLEDGE", knowledge))
        stack.enter_context(
            patch.object(expert_mod, "PROTOCOL_PATH", knowledge / "expert_protocol.json")
        )
        stack.enter_context(
            patch.object(expert_mod, "CASES_PATH", knowledge / "historical_cases.json")
        )
    stack.enter_context(patch.object(store_mod, "uuid4", next_id))
    stack.enter_context(patch.object(store_mod, "_now", clock))
    stack.enter_context(patch.object(data, "_now", lambda: now.astimezone(timezone.utc)))
    stack.enter_context(patch.object(planning, "_now", lambda: now))
    stack.enter_context(patch.object(data, "_call", side_effect=fake_call))
    stack.enter_context(patch.object(data, "urlopen", side_effect=fake_urlopen))
    stack.enter_context(patch.object(paper_data_mod, "urlopen", side_effect=fake_urlopen))
    stack.enter_context(patch.object(backtest_mod, "datetime", FixedDateTime))
    stack.enter_context(patch.object(paper_mod, "datetime", FixedDateTime))
    session_id = fixture.get("paper_session_id")
    if session_id:
        stack.enter_context(
            patch.object(
                paper_mod,
                "uuid",
                SimpleNamespace(uuid4=lambda: SimpleNamespace(hex=session_id)),
            )
        )
    responses = fixture.get("model_responses") or []
    if responses:
        responses = _substitute_workdir(responses, os.getcwd())
    if responses:
        fake = FakeClient(responses)
        stack.enter_context(patch.object(agent_mod, "client_from_env", lambda: fake))
        # `cli.doctor(online=True)` calls `cli.client_from_env` directly (bound at import);
        # `ask`/`chat`/`episode run`/`paper run` go through `agent.client_from_env` above.
        stack.enter_context(patch.object(cli_mod, "client_from_env", lambda: fake))
    episode_ids = list(fixture.get("episode_ids") or [])
    if episode_ids:
        episode_iter = iter(episode_ids)
        stack.enter_context(
            patch.object(
                episode_mod,
                "uuid",
                SimpleNamespace(uuid4=lambda: SimpleNamespace(hex=next(episode_iter))),
            )
        )
        stack.enter_context(patch.object(episode_mod, "datetime", FixedDateTime))
    if fixture.get("episode_sources") is not None:
        original_source_snapshot = episode_mod._source_snapshot
        fixture_sources = fixture["episode_sources"]
        stack.enter_context(
            patch.object(
                episode_mod,
                "_source_snapshot",
                lambda sources: original_source_snapshot(
                    fixture_sources if sources is None else sources
                ),
            )
        )
    return stack


def _run():
    raw = os.environ.get("QAGENT_APP_FIXTURE")
    if not raw:
        return main()
    fixture = _load_merged_fixture(Path(raw))
    with _fixture_patches(fixture):
        return main()


if __name__ == "__main__":
    raise SystemExit(_run())
