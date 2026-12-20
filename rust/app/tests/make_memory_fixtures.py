"""Regenerate the memory-command golden fixture and outputs for `rust/app` tests.

Run from the repository root:

    .venv\\Scripts\\python.exe rust\\app\\tests\\make_memory_fixtures.py

Writes:

    rust/app/tests/fixtures/memory-commands/research.db
    rust/app/tests/golden/memory-commands.json

The database is built with the original Python `Store` and `qagent.memory` using
deterministic ids and clock. Every golden case runs the original CLI (`qagent.cli.main`)
in-process against a fresh copy of that database (or an empty `QAGENT_HOME`), with
`qagent.store.uuid4` / `qagent.store._now` patched exactly like the Rust fixture's
`Store::with_hooks` seam (`QAGENT_APP_FIXTURE`). Each step records the fixture state at
its start, so the Rust binary can replay the same sequence in separate processes.

Captured per step: raw stdout/stderr bytes and exit code. Captured per case after the
last step: the `memories` fact table per status, the `runs` table rows (memory commands
must not create or change runs), and every exported file under `<home>/memory/`.
No network, no model and no user home are used; the original source is not modified.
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

from qagent import cli  # noqa: E402
from qagent import memory as memory_mod  # noqa: E402
from qagent import store as store_mod  # noqa: E402
from qagent.store import Store  # noqa: E402

FIXTURE_DIR = ROOT / "rust" / "app" / "tests" / "fixtures" / "memory-commands"
FIXTURE = FIXTURE_DIR / "research.db"
GOLDEN = ROOT / "rust" / "app" / "tests" / "golden" / "memory-commands.json"
CONFIG = ROOT / "rust" / "missing-config.json"

LLM_KEY = "llm-secret-key-123456"
FEISHU_KEY = "feishu-secret-abcdef"
SK_TOKEN = "sk-ZzYyXxWwVvUuTtSsRrQq9876"
SECRET_ENV = {"LLM_API_KEY": LLM_KEY, "FEISHU_APP_SECRET": FEISHU_KEY}
NO_SECRET_ENV = {"LLM_API_KEY": None, "FEISHU_APP_SECRET": None}
FEISHU_ONLY_ENV = {"LLM_API_KEY": None, "FEISHU_APP_SECRET": FEISHU_KEY}

# Seeded rows use an earlier day than the CLI fixture clock so new rows sort after them.
SEED_BASE = datetime(2026, 12, 18, 8, 0, 0, 123456, tzinfo=timezone.utc)
STORE_BASE = datetime(2026, 12, 19, 8, 0, 0, 123456, tzinfo=timezone.utc)
STORE_STEP = 1
MEM_NOW = "2026-12-19T08:00:00+00:00"

# Deterministic `uuid4().hex` values consumed by `memory add` (argparse default source
# "user"); enough for every multi-add case.
CLI_IDS = [f"{index:032x}" for index in range(1, 9)]

MEM_IDS = ["mem-01", "mem-02", "mem-03", "mem-p1", "mem-p2", "mem-p3", "mem-r1"]
RUN_IDS = [
    "run-mem-valid",
    "run-mem-valid2",
    "run-mem-legacy",
    "run-mem-null-result",
    "run-mem-null-memory",
    "run-mem-empty-string",
    "run-mem-string-result",
    "run-mem-bad-snapshot",
    "run-mem-bad-summary",
    "run-mem-empty-list",
    "run-mem-empty-object",
]


class SeedClock:
    """`qagent.store._now` during fixture seeding (pinned timestamps)."""

    def __init__(self):
        self.seconds = 0

    def __call__(self):
        value = (SEED_BASE + timedelta(seconds=self.seconds)).isoformat()
        self.seconds += 1
        return value


class StoreState:
    """Deterministic id/clock state for one CLI step (`Store::with_hooks` equivalent)."""

    def __init__(self, ids, base):
        self.ids = list(ids)
        self.id_index = 0
        self.ticks = 0
        self.base = base

    def uuid(self):
        if self.id_index >= len(self.ids):
            raise StopIteration
        value = SimpleNamespace(hex=self.ids[self.id_index])
        self.id_index += 1
        return value

    def now(self):
        value = (self.base + timedelta(seconds=STORE_STEP * self.ticks)).isoformat()
        self.ticks += 1
        return value

    def snapshot(self):
        """Fixture `store` document for the *start* of the next Rust step."""
        return {
            "clock_base": (self.base + timedelta(seconds=STORE_STEP * self.ticks)).isoformat(),
            "clock_step_seconds": STORE_STEP,
            "run_ids": self.ids[self.id_index :],
        }


class Sink:
    """Raw stdout/stderr capture with the platform text-mode newline translation."""

    def __init__(self):
        self._raw = io.BytesIO()
        self.text = io.TextIOWrapper(self._raw, encoding="utf-8", newline=os.linesep)

    def bytes(self):
        self.text.flush()
        return self._raw.getvalue()


def make_working(run_id, *, secret):
    """A canonical session snapshot (`_snapshot`-valid) built by the original API."""
    working = memory_mod.empty_memory(run_id, None)
    working["state"]["goal"] = "核对 510300 轮动证据"
    if secret:
        working["state"]["constraints"] = ["先核对证据", f"密钥 {LLM_KEY} 不得外泄"]
        working["summary"] = {
            "text": f"此前已确认任务范围 {FEISHU_KEY}",
            "method": "model",
            "compacted_turns": 3,
        }
        working["warnings"] = ["旧提醒", 5, "保留第二条", f"含 {SK_TOKEN} 的提醒"]
    else:
        working["state"]["constraints"] = ["先核对证据", "控制单只 ETF 不超过 40%"]
        working["summary"] = {
            "text": '此前已确认任务范围：\n"引号" 与 \\ 反斜杠 😀',
            "method": "model",
            "compacted_turns": 2,
        }
        working["warnings"] = ["旧提醒", 5, "保留第二条"]
    working["state"]["decisions"] = ["保留 510500 观察仓"]
    working["state"]["completed"] = ["已读取 2024 年数据"]
    working["state"]["open_questions"] = ["是否需要再平衡"]
    working["state"]["next_steps"] = ["复跑回测"]
    working["recent_turns"] = [
        {"run_id": "run-old", "question": "旧问题", "answer": "旧回答", "status": "completed"}
    ]
    return memory_mod.finalize_memory(working, run_id, "研究目标", "已核验回答", "completed")


def build_fixture():
    FIXTURE_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qagent-mem-fixture-") as temp:
        home = Path(temp)
        ids = iter(MEM_IDS + RUN_IDS)
        original_uuid4 = store_mod.uuid4
        original_now = store_mod._now
        original_mem_now = memory_mod._now
        store_mod.uuid4 = lambda: SimpleNamespace(hex=next(ids))
        store_mod._now = SeedClock()
        memory_mod._now = lambda: MEM_NOW
        try:
            store = Store(home)
            store.memory_add(
                f"接口密钥 {LLM_KEY} 与 {SK_TOKEN} 不要外泄", "manual", False, "constraint"
            )
            store.memory_add(
                '项目：回测 2024 年数据，含“引号”、反斜杠 \\ 与\n换行', "cli", False, "project"
            )
            store.memory_add("方法：先看趋势再定仓位 😀\t制表", "manual", False, "method")
            store.memory_add("待确认：把回撤阈值调到 8%", "agent", True, "decision")
            store.memory_add("待确认：增加 510500 观察仓", "agent", True, "general")
            store.memory_add("待确认：记录失败实验原因", "agent", True, "method")
            rejected = store.memory_add("被拒绝的旧记忆", "agent", True, "general")
            assert rejected["id"] == "mem-r1", rejected
            store.memory_reject("mem-r1")

            def add_run(expected, question, result=None, status="completed"):
                run_id = store.create_run(question)
                assert run_id == expected, (run_id, expected)
                if result is not None:
                    store.finish_run(run_id, result, status)
                return run_id

            run_id = add_run("run-mem-valid", "为什么 510300 最近跑输？")
            working = make_working(run_id, secret=True)
            store.finish_run(
                run_id,
                {"working_memory": working, "report": "已核验回答", "usage": {"model_calls": 1}},
                "completed",
            )

            run_id = add_run("run-mem-valid2", "第二次会话")
            working2 = make_working(run_id, secret=False)
            store.finish_run(
                run_id,
                {"working_memory": working2, "report": "第二次回答"},
                "completed",
            )

            add_run("run-mem-legacy", "旧会话没有工作记忆", {"report": "旧报告"})
            add_run("run-mem-null-result", "运行中的会话")
            add_run("run-mem-null-memory", "空记忆", {"working_memory": None})
            add_run("run-mem-empty-string", "空字符串记忆", {"working_memory": ""})
            add_run("run-mem-string-result", "字符串结果", "raw result 原始结果")
            add_run(
                "run-mem-bad-snapshot",
                "坏快照",
                {"working_memory": {"topic": "ETF 轮动", "turn": 3}},
            )

            run_id = add_run("run-mem-bad-summary", "坏摘要")
            bad = make_working(run_id, secret=False)
            bad["summary"]["compacted_turns"] = True
            store.finish_run(run_id, {"working_memory": bad}, "completed")

            add_run("run-mem-empty-list", "空列表结果", [])
            add_run("run-mem-empty-object", "空对象结果", {})

            store.close()
            leftover = list(ids)
            if leftover:
                raise SystemExit(f"unused fixture ids: {leftover}")
            shutil.copy2(home / "research.db", FIXTURE)
        finally:
            store_mod.uuid4 = original_uuid4
            store_mod._now = original_now
            memory_mod._now = original_mem_now


@contextlib.contextmanager
def temp_env(home, extra):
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
        "QAGENT_APP_FIXTURE",
    )
    saved = {name: os.environ.pop(name, None) for name in names}
    os.environ["QAGENT_HOME"] = str(home)
    os.environ["QAGENT_CONFIG"] = str(CONFIG)
    for key, value in extra.items():
        if value is None:
            os.environ.pop(key, None)
        else:
            os.environ[key] = value
    try:
        yield
    finally:
        for name in names:
            os.environ.pop(name, None)
            if saved[name] is not None:
                os.environ[name] = saved[name]


def normalize_text(text, home):
    escaped = home.replace("\\", "\\\\")
    return text.replace(escaped, "{HOME}").replace(home, "{HOME}")


def normalize_value(value, home):
    if isinstance(value, str):
        return normalize_text(value, home)
    if isinstance(value, dict):
        return {key: normalize_value(item, home) for key, item in value.items()}
    if isinstance(value, list):
        return [normalize_value(item, home) for item in value]
    return value


def collect_tree(folder, home):
    files = {}
    if folder.is_dir():
        for path in sorted(folder.iterdir()):
            if path.is_file():
                files[path.name] = normalize_text(path.read_bytes().decode("utf-8"), home)
    return files


def run_case(case):
    name, home_kind, env_spec, steps = case
    with tempfile.TemporaryDirectory(prefix=f"qagent-mem-golden-{name}-") as temp:
        home = (Path(temp) / "home").resolve()
        home.mkdir(parents=True)
        if home_kind == "fixture":
            shutil.copy2(FIXTURE, home / "research.db")
        else:
            assert home_kind == "empty", name
            assert not (home / "research.db").exists(), name
        state = StoreState(CLI_IDS, STORE_BASE)
        records = []
        for argv in steps:
            # Capture the deterministic fixture state at the *start* of this step: the
            # Rust binary replays each step in a fresh process with this fixture.
            store_spec = state.snapshot()
            out, err = Sink(), Sink()
            with temp_env(home, env_spec), patch.object(
                store_mod, "uuid4", state.uuid
            ), patch.object(store_mod, "_now", state.now), contextlib.redirect_stdout(
                out.text
            ), contextlib.redirect_stderr(err.text):
                code = cli.main(argv)
            stdout = normalize_text(out.bytes().decode("utf-8"), str(home))
            stderr = normalize_text(err.bytes().decode("utf-8"), str(home))
            records.append(
                {
                    "args": argv,
                    "store": store_spec,
                    "code": code,
                    "stdout": stdout,
                    "stderr": stderr,
                }
            )

        store = Store(home)
        try:
            memories = {
                status: [
                    normalize_value(row, str(home)) for row in store.memory_list(status)
                ]
                for status in ("approved", "pending", "rejected")
            }
            runs = [normalize_value(row, str(home)) for row in store.list_runs()]
        finally:
            store.close()
        memory_files = collect_tree(home / "memory", str(home))
        document = {
            "name": name,
            "home": home_kind,
            "env": env_spec,
            "steps": records,
            "state": {"memories": memories, "runs": runs, "memory_files": memory_files},
        }
        total_stdout = sum(len(step["stdout"].encode("utf-8")) for step in records)
        total_stderr = sum(len(step["stderr"].encode("utf-8")) for step in records)
        print(
            f"{name}: steps={len(records)} "
            f"codes={[step['code'] for step in records]} "
            f"stdout={total_stdout}B stderr={total_stderr}B "
            f"memories={sum(len(rows) for rows in memories.values())} "
            f"files={len(memory_files)}"
        )
        return document


def cases():
    long_text = "a" * 12001
    secret_mixed = f"接口密钥 {LLM_KEY}、{FEISHU_KEY} 与 {SK_TOKEN} 不要外泄"
    return [
        # --- empty home: list/pending and add/edit/delete errors -------------------
        ("empty-list", "empty", NO_SECRET_ENV, [["memory", "list"]]),
        ("empty-pending", "empty", NO_SECRET_ENV, [["memory", "pending"]]),
        ("empty-state-missing", "empty", NO_SECRET_ENV, [["memory", "state", "nonexistent"]]),
        ("add-default", "empty", NO_SECRET_ENV, [["memory", "add", "长期偏好：关注 510300"]]),
        (
            "add-category-after",
            "empty",
            NO_SECRET_ENV,
            [["memory", "add", "决策：回撤 8% 时减仓", "--category", "decision"]],
        ),
        (
            "add-category-before-equals",
            "empty",
            NO_SECRET_ENV,
            [["memory", "add", "--category=preference", "偏好：早盘不看盘"]],
        ),
        (
            "add-category-last-wins",
            "empty",
            NO_SECRET_ENV,
            [
                [
                    "memory",
                    "add",
                    "方法：先看趋势",
                    "--category",
                    "project",
                    "--category=method",
                ]
            ],
        ),
        ("add-lone-dash", "empty", NO_SECRET_ENV, [["memory", "add", "-"]]),
        (
            "add-multi-step",
            "empty",
            NO_SECRET_ENV,
            [
                ["memory", "add", "第一条"],
                ["memory", "add", "第二条", "--category", "method"],
                ["memory", "list"],
                ["memory", "pending"],
            ],
        ),
        (
            "add-redaction-secret-env",
            "empty",
            SECRET_ENV,
            [["memory", "add", f"接口密钥 {LLM_KEY} 与 {SK_TOKEN} 不要外泄"]],
        ),
        (
            "add-redaction-no-env",
            "empty",
            NO_SECRET_ENV,
            [["memory", "add", f"接口密钥 {LLM_KEY} 与 {SK_TOKEN} 不要外泄"]],
        ),
        (
            "add-redaction-feishu-only",
            "empty",
            FEISHU_ONLY_ENV,
            [["memory", "add", secret_mixed]],
        ),
        ("add-empty-text", "empty", NO_SECRET_ENV, [["memory", "add", ""]]),
        ("add-whitespace-text", "empty", NO_SECRET_ENV, [["memory", "add", "  \t "]]),
        ("add-too-long", "empty", NO_SECRET_ENV, [["memory", "add", long_text]]),
        (
            "edit-missing",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "edit", "missing", "新文本"]],
        ),
        (
            "delete-missing",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "delete", "missing"]],
        ),
        ("approve-missing", "fixture", NO_SECRET_ENV, [["memory", "approve", "missing"]]),
        ("reject-missing", "fixture", NO_SECRET_ENV, [["memory", "reject", "missing"]]),
        ("export-invalid-id", "fixture", NO_SECRET_ENV, [["memory", "export", "bad/id"]]),
        ("export-empty-id", "fixture", NO_SECRET_ENV, [["memory", "export", ""]]),
        ("export-unicode-id", "fixture", NO_SECRET_ENV, [["memory", "export", "中文"]]),
        (
            "export-invalid-long-id",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "a" * 101]],
        ),
        (
            "export-valid-long-missing",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "a" * 100]],
        ),
        (
            "export-missing-run",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "nonexistent"]],
        ),
        # --- seeded home: list/pending/state/export redaction ---------------------
        ("list-with-secret-env", "fixture", SECRET_ENV, [["memory", "list"]]),
        ("list-no-secret-env", "fixture", NO_SECRET_ENV, [["memory", "list"]]),
        ("pending", "fixture", NO_SECRET_ENV, [["memory", "pending"]]),
        (
            "state-reads-canonical-snapshot",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "state", "run-mem-valid2"]],
        ),
        (
            "export-valid-secret-env",
            "fixture",
            SECRET_ENV,
            [["memory", "export", "run-mem-valid"]],
        ),
        (
            "export-valid-no-env",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-valid"]],
        ),
        (
            "export-valid-unicode",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-valid2"]],
        ),
        (
            "export-legacy-no-state",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-legacy"]],
        ),
        (
            "export-null-result",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-null-result"]],
        ),
        (
            "export-null-memory",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-null-memory"]],
        ),
        (
            "export-empty-string-memory",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-empty-string"]],
        ),
        (
            "export-bad-snapshot",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-bad-snapshot"]],
        ),
        (
            "export-bad-summary",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-bad-summary"]],
        ),
        (
            "export-empty-list-result",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-empty-list"]],
        ),
        (
            "export-empty-object-result",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-empty-object"]],
        ),
        (
            "export-string-result",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "export", "run-mem-string-result"]],
        ),
        # --- mutations on seeded rows ---------------------------------------------
        (
            "approve-idempotent-and-reject-idempotent",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "approve", "mem-01"], ["memory", "reject", "mem-r1"]],
        ),
        (
            "approve-rejected-error",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "approve", "mem-r1"]],
        ),
        (
            "reject-approved-error",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "reject", "mem-01"]],
        ),
        (
            "reject-pending",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "reject", "mem-p3"], ["memory", "pending"]],
        ),
        (
            "edit-existing",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "edit", "mem-02", "更新后的文本 😀\n第二行"], ["memory", "list"]],
        ),
        (
            "edit-redaction-secret-env",
            "fixture",
            SECRET_ENV,
            [["memory", "edit", "mem-02", f"改为 {LLM_KEY} 与 {SK_TOKEN}"]],
        ),
        (
            "edit-empty-text",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "edit", "mem-01", "  "]],
        ),
        (
            "delete-existing",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "delete", "mem-03"], ["memory", "list"], ["memory", "delete", "mem-03"]],
        ),
        (
            "delete-lone-dash",
            "fixture",
            NO_SECRET_ENV,
            [["memory", "delete", "-"], ["memory", "approve", "-"]],
        ),
        # --- add -> pending -> approve/reject -> list -> export flow ---------------
        (
            "flow-add-approve-reject-list-export",
            "fixture",
            NO_SECRET_ENV,
            [
                ["memory", "add", "新记忆：关注 510300 与 510500", "--category", "preference"],
                ["memory", "pending"],
                ["memory", "approve", "mem-p1"],
                ["memory", "reject", "mem-p2"],
                ["memory", "list"],
                ["memory", "pending"],
                ["memory", "export", "run-mem-valid2"],
            ],
        ),
    ]


def write_golden():
    cases_list = cases()
    names = [case[0] for case in cases_list]
    assert len(names) == len(set(names)), "duplicate case names"
    documents = [run_case(case) for case in cases_list]
    document = {
        "schema": "qagent/app-memory-golden@1",
        "generated_by": "rust/app/tests/make_memory_fixtures.py",
        "fixture": "fixtures/memory-commands/research.db",
        "fixture_ids": CLI_IDS,
        "fixture_clock_base": STORE_BASE.isoformat(),
        "fixture_clock_step_seconds": STORE_STEP,
        "env_secrets": {"LLM_API_KEY": LLM_KEY, "FEISHU_APP_SECRET": FEISHU_KEY},
        "cases": documents,
    }
    GOLDEN.parent.mkdir(parents=True, exist_ok=True)
    GOLDEN.write_text(
        json.dumps(document, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n"
    )
    total = GOLDEN.stat().st_size
    print(f"golden: {GOLDEN.relative_to(ROOT)} {total} bytes, {len(documents)} cases")


def main():
    build_fixture()
    print("fixture:", FIXTURE.relative_to(ROOT), FIXTURE.stat().st_size, "bytes")
    write_golden()


if __name__ == "__main__":
    main()
