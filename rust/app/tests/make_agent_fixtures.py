"""Regenerate the `ask` / `chat --plain` / `doctor` app fixtures and Python golden outputs.

Run from the repository root:

    .venv\\Scripts\\python.exe rust\\app\\tests\\make_agent_fixtures.py

Writes:

    rust/app/tests/fixtures/agent-commands/*.json      fixtures, config files, evidence, seed DB
    rust/app/tests/golden/agent-commands.json          golden outputs

Every ask/chat case runs the ORIGINAL `qagent.cli.main` with:

* `qagent.agent.client_from_env` patched to an offline FakeClient built from the fixture's
  `model_responses` (the same raw non-streaming response bodies the Rust app feeds to
  `ScriptedModelClient` through `QAGENT_APP_FIXTURE`); empty `model_responses` means the real
  `client_from_env` error path (missing model configuration);
* `qagent.store.uuid4` / `qagent.store._now` patched for deterministic run/memory ids and
  store timestamps (mirrors `Store::with_hooks` in the Rust fixture);
* `sys.stdin` replaced with a `StringIO` for `chat --plain` scripts, and stdout/stderr captured as
  raw bytes with Windows text-mode newlines.

No network, no real model and no user home are used. Timestamps produced by `qagent.memory`
and memory approval (real wall clock in both implementations) and temp-home paths are
normalized to `{TS}` / `{HOME}` in the stored golden; reports, memory export files and run rows
are compared after the same normalization. Doctor cases use real `model_config()` with
controlled `LLM_*` / `QAGENT_CONFIG` environments.
"""

import contextlib
import io
import json
import os
import re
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

from qagent import agent as agent_mod  # noqa: E402
from qagent import cli  # noqa: E402
from qagent import store as store_mod  # noqa: E402
from qagent.store import Store  # noqa: E402

FIXTURE_DIR = ROOT / "rust" / "app" / "tests" / "fixtures" / "agent-commands"
GOLDEN = ROOT / "rust" / "app" / "tests" / "golden" / "agent-commands.json"
CONFIG = ROOT / "rust" / "missing-config.json"
SCHEMA = "qagent/app-plan-fixture@1"

