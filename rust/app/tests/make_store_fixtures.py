"""Regenerate the store-backed golden fixture and outputs for `rust/app` tests.

Run from the repository root:

    .venv\\Scripts\\python.exe rust\\app\\tests\\make_store_fixtures.py

Writes:

    rust/app/tests/fixtures/store-commands/research.db
    rust/app/tests/golden/store-commands.json

The database is built with the original Python `Store` (`src/qagent/store.py`) using
deterministic ids and clock. The golden cases are the raw stdout/stderr bytes and exit
codes produced by the original CLI (`scripts/record_original.py`) against a fresh copy
of that database (or an empty `QAGENT_HOME`). The original source is not modified.
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / ".venv" / "Lib" / "site-packages"))
sys.path.insert(0, str(ROOT / "src"))

from qagent import store as store_mod  # noqa: E402
from qagent.store import Store  # noqa: E402

FIXTURE = ROOT / "rust" / "app" / "tests" / "fixtures" / "store-commands" / "research.db"
GOLDEN = ROOT / "rust" / "app" / "tests" / "golden" / "store-commands.json"
ENTRY = ROOT / "scripts" / "record_original.py"

LLM_KEY = "llm-secret-key-123456"
FEISHU_KEY = "feishu-secret-abcdef"
SK_TOKEN = "sk-ZzYyXxWwVvUuTtSsRrQq9876"
SECRET_ENV = {"LLM_API_KEY": LLM_KEY, "FEISHU_APP_SECRET": FEISHU_KEY}
NO_SECRET_ENV = {"LLM_API_KEY": None, "FEISHU_APP_SECRET": None}

TIE = "2026-12-19T12:00:00+00:00"
BASE = datetime(2026, 12, 19, 8, 0, 0, 123456, tzinfo=timezone.utc)


class Clock:
    def __init__(self):
        self.seconds = 0

    def __call__(self):
        value = (BASE + timedelta(seconds=self.seconds)).isoformat()
        self.seconds += 1
        return value


def build_fixture():
    FIXTURE.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qagent-store-fixture-") as temp:
        home = Path(temp)
        ids = iter(
            [
                # approved memories
                "mem-01",
                "mem-02",
                "mem-03",
                "mem-04",
                "mem-05",
                "mem-06",
                # pending memories
                "mem-p1",
                "mem-p2",
                "mem-p3",
                "mem-p4",
                # rejected memory
                "mem-r1",
                # runs
                "run-aa",
                # experiments (created before the remaining runs)
                "exp-1",
                "exp-2",
                "exp-3",
                # remaining runs
                "run-bb",
                "run-cc",
                "run-dd",
                "run-ee",
                "run-ff",
                "run-gg",
                "run-hh",
                "run-zz",
                "run-mm",
            ]
        )
        original_uuid4, original_now = store_mod.uuid4, store_mod._now
        store_mod.uuid4 = lambda: SimpleNamespace(hex=next(ids))
        store_mod._now = Clock()
        try:
            store = Store(home)
            # Approved memories; the last one carries both literal and sk- secrets.
            store.memory_add("偏好：关注 510300 与 510500 的轮动", "manual", False, "preference")
            store.memory_add(
                '项目：回测 2024 年数据，含“引号”、反斜杠 \\ 与\n换行', "cli", False, "project"
            )
            store.memory_add("方法：先看趋势再定仓位 😀\t制表", "manual", False, "method")
            store.memory_add("决策：回撤 8% 时减仓", "agent", False, "decision")
            store.memory_add("约束：单只 ETF 不超过 40%", "manual", False, "constraint")
            store.memory_add(
                f"接口密钥 {LLM_KEY} 与 {SK_TOKEN} 不要外泄", "manual", False, "constraint"
            )
            # Pending memories.
            store.memory_add("待确认：把回撤阈值调到 8%", "agent", True, "decision")
            store.memory_add("待确认：增加 510500 观察仓", "agent", True, "general")
            store.memory_add("待确认：记录失败实验原因", "agent", True, "method")
            store.memory_add("待确认：输出周报格式", "agent", True, "preference")
            # A rejected memory that must never appear in list/pending.
            rejected = store.memory_add("被拒绝的旧记忆", "agent", True, "general")
            store.memory_reject(rejected["id"])

            # run-aa: rich completed run with events and experiments.
            store.create_run("为什么 510300 最近跑输？请用证据回答")
            store.event(
                "run-aa",
                "question",
                {
                    "text": "为什么 510300 最近跑输？",
                    "symbols": ["510300", "510500"],
                    "weights": [0.25, 0.75],
                },
            )
            store.event(
                "run-aa",
                "tool",
                {
                    "name": "search",
                    "args": {"q": "510300 折溢价", "limit": 3},
                    "ok": True,
                    "score": 1.0,
                },
            )
            store.event(
                "run-aa",
                "answer",
                {
                    "report": "报告内容\n第二行 控制\u0001字符",
                    "tiny": 1e-7,
                    "big": 1e16,
                    "million": 1000000.0,
                },
            )
            store.finish_run(
                "run-aa",
                {
                    "summary": "结论：估值与资金流共同作用。",
                    "working_memory": f"会话状态 第一行\n第二行 😀\n已脱敏 {SK_TOKEN}",
                    "metrics": {
                        "drawdown": 0.0125,
                        "tiny": 1e-7,
                        "big": 1e16,
                        "round": 1.0,
                        "neg_zero": -0.0,
                        "third": 0.30000000000000004,
                        "million": 1000000.0,
                        "fifteen": 1e15,
                    },
                    "steps": [
                        {"t": 0.0001, "note": 'a"b\\c'},
                        {"t": 1e15, "ok": True},
                        None,
                    ],
                    "empty_obj": {},
                    "empty_list": [],
                    "secret": SK_TOKEN,
                    "literal": f"{LLM_KEY} and {FEISHU_KEY}",
                },
                "completed",
            )
            snapshot_id = store.save_snapshot(
                {
                    "as_of": "2024-06-28",
                    "closes": {"510300": 3.85, "510500": 5.9},
                    "weights": [0.4, 0.6],
                }
            )
            store.record_experiment(
                "run-aa",
                {"lookback": 60, "top_k": 2, "ratio": 1.5},
                snapshot_id,
                {
                    "status": "completed",
                    "holdout_start": "2024-01-02",
                    "holdout_end": "2024-06-28",
                    "return": 0.123456789,
                    "sharpe": 1e-5,
                },
            )
            store.record_experiment(
                "run-aa",
                {"lookback": 20},
                None,
                {"status": "failed", "error": "数据不足", "attempts": 2},
            )
            store.record_experiment(
                "run-aa",
                {"lookback": 120},
                snapshot_id,
                {
                    "status": "completed",
                    "holdout_start": "2024-03-01",
                    "holdout_end": "2024-04-01",
                    "return": -0.5,
                },
            )

            # run-bb: partial run whose working_memory is an object.
            store.create_run("paper account creation", "paper_create")
            store.finish_run(
                "run-bb",
                {
                    "working_memory": {
                        "topic": "ETF 轮动",
                        "turn": 3,
                        "holding": ["510300", "510500"],
                        "cash": 10000.0,
                        "tiny": 1e-7,
                    },
                    "account": {
                        "cash": 100000.0,
                        "positions": [{"code": "510300", "qty": 1000}],
                    },
                },
                "partial",
            )

            # run-cc: completed run without working_memory.
            store.create_run("旧会话没有工作记忆")
            store.finish_run("run-cc", {"answer": "旧结果"}, "completed")

            # run-dd: still running, result NULL.
            store.create_run("运行中的会话")

            # run-ee: falsy empty-list result.
            store.create_run("空列表结果")
            store.finish_run("run-ee", [], "completed")

            # run-ff: truthy non-object result.
            store.create_run("字符串结果")
            store.finish_run("run-ff", "raw result 原始结果", "completed")

            # run-gg / run-hh: working_memory edge values.
            store.create_run("空记忆")
            store.finish_run("run-gg", {"working_memory": None}, "completed")
            store.create_run("空字符串记忆")
            store.finish_run("run-hh", {"working_memory": ""}, "completed")

            # run-zz / run-mm: tied created_at for ORDER BY created_at DESC,id.
            store.create_run("并列 Z")
            store.create_run("并列 M")

            connection = store.connection
            connection.execute(
                "UPDATE runs SET created_at=?, updated_at=? WHERE id IN ('run-zz','run-mm')",
                (TIE, TIE),
            )
            connection.execute(
                "UPDATE memories SET created_at=?, updated_at=? WHERE id IN ('mem-04','mem-05')",
                (TIE, TIE),
            )
            connection.execute(
                "UPDATE memories SET created_at=?, updated_at=? WHERE id IN ('mem-p3','mem-p4')",
                (TIE, TIE),
            )
            connection.commit()
            store.close()
            leftover = list(ids)
            if leftover:
                raise SystemExit(f"unused fixture ids: {leftover}")
            shutil.copy2(home / "research.db", FIXTURE)
        finally:
            store_mod.uuid4, store_mod._now = original_uuid4, original_now


def run_original(args, *, home, env_spec):
    env = os.environ.copy()
    for name in ("LLM_API_KEY", "FEISHU_APP_SECRET", "RUST_ANYTHING_MODE"):
        env.pop(name, None)
    env["QAGENT_HOME"] = str(home)
    env["QAGENT_CONFIG"] = str(ROOT / "rust" / "missing-config.json")
    env["PYTHONIOENCODING"] = "utf-8"
    for name, value in env_spec.items():
        if value is None:
            env.pop(name, None)
        else:
            env[name] = value
    completed = subprocess.run(
        [sys.executable, str(ENTRY), *args],
        cwd=ROOT,
        env=env,
        capture_output=True,
        check=False,
    )
    return completed.returncode, completed.stdout, completed.stderr


def write_golden():
    cases_spec = [
        ("runs-list", "fixture", ["runs", "list"], SECRET_ENV),
        ("memory-list", "fixture", ["memory", "list"], SECRET_ENV),
        ("memory-pending", "fixture", ["memory", "pending"], SECRET_ENV),
        ("runs-show-rich", "fixture", ["runs", "show", "run-aa"], SECRET_ENV),
        ("runs-show-running", "fixture", ["runs", "show", "run-dd"], SECRET_ENV),
        ("runs-show-string-result", "fixture", ["runs", "show", "run-ff"], SECRET_ENV),
        ("runs-show-missing", "fixture", ["runs", "show", "nonexistent"], SECRET_ENV),
        ("memory-state-string", "fixture", ["memory", "state", "run-aa"], SECRET_ENV),
        ("memory-state-object", "fixture", ["memory", "state", "run-bb"], SECRET_ENV),
        ("memory-state-default", "fixture", ["memory", "state", "run-cc"], SECRET_ENV),
        ("memory-state-null-result", "fixture", ["memory", "state", "run-dd"], SECRET_ENV),
        ("memory-state-empty-list", "fixture", ["memory", "state", "run-ee"], SECRET_ENV),
        ("memory-state-attribute-error", "fixture", ["memory", "state", "run-ff"], SECRET_ENV),
        ("memory-state-null-memory", "fixture", ["memory", "state", "run-gg"], SECRET_ENV),
        ("memory-state-empty-string", "fixture", ["memory", "state", "run-hh"], SECRET_ENV),
        ("memory-state-missing", "fixture", ["memory", "state", "nonexistent"], SECRET_ENV),
        ("memory-list-no-secret-env", "fixture", ["memory", "list"], NO_SECRET_ENV),
        ("empty-runs-list", "empty", ["runs", "list"], SECRET_ENV),
        ("empty-memory-list", "empty", ["memory", "list"], SECRET_ENV),
        ("empty-memory-pending", "empty", ["memory", "pending"], NO_SECRET_ENV),
    ]
    cases = []
    for name, home_kind, args, env_spec in cases_spec:
        with tempfile.TemporaryDirectory(prefix=f"qagent-golden-{name}-") as temp:
            home = Path(temp) / "home"
            home.mkdir()
            if home_kind == "fixture":
                shutil.copy2(FIXTURE, home / "research.db")
            else:
                assert not (home / "research.db").exists()
            code, stdout, stderr = run_original(args, home=home, env_spec=env_spec)
        cases.append(
            {
                "name": name,
                "home": home_kind,
                "args": args,
                "env": env_spec,
                "code": code,
                "stdout": stdout.decode("utf-8"),
                "stderr": stderr.decode("utf-8"),
            }
        )
    document = {
        "schema": "qagent/app-store-golden@1",
        "generated_by": "rust/app/tests/make_store_fixtures.py",
        "fixture": "fixtures/store-commands/research.db",
        "cases": cases,
    }
    GOLDEN.parent.mkdir(parents=True, exist_ok=True)
    GOLDEN.write_text(
        json.dumps(document, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n"
    )
    for case in cases:
        print(
            f"{case['name']}: code={case['code']} "
            f"stdout={len(case['stdout'].encode('utf-8'))}B "
            f"stderr={len(case['stderr'].encode('utf-8'))}B"
        )


def main():
    build_fixture()
    write_golden()


if __name__ == "__main__":
    main()