UTC = timezone.utc
STORE_BASE = datetime(2026, 4, 27, 1, 0, 0, 200000, tzinfo=UTC)
STORE_STEP = 1
NOW = "2026-04-27T10:00:00+08:00"
SECTION_KEYS = ("证据", "影响推理", "反证", "未知项", "下一步验证")
TS_RE = re.compile(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?\+00:00")
CHARS_RE = re.compile(r"消息 \d+ 字符（非 token 数）")

SEED_RUN_ID = "run-seed-db"
SEED_MEM_ALPHA = "mem-alpha-0001"
SEED_MEM_BETA = "mem-beta-0002"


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


def ns(value):
    if isinstance(value, dict):
        return SimpleNamespace(**{key: ns(item) for key, item in value.items()})
    if isinstance(value, list):
        return [ns(item) for item in value]
    return value


class FakeClient:
    """Offline `client.chat.completions.create` stand-in for raw fixture responses."""

    def __init__(self, responses):
        self.responses = iter(responses)
        self.requests = []
        self.chat = SimpleNamespace(completions=SimpleNamespace(create=self.create))

    def close(self):
        return None

    def create(self, **kwargs):
        self.requests.append(kwargs)
        item = next(self.responses)
        if isinstance(item, dict) and "error" in item:
            error = item["error"]
            cls = error["class"]
            message = error["message"]
            mapping = {
                "ValueError": ValueError,
                "RuntimeError": RuntimeError,
                "TimeoutError": TimeoutError,
                "KeyboardInterrupt": KeyboardInterrupt,
            }
            raise mapping.get(cls, type(cls, (Exception,), {}))(message)
        if isinstance(item, dict) and item.get("cancelled"):
            raise KeyboardInterrupt()
        return ns(item)


def message(content, reasoning=None, tool_calls=None):
    msg = {"role": "assistant", "content": content, "tool_calls": None}
    if reasoning is not None:
        msg["reasoning_content"] = reasoning
    if tool_calls:
        msg["tool_calls"] = [
            {
                "id": call_id,
                "type": "function",
                "function": {"name": name, "arguments": arguments},
            }
            for call_id, name, arguments in tool_calls
        ]
        msg["content"] = content or ""
    return {"choices": [{"index": 0, "message": msg, "finish_reason": "stop"}]}


def structured_answer():
    return json.dumps(
        {
            "证据": "离线合成证据：无工具来源，仅用于验证报告渲染。",
            "影响推理": "合成影响：仅用于离线验证。",
            "反证": "合成反证：离线数据不代表真实市场。",
            "未知项": "未知项：未联网、未调用真实模型。",
            "下一步验证": "下一步：由人工复核。",
        },
        ensure_ascii=False,
    )


def base_fixture():
    return {
        "schema": SCHEMA,
        "now": NOW,
        "store": {
            "clock_base": STORE_BASE.isoformat(),
            "clock_step_seconds": STORE_STEP,
            "run_ids": [],
        },
    }


def write_fixture(name, value):
    (FIXTURE_DIR / name).write_text(
        json.dumps(value, ensure_ascii=False, separators=(",", ":")) + "\n",
        encoding="utf-8",
        newline="\n",
    )


def fixture_document(name, run_ids, responses):
    return {
        "schema": SCHEMA,
        "extends": "_base.json",
        "store": {
            "clock_base": STORE_BASE.isoformat(),
            "clock_step_seconds": STORE_STEP,
            "run_ids": list(run_ids),
        },
        "model_responses": responses,
    }


def build_fixtures():
    write_fixture("_base.json", base_fixture())
    write_fixture(
        "ask-plain-reply.json",
        fixture_document("ask-plain", ["run-ask-plain"], [message("你好，我是离线助手。", "离线推理片段")]),
    )
    write_fixture(
        "ask-structured.json",
        fixture_document(
            "ask-structured", ["run-ask-struct"], [message(structured_answer(), "结构化推理片段")]
        ),
    )
    write_fixture(
        "ask-model-error.json",
        fixture_document(
            "ask-model-error",
            ["run-ask-error"],
            [{"error": {"class": "ValueError", "message": "模拟模型调用失败"}}],
        ),
    )
    write_fixture(
        "ask-missing-config.json",
        fixture_document("ask-missing-config", ["run-ask-noconfig"], []),
    )
    write_fixture(
        "ask-portfolio.json",
        fixture_document(
            "ask-portfolio", ["run-ask-portfolio"], [message("已按提供的持仓给出合成建议。", "持仓推理")]
        ),
    )
    write_fixture(
        "ask-file.json",
        fixture_document("ask-file", ["run-ask-file"], [message("已读取授权材料（合成）。", "材料推理")]),
    )
    write_fixture(
        "chat-flow.json",
        fixture_document(
            "chat-flow",
            ["run-chat-1", "run-chat-2"],
            [
                message("你好，我是离线助手。", "第一段推理"),
                message("我可以查询资料、做回测与导出报告。", "第二段推理"),
            ],
        ),
    )
    write_fixture(
        "chat-model-error.json",
        fixture_document(
            "chat-model-error",
            ["run-chat-error"],
            [{"error": {"class": "ValueError", "message": "模拟模型调用失败"}}],
        ),
    )
    (FIXTURE_DIR / "evidence.md").write_text(
        "# 合成授权材料\n\n仅用于离线验证 `--file` 解析与授权文件计数。\n",
        encoding="utf-8",
        newline="\n",
    )
    (FIXTURE_DIR / "config-envless.json").write_text(
        json.dumps(
            {
                "apiKey": "sk-test-secret-1234567890",
                "model": "deepseek-v4-flash",
                "baseUrl": "https://config.example.test",
            },
            ensure_ascii=False,
        )
        + "\n",
        encoding="utf-8",
        newline="\n",
    )
    (FIXTURE_DIR / "config-partial.json").write_text(
        json.dumps(
            {"apiKey": "sk-test-secret-1234567890", "base_url": "https://config.example.test"},
            ensure_ascii=False,
        )
        + "\n",
        encoding="utf-8",
        newline="\n",
    )
    (FIXTURE_DIR / "config-invalid.json").write_text("not json\n", encoding="utf-8", newline="\n")
    (FIXTURE_DIR / "config-array.json").write_text("[]\n", encoding="utf-8", newline="\n")
    (FIXTURE_DIR / "config-no-key.json").write_text(
        json.dumps({"model": "deepseek-flash", "baseUrl": "https://config.example.test"}) + "\n",
        encoding="utf-8",
        newline="\n",
    )


def build_seed_db():
    """Seed a research.db with one old run and two pending memories (pinned ids/timestamps)."""
    with tempfile.TemporaryDirectory(prefix="qagent-agent-seed-") as temp:
        home = Path(temp) / "home"
        home.mkdir()
        ids = iter([SEED_RUN_ID, SEED_MEM_ALPHA, SEED_MEM_BETA])
        with patch.object(store_mod, "uuid4", lambda: SimpleNamespace(hex=next(ids))), patch.object(
            store_mod, "_now", StoreClock()
        ):
            store = Store(home)
            try:
                run_id = store.create_run("旧问题：是否应该调仓", kind="research")
                assert run_id == SEED_RUN_ID
                store.finish_run(
                    run_id,
                    {
                        "report": "旧报告：合成内容\n第二行",
                        "context": {"model": "deepseek-flash", "note": "旧上下文"},
                        "working_memory": {
                            "updated_at": "2026-04-27T01:00:00+00:00",
                            "state": {"goal": "旧目标"},
                            "summary": {"text": ""},
                            "warnings": [],
                        },
                        "status": "completed",
                    },
                    status="completed",
                )
                alpha = store.memory_add("待确认：偏好 A", "agent", True, "preference")
                beta = store.memory_add("待确认：偏好 B", "agent", True, "preference")
                assert alpha["id"] == SEED_MEM_ALPHA, alpha
                assert beta["id"] == SEED_MEM_BETA, beta
            finally:
                store.close()
        shutil.copy2(home / "research.db", FIXTURE_DIR / "seed.db")
    print("seed.db written:", (FIXTURE_DIR / "seed.db").stat().st_size, "B")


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
            os.environ[key] = value.replace("{HOME}", str(home))
    try:
        yield
    finally:
        for name in names:
            os.environ.pop(name, None)
            if saved[name] is not None:
                os.environ[name] = saved[name]


def normalize_text(text, home):
    escaped = home.replace("\\", "\\\\")
    text = text.replace(escaped, "{HOME}").replace(home, "{HOME}")
    # The progress line reports the encoded prompt character count, which includes the
    # absolute authorized-file path and therefore the temp-home path length.
    text = CHARS_RE.sub("消息 {CHARS} 字符（非 token 数）", text)
    return TS_RE.sub("{TS}", text)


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
                name = path.name
                files[name] = normalize_text(path.read_bytes().decode("utf-8"), home)
    return files


def load_fixture(name):
    path = FIXTURE_DIR / name
    value = json.loads(path.read_text(encoding="utf-8"))
    if isinstance(value, dict) and "extends" in value:
        parent = load_fixture(value["extends"])
        merged = dict(parent)
        for key, item in value.items():
            if key != "extends":
                merged[key] = item
        return merged
    return value


def run_case(case):
    with tempfile.TemporaryDirectory(prefix="qagent-agent-golden-") as temp:
        home = (Path(temp) / "home").resolve()
        home.mkdir(parents=True)
        for relative, source in case.get("home_files", {}).items():
            target = home.joinpath(*relative.split("/"))
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(FIXTURE_DIR / source, target)
        if case.get("seed_db"):
            shutil.copy2(FIXTURE_DIR / case["seed_db"], home / "research.db")
        env = dict(case.get("env", {}))
        fixture = None
        if case.get("fixture"):
            fixture_path = FIXTURE_DIR / case["fixture"]
            env["QAGENT_APP_FIXTURE"] = str(fixture_path)
            fixture = load_fixture(case["fixture"])
        if case.get("config_file"):
            shutil.copy2(FIXTURE_DIR / case["config_file"], home / "config.json")
            env.setdefault("QAGENT_CONFIG", "{HOME}\\config.json")
        args = [arg.replace("{HOME}", str(home)) for arg in case["args"]]
        stdin_text = case.get("stdin")
        out, err = Sink(), Sink()

        with contextlib.ExitStack() as stack:
            stack.enter_context(temp_env(home, env))
            ids = fixture["store"]["run_ids"] if fixture else []
            id_iter = iter(ids)
            if case["kind"] in ("ask", "chat"):
                stack.enter_context(patch.object(store_mod, "_now", StoreClock()))
                stack.enter_context(
                    patch.object(store_mod, "uuid4", lambda: SimpleNamespace(hex=next(id_iter)))
                )
            responses = fixture.get("model_responses", []) if fixture else []
            if responses:
                # One shared FakeClient per CLI invocation: `client_from_env()` is called once
                # per research turn, and the scripted queue is consumed sequentially across
                # turns (matching the shared `ScriptedModelClient` in the Rust fixture path).
                fake = FakeClient(responses)
                stack.enter_context(
                    patch.object(agent_mod, "client_from_env", lambda: fake)
                )
            if stdin_text is not None:
                stack.enter_context(patch.object(sys, "stdin", io.StringIO(stdin_text)))
            stack.enter_context(contextlib.redirect_stdout(out.text))
            stack.enter_context(contextlib.redirect_stderr(err.text))
            code = cli.main(args)

        stdout = normalize_text(out.bytes().decode("utf-8"), str(home))
        stderr = normalize_text(err.bytes().decode("utf-8"), str(home))
        reports = collect_tree(home / "reports", str(home))
        memory_files = collect_tree(home / "memory", str(home))
        runs = []
        store = Store(home)
        try:
            for row in store.list_runs():
                runs.append(normalize_value(store.get_run(row["id"]), str(home)))
        finally:
            store.close()
        document = {
            "name": case["name"],
            "kind": case["kind"],
            "args": case["args"],
            "stdin": stdin_text,
            "fixture": case.get("fixture"),
            "env": case.get("env", {}),
            "config_file": case.get("config_file"),
            "home_files": case.get("home_files", {}),
            "seed_db": case.get("seed_db"),
            "code": code,
            "stdout": stdout,
            "stderr": stderr,
            "reports": reports,
            "memory_files": memory_files,
            "runs": runs,
        }
        print(
            f"{case['name']}: code={code} stdout={len(stdout.encode('utf-8'))}B "
            f"stderr={len(stderr.encode('utf-8'))}B runs={len(runs)} "
            f"reports={len(reports)} memory={len(memory_files)}"
        )
        return document


CHAT_FLOW_STDIN = (
    "/help\n"
    "/portfolio\n"
    '/portfolio {"cash":10000,"positions":[],"as_of":"2026-04-27T10:00:00+08:00"}\n'
    "/portfolio\n"
    "/portfolio broken\n"
    "你好\n"
    "/context\n"
    "/state\n"
    "/thinking off\n"
    "你能做什么\n"
    "/context\n"
    "/thinking on\n"
    "/sessions\n"
    "/memory\n"
    "/new\n"
    "/portfolio clear\n"
    "/unknown\n"
    "/exit\n"
)

SEEDED_CHAT_STDIN = (
    "/sessions\n"
    "/open run-seed\n"
    "/context\n"
    "/state\n"
    "/resume run-seed\n"
    "/memory\n"
    "/approve mem-alpha-0001\n"
    "/reject mem-beta-0002\n"
    "/memory\n"
    "/exit\n"
)

CASES = [
    {
        "name": "ask-plain-reply",
        "kind": "ask",
        "args": ["ask", "你可以做什么"],
        "fixture": "ask-plain-reply.json",
    },
    {
        "name": "ask-structured-report-no-thinking",
        "kind": "ask",
        "args": ["ask", "分析当前市场", "--no-thinking"],
        "fixture": "ask-structured.json",
    },
    {
        "name": "ask-model-error",
        "kind": "ask",
        "args": ["ask", "触发模型错误"],
        "fixture": "ask-model-error.json",
    },
    {
        "name": "ask-missing-config",
        "kind": "ask",
        "args": ["ask", "缺少模型配置"],
        "fixture": "ask-missing-config.json",
    },
    {
        "name": "ask-portfolio",
        "kind": "ask",
        "args": [
            "ask",
            "我的持仓怎么调仓",
            "--portfolio",
            '{"cash":10000,"positions":[{"symbol":"510300","quantity":100,"available_quantity":100}],"as_of":"2026-04-27T10:00:00+08:00"}',
        ],
        "fixture": "ask-portfolio.json",
    },
    {
        "name": "ask-file",
        "kind": "ask",
        "args": ["ask", "看看材料", "--file", "{HOME}/evidence.md"],
        "fixture": "ask-file.json",
        "home_files": {"evidence.md": "evidence.md"},
    },
    {
        "name": "ask-invalid-portfolio",
        "kind": "ask",
        "args": ["ask", "调仓", "--portfolio", '{"cash": -1, "positions": []}'],
    },
    {
        "name": "ask-empty-question",
        "kind": "ask",
        "args": ["ask", ""],
    },
    {
        "name": "chat-plain-flow",
        "kind": "chat",
        "args": ["chat", "--plain"],
        "stdin": CHAT_FLOW_STDIN,
        "fixture": "chat-flow.json",
    },
    {
        "name": "chat-model-error",
        "kind": "chat",
        "args": ["chat", "--plain"],
        "stdin": "失败测试\n/exit\n",
        "fixture": "chat-model-error.json",
    },
    {
        "name": "chat-seeded-open-resume-memory",
        "kind": "chat",
        "args": ["chat", "--plain"],
        "stdin": SEEDED_CHAT_STDIN,
        "seed_db": "seed.db",
    },
    {
        "name": "chat-open-missing",
        "kind": "chat",
        "args": ["chat", "--plain"],
        "stdin": "/open nope\n",
    },
    {
        "name": "chat-invalid-portfolio-arg",
        "kind": "chat",
        "args": ["chat", "--plain", "--portfolio", '{"cash": -1, "positions": []}'],
    },
    {
        "name": "doctor-missing-config",
        "kind": "doctor",
        "args": ["doctor"],
    },
    {
        "name": "doctor-env-complete",
        "kind": "doctor",
        "args": ["doctor"],
        "env": {
            "LLM_BASE_URL": "https://example.test/v1",
            "LLM_MODEL": "deepseek-v4-flash",
            "LLM_API_KEY": "sk-test-secret-1234567890",
        },
    },
    {
        "name": "doctor-config-file",
        "kind": "doctor",
        "args": ["doctor"],
        "config_file": "config-envless.json",
    },
    {
        "name": "doctor-partial-config",
        "kind": "doctor",
        "args": ["doctor"],
        "env": {"LLM_MODEL": "deepseek-v4-flash"},
        "config_file": "config-partial.json",
    },
    {
        "name": "doctor-invalid-config-json",
        "kind": "doctor",
        "args": ["doctor"],
        "config_file": "config-invalid.json",
    },
    {
        "name": "doctor-config-not-object",
        "kind": "doctor",
        "args": ["doctor"],
        "config_file": "config-array.json",
    },
    {
        "name": "doctor-no-key",
        "kind": "doctor",
        "args": ["doctor"],
        "config_file": "config-no-key.json",
    },
]


def main():
    if FIXTURE_DIR.exists():
        shutil.rmtree(FIXTURE_DIR)
    FIXTURE_DIR.mkdir(parents=True)
    build_fixtures()
    build_seed_db()
    documents = [run_case(case) for case in CASES]
    GOLDEN.write_text(
        json.dumps(
            {"schema": "qagent/app-agent-golden@1", "cases": documents},
            ensure_ascii=False,
            indent=2,
        )
        + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"golden: {len(documents)} cases, {GOLDEN.stat().st_size}B")


if __name__ == "__main__":
    main()
