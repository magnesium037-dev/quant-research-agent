"""Offline Python <-> Rust differential for rust/qagent-llm.

Default: compares every case output produced by the ORIGINAL `qagent.agent` model layer
(config, endpoint validation, `clean`/`encoded`/`stream_preview`, the OpenAI SDK's SSE
decoder, `streamed_message` over a loopback HTTP server, and non-streaming
`chat.completions.create` over a loopback server) against `llm-driver.exe`, and compares
every output byte-for-byte after canonical JSON serialization.

  .venv\\Scripts\\python.exe rust\\qagent-llm\\tests\\differential.py
  .venv\\Scripts\\python.exe rust\\qagent-llm\\tests\\differential.py --write-golden

No real model or external network is used: the only HTTP server binds 127.0.0.1 and
serves fixed synthetic JSON/SSE fixtures. API keys are synthetic test strings.
"""

import argparse
import collections
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import nullcontext
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
CRATE = HERE.parent
REPO = CRATE.parent.parent
FIXTURES = HERE / "fixtures"
CONFIG_FIXTURES = FIXTURES / "config"
GOLDEN = HERE / "golden" / "expected.jsonl"
RUST_BIN = CRATE / "target" / "debug" / "llm-driver.exe"

sys.path.insert(0, str(REPO / "src"))

import openai  # noqa: E402
from openai._streaming import SSEDecoder  # noqa: E402
from qagent import agent  # noqa: E402

REAL_OPENAI = openai.OpenAI
KEY = "sk-stream-key-1234567890"


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def project(exc):
    visible = str(exc) if isinstance(exc, ValueError) else type(exc).__name__
    return {"class": type(exc).__name__, "visible": visible, "is_value_error": isinstance(exc, ValueError),
            "safe": safe_model_error(exc)}


def safe_model_error(exc):
    """Pilot `safe_model_error` projection (provider-body-free diagnosis)."""
    body = getattr(exc, "body", {})
    error = body.get("error", body) if isinstance(body, dict) else {}
    message = str(error.get("message", "")).lower() if isinstance(error, dict) else ""
    headers = getattr(getattr(exc, "response", None), "headers", {})
    retry_after = headers.get("retry-after") if headers else None
    retry_after = retry_after if retry_after is not None and str(retry_after).replace(".", "", 1).isdigit() else None
    allowed_codes = {"rate_limit_exceeded", "insufficient_quota", "tokens", "requests", "rate_limit_error", "upstream_error"}
    mentions = [word for word in ("timeout", "context", "token", "tool", "rate", "quota", "upstream", "rpm", "tpm", "daily", "per minute", "per day") if word in message]
    mentions += [label for text, label in (("超时", "timeout_zh"), ("中断", "interrupted_zh"), ("额度", "quota_zh")) if text in message]
    return {"exception": type(exc).__name__, "http_status": getattr(exc, "status_code", None),
            "error_code": error.get("code") if isinstance(error, dict) and error.get("code") in allowed_codes else None,
            "error_type": error.get("type") if isinstance(error, dict) and error.get("type") in allowed_codes else None,
            "retry_after_seconds": retry_after, "mentions": mentions}


def h(text):
    if isinstance(text, str):
        text = text.encode("utf-8")
    return text.hex()


def sse_bytes(*events):
    """Build an SSE body. Each event is a JSON object/string, '[DONE]', or raw SSE lines."""
    out = []
    for event in events:
        if isinstance(event, str):
            out.append(event)
        elif event == "[DONE]":
            out.append("data: [DONE]\n\n")
        else:
            out.append("data: " + json.dumps(event, ensure_ascii=False, separators=(",", ":")) + "\n\n")
    return "".join(out)


def sse_chunks(body, size=None, wire_split=None):
    data = body.encode("utf-8") if isinstance(body, str) else body
    if wire_split is not None:
        return [h(part) for part in wire_split]
    if size is None:
        return [h(data)]
    return [h(data[i:i + size]) for i in range(0, len(data), size)]


# ---------------------------------------------------------------------------- loopback


class Loopback:
    def __init__(self):
        self.replies = collections.deque()
        self.requests = []
        self.lock = threading.Lock()
        outer = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *args):
                pass

            def do_POST(self):
                length = int(self.headers.get("content-length", "0"))
                body = self.rfile.read(length)
                with outer.lock:
                    outer.requests.append({
                        "path": self.path,
                        "headers": {key.lower(): value for key, value in self.headers.items()},
                        "body": body.decode("utf-8"),
                    })
                    status, headers, payload = outer.replies.popleft()
                if isinstance(payload, str):
                    payload = payload.encode("utf-8")
                self.send_response(status)
                for key, value in headers.items():
                    self.send_header(key, value)
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                try:
                    self.wfile.write(payload)
                    self.wfile.flush()
                except OSError:
                    pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def queue(self, status, headers, payload):
        with self.lock:
            self.replies.append((status, headers, payload))

    def take_request(self):
        with self.lock:
            request = self.requests[0] if self.requests else None
            self.requests.clear()
            return request

    def base_url(self):
        return f"http://127.0.0.1:{self.port}/v1"


LOOPBACK = None


def request_view(request):
    if request is None:
        return None
    headers = request["headers"]
    return {
        "path": request["path"],
        "authorization": headers.get("authorization"),
        "content_type": headers.get("content-type"),
        "accept": headers.get("accept"),
        "body": request["body"],
    }


# ---------------------------------------------------------------------------- Python side


def py_config(inp):
    env = inp.get("env", {})
    out = {}
    home_ctx = nullcontext() if inp.get("use_env_home") else patch.object(
        Path, "home", return_value=Path(inp.get("home", "C:/home/tester")))
    with patch.dict(os.environ, env, clear=True), home_ctx:
        cfg = None
        try:
            cfg = agent.model_config()
            out["config"] = {
                "ok": True,
                "base_url": cfg["base_url"],
                "model": cfg["model"],
                "api_key": cfg["api_key"],
                "source": cfg["source"],
            }
        except Exception as exc:
            out["config"] = {"ok": False, "error": project(exc)}
        try:
            captured = {}

            class Dummy:
                def __init__(self, **kwargs):
                    captured.update(kwargs)

            with patch("openai.OpenAI", Dummy):
                agent.client_from_env()
            sdk = REAL_OPENAI(base_url=captured["base_url"], api_key=captured["api_key"])
            endpoint = str(sdk._prepare_url("/chat/completions"))
            out["client"] = {
                "ok": True,
                "base_url": captured["base_url"],
                "endpoint": endpoint,
                "model": cfg["model"] if isinstance(cfg, dict) else None,
                "api_key": captured["api_key"],
                "source": cfg["source"] if isinstance(cfg, dict) else None,
                "max_retries": captured.get("max_retries"),
                "timeout": captured.get("timeout"),
            }
        except Exception as exc:
            out["client"] = {"ok": False, "error": project(exc)}
    return out


def py_url(inp):
    url = inp["base_url"]
    captured = {}

    class Dummy:
        def __init__(self, **kwargs):
            captured.update(kwargs)

    try:
        with patch.object(agent, "model_config", return_value={"base_url": url, "model": "fake", "api_key": "example"}), \
                patch("openai.OpenAI", Dummy):
            agent.client_from_env()
        sdk = REAL_OPENAI(base_url=captured["base_url"], api_key=captured["api_key"])
        return {
            "ok": True,
            "base_url": captured["base_url"],
            "endpoint": str(sdk._prepare_url("/chat/completions")),
            "max_retries": captured.get("max_retries"),
            "timeout": captured.get("timeout"),
        }
    except Exception as exc:
        return {"ok": False, "error": project(exc)}


def py_redact(inp):
    env = inp.get("env", {})
    value = inp.get("value")
    out = {}
    with patch.dict(os.environ, env, clear=True):
        try:
            cleaned = agent.clean(value)
            out["clean"] = cleaned
            out["encoded"] = agent.encoded(value)
        except Exception as exc:
            return {"error": project(exc)}
        out["previews"] = [
            {"text": item["text"], "final": item.get("final", False),
             "result": agent.stream_preview(item["text"], final=item.get("final", False))}
            for item in inp.get("previews", [])
        ]
    return out


def py_sse(inp):
    chunks = [bytes.fromhex(item) for item in inp.get("chunks_hex", [])]
    decoder = SSEDecoder()
    events = []
    try:
        for event in decoder.iter_bytes(iter(chunks)):
            events.append({"event": event.event, "data": event.data, "id": event.id, "retry": event.retry})
        return {"ok": True, "events": events}
    except Exception as exc:
        return {"ok": False, "error": project(exc)}


def fake_monotonic(values):
    queue = collections.deque(values)
    last = [0.0]
    if queue:
        last[0] = queue.popleft()

    def monotonic():
        if queue:
            last[0] = queue.popleft()
        return last[0]

    return monotonic


def py_stream(inp):
    env = dict(inp.get("env", {}))
    env["LLM_BASE_URL"] = LOOPBACK.base_url()
    env.setdefault("LLM_MODEL", "fake")
    env.setdefault("LLM_API_KEY", KEY)
    env["NO_PROXY"] = env["no_proxy"] = "127.0.0.1,localhost"
    sse_body = b"".join(bytes.fromhex(chunk) for chunk in inp["sse_hex_chunks"])
    LOOPBACK.queue(200, {"Content-Type": "text/event-stream"}, sse_body)
    events = []
    cancel = threading.Event()
    cancel_on_first = inp.get("cancel_on_first_stream_event", False)
    clock = fake_monotonic([item / 1000.0 for item in inp.get("clock_ms", [])])
    fake_time = SimpleNamespace(monotonic=clock)

    def emit(kind, value):
        events.append([kind, compact(agent.clean(value))])
        if cancel_on_first and kind == "stream" and not cancel.is_set():
            cancel.set()

    out = {}
    with patch.dict(os.environ, env, clear=True), patch.object(agent, "time", fake_time), \
            patch.object(Path, "home", return_value=Path("C:/home/tester")):
        client = agent.client_from_env()
        try:
            result = agent.streamed_message(
                client, inp["model"], inp["messages"], emit, cancel.is_set, tools=inp["tools"]
            )
            out["result"] = {
                "content": result.content,
                "reasoning_content": getattr(result, "reasoning_content", None),
                "tool_calls": [
                    {"id": call.id, "name": call.function.name, "arguments": call.function.arguments}
                    for call in result.tool_calls
                ],
            }
            out["error"] = None
        except BaseException as exc:  # KeyboardInterrupt is not an Exception
            out["result"] = None
            out["error"] = project(exc)
        finally:
            client.close()
    out["events"] = events
    out["request"] = request_view(LOOPBACK.take_request())
    return out


def py_nonstream(inp):
    env = dict(inp.get("env", {}))
    env["LLM_BASE_URL"] = LOOPBACK.base_url()
    env.setdefault("LLM_MODEL", "fake")
    env.setdefault("LLM_API_KEY", KEY)
    env["NO_PROXY"] = env["no_proxy"] = "127.0.0.1,localhost"
    headers = {key: value for key, value in inp.get("headers", {}).items()}
    if "content-type" not in {key.lower() for key in headers}:
        headers["Content-Type"] = "application/json"
    if inp.get("body_hex") is not None:
        payload = bytes.fromhex(inp["body_hex"])
    else:
        payload = inp.get("body_text", "").encode("utf-8")
    LOOPBACK.queue(inp.get("status", 200), headers, payload)
    out = {}
    with patch.dict(os.environ, env, clear=True), patch.object(Path, "home", return_value=Path("C:/home/tester")):
        client = agent.client_from_env()
        try:
            kwargs = {"model": inp["model"], "messages": inp["messages"]}
            for name in ("max_tokens", "tools", "tool_choice", "response_format"):
                if name in inp:
                    kwargs[name] = inp[name]
            response = client.chat.completions.create(**kwargs)
            usage = getattr(response, "usage", None)
            usage_json = compact(usage.model_dump(exclude_none=True)) if usage else None
            message = response.choices[0].message
            calls = message.tool_calls or []
            out["result"] = {
                "content": message.content,
                "reasoning_content": getattr(message, "reasoning_content", None),
                "tool_calls": [
                    {"id": call.id, "name": call.function.name, "arguments": call.function.arguments}
                    for call in calls
                ],
                "usage_json": usage_json,
                "model": getattr(response, "model", None),
            }
            out["error"] = None
        except Exception as exc:
            out["result"] = None
            out["error"] = project(exc)
        finally:
            client.close()
    out["request"] = request_view(LOOPBACK.take_request())
    return out


def py_probe(inp):
    env = dict(inp.get("env", {}))
    env["LLM_BASE_URL"] = LOOPBACK.base_url()
    env.setdefault("LLM_MODEL", "fake")
    env.setdefault("LLM_API_KEY", KEY)
    env["NO_PROXY"] = env["no_proxy"] = "127.0.0.1,localhost"
    headers = {key: value for key, value in inp.get("headers", {}).items()}
    if "content-type" not in {key.lower() for key in headers}:
        headers["Content-Type"] = "application/json"
    if inp.get("body_hex") is not None:
        payload = bytes.fromhex(inp["body_hex"])
    else:
        payload = inp.get("body_text", "").encode("utf-8")
    LOOPBACK.queue(inp.get("status", 200), headers, payload)
    out = {}
    with patch.dict(os.environ, env, clear=True), patch.object(Path, "home", return_value=Path("C:/home/tester")):
        client = agent.client_from_env()
        try:
            agent.probe_tools(client, inp.get("model", "fake"))
            out["ok"] = True
            out["error"] = None
        except Exception as exc:
            out["ok"] = False
            out["error"] = project(exc)
        finally:
            client.close()
    out["request"] = request_view(LOOPBACK.take_request())
    return out


PY_OPS = {
    "config": py_config,
    "url": py_url,
    "redact": py_redact,
    "sse": py_sse,
    "stream": py_stream,
    "nonstream": py_nonstream,
    "probe": py_probe,
}


# ---------------------------------------------------------------------------- cases


def build_cases():
    cases = []

    def add(op, inp):
        if op == "config":
            files = {}
            for key in ("QAGENT_CONFIG",):
                path = inp.get("env", {}).get(key)
                if path and Path(path).is_file():
                    files[path] = Path(path).read_text(encoding="utf-8")
            inp.setdefault("files", files)
        cases.append({"id": f"{op}_{len(cases) + 1:03d}", "op": op, "input": inp})

    # ---- config & URL
    home = "C:/home/tester"
    cfg_a = str(CONFIG_FIXTURES / "reasonix_a.json")
    cfg_b = str(CONFIG_FIXTURES / "reasonix_b.json")
    cfg_bad = str(CONFIG_FIXTURES / "invalid.json")
    cfg_list = str(CONFIG_FIXTURES / "list.json")
    cfg_unknown = str(CONFIG_FIXTURES / "unknown_only.json")
    add("config", {"env": {"LLM_BASE_URL": "https://api.example.org/v1", "LLM_MODEL": "deepseek-v4-flash",
                           "LLM_API_KEY": "sk-env-key-1234567890", "QAGENT_CONFIG": cfg_bad}, "home": home})
    add("config", {"env": {"LLM_MODEL": "custom-model", "QAGENT_CONFIG": cfg_a}, "home": home})
    add("config", {"env": {"QAGENT_CONFIG": cfg_b}, "home": home})
    add("config", {"env": {"LLM_API_KEY": "sk-env-only-1234567890", "QAGENT_CONFIG": cfg_b}, "home": home})
    add("config", {"env": {"QAGENT_CONFIG": cfg_bad}, "home": home})
    add("config", {"env": {"QAGENT_CONFIG": cfg_unknown}, "home": home})
    add("config", {"env": {"LLM_MODEL": "deepseek-v4-flash-vision-exp", "QAGENT_CONFIG": cfg_list}, "home": home})
    add("config", {"env": {"LLM_MODEL": "deepseek-v4-flash"}, "home": home})
    add("config", {"env": {"LLM_MODEL": "fake", "LLM_API_KEY": ""}, "home": home})
    add("config", {"env": {"QAGENT_CONFIG": cfg_a, "LLM_BASE_URL": "http://127.0.0.1:18789/v1"}, "home": home})
    add("config", {"env": {"QAGENT_CONFIG": str(CONFIG_FIXTURES / "missing.json")}, "home": home})

    url_accept = [
        "http://127.0.0.1:18789/v1",
        "http://[::1]:18789/v1",
        "https://api.example.org/v1",
        "http://127.0.0.1:18789",
        "http://[::1]:18789/v1/",
        "https://api.example.org",
        "https://api.example.org/v1/",
        "https://api.example.org:8443/v1",
        "https://api.example.org:443/v1",
        "http://127.0.0.1:18789/v1//",
        "http://127.0.0.1:18789/v1/chat",
        "HTTP://127.0.0.1:18789/v1",
        "http://127.0.0.1:0/v1",
        "http://127.0.0.1:/v1",
        "http://@127.0.0.1/v1",
    ]
    url_reject = [
        "http://localhost:18789/v1",
        "http://gateway.example/v1",
        "http://127.0.0.2/v1",
        "http://192.168.1.1/v1",
        "http://[::ffff:127.0.0.1]/v1",
        "http://user:pass@127.0.0.1/v1",
        "http://127.0.0.1:bad/v1",
        "http://127.0.0.1:v1#fragment",
        "http://127.0.0.1/v1?api_key=x",
        "http://127.0.0.1:99999/v1",
        "http://127.0.0.1:bad/v1?x=1",
        "http://user@127.0.0.1/v1",
        "http://:pass@127.0.0.1/v1",
        "ftp://127.0.0.1/v1",
        "127.0.0.1:18789/v1",
        "https://",
        "http://[::1/v1",
    ]
    for url in url_accept + url_reject:
        add("url", {"base_url": url})

    # ---- redaction
    add("redact", {
        "env": {"LLM_API_KEY": "private-token", "FEISHU_APP_SECRET": "channel-secret"},
        "value": {"x": "private-token", "y": "a channel-secret b", "z": "sk-abcdefghijklmnop",
                  "nested": [{"k": "private-token-channel-secret"}, "中文😀", 1.5, 1e16, None, True],
                  "empty": "", "percent": "100%"},
        "previews": [
            {"text": "hello private-tok", "final": False},
            {"text": "hello private-token", "final": False},
            {"text": "hello private-token", "final": True},
            {"text": "sk-", "final": False},
            {"text": "a sk-abc_def-123 b", "final": True},
            {"text": "a\rb\tc\nd\u0000e\u007ff", "final": False},
            {"text": "中文 private-token 结束", "final": False},
        ],
    })
    add("redact", {
        "env": {"LLM_API_KEY": "sk-test-secret-1234567890", "FEISHU_APP_SECRET": ""},
        "value": {"msg": "token sk-test-secret-1234567890 end", "sk": "sk-1234567890ab", "short": "sk-123"},
        "previews": [
            {"text": "token sk-test-secret-1234", "final": False},
            {"text": "token sk-test-secret-1234", "final": True},
            {"text": "token sk-test-secret-1234567890", "final": False},
        ],
    })
    add("redact", {
        "env": {"LLM_API_KEY": "私钥-key", "FEISHU_APP_SECRET": "秘密"},
        "value": {"a": "私钥-key", "b": "秘密"},
        "previews": [
            {"text": "x 私钥-ke", "final": False},
            {"text": "x 私钥-key", "final": True},
            {"text": "x 秘密", "final": False},
        ],
    })

    # ---- SSE decoder (against the SDK's SSEDecoder)
    multiline = 'data: {"a":1,\ndata: "b":2}\n\ndata: [DONE] trailing\n\n'
    crlf = ": keepalive\r\nevent: note\r\nid: 7\r\nretry: 150\r\ndata: first\r\n\r\ndata: second\r\n\r\n"
    add("sse", {"chunks_hex": sse_chunks(multiline)})
    add("sse", {"chunks_hex": sse_chunks(multiline, size=1)})
    add("sse", {"chunks_hex": sse_chunks(multiline, size=3)})
    add("sse", {"chunks_hex": sse_chunks(crlf, size=2)})
    add("sse", {"chunks_hex": sse_chunks("data: {\"text\":\"中文😀\"}\r\n\r\n", size=1)})
    add("sse", {"chunks_hex": sse_chunks('data: {"x":1}\n')})
    add("sse", {"chunks_hex": sse_chunks('data: {"x":1}')})
    add("sse", {"chunks_hex": sse_chunks("event: ping\n\n")})
    add("sse", {"chunks_hex": sse_chunks("\ufeffdata: x\n\ndata: y\n\n")})
    add("sse", {"chunks_hex": sse_chunks("id: 1\ndata: a\n\ndata: b\n\n")})
    add("sse", {"chunks_hex": sse_chunks("retry: 100\nretry: bad\ndata: x\n\n")})
    add("sse", {"chunks_hex": sse_chunks("id: a\0b\ndata: x\n\n")})
    add("sse", {"chunks_hex": sse_chunks("data: a\rdata: b\r\r")})
    add("sse", {"chunks_hex": sse_chunks("data\n\n")})
    add("sse", {"chunks_hex": sse_chunks("data:x\n\n")})
    add("sse", {"chunks_hex": sse_chunks("data:  a\n\n")})
    add("sse", {"chunks_hex": sse_chunks(b"data: \xff\n\n")})
    add("sse", {"chunks_hex": sse_chunks(b"data: \xe2\x82")})
    add("sse", {"chunks_hex": sse_chunks(b"data: a\xc3\n\n")})
    add("sse", {"chunks_hex": sse_chunks(": comment only\n\n")})
    add("sse", {"chunks_hex": sse_chunks("data: one\n\ndata: two\n\n")})

    # ---- streaming through agent.streamed_message (SDK + loopback) vs driver (scripted)
    get_news_tool = {
        "type": "function",
        "function": {"name": "get_news", "description": "最新新闻。", "parameters": {
            "type": "object", "properties": {"keyword": {"type": "string", "maxLength": 100}},
            "required": [], "additionalProperties": False}},
    }
    tools = [get_news_tool]
    base_env = {"LLM_API_KEY": KEY, "FEISHU_APP_SECRET": "stream-secret"}

    def stream_case(messages, tools_value, events_body, clock_ms, **extra):
        inp = {"env": dict(base_env), "model": "fake", "messages": messages, "tools": tools_value,
               "sse_hex_chunks": sse_chunks(events_body), "clock_ms": clock_ms}
        inp.update(extra)
        add("stream", inp)

    user = [{"role": "user", "content": "测试"}]

    # basic: reasoning + split tool args + usage-only + DONE
    body = sse_bytes(
        {"id": "c1", "object": "chat.completion.chunk", "created": 1, "model": "m1",
         "choices": [{"index": 0, "delta": {"role": "assistant", "content": "", "reasoning_content": "先查工具。"},
                      "finish_reason": None}]},
        {"id": "c1", "object": "chat.completion.chunk", "created": 1, "model": "m1",
         "choices": [{"index": 0, "delta": {"tool_calls": [
             {"index": 0, "id": "t1", "type": "function", "function": {"name": "get_news", "arguments": "{\"key"}}
         ]}, "finish_reason": None}]},
        {"id": "c1", "object": "chat.completion.chunk", "created": 1, "model": "m1",
         "choices": [{"index": 0, "delta": {"tool_calls": [
             {"index": 0, "function": {"arguments": "word\":\"\"}"}}
         ]}, "finish_reason": "tool_calls"}]},
        {"id": "c1", "object": "chat.completion.chunk", "created": 1, "model": "m1", "choices": [],
         "usage": {"prompt_tokens": 20, "completion_tokens": 10, "total_tokens": 30}},
        "[DONE]",
    )
    stream_case(user, tools, body, [100000, 100000])

    # content + stop, secret split across chunks, preview throttle (3 previews: 2 non-final + final)
    body = sse_bytes(
        {"id": "c", "choices": [{"index": 0, "delta": {"content": "令牌 sk-stream-key-1234"}, "finish_reason": None}]},
        {"id": "c", "choices": [{"index": 0, "delta": {"content": "567890 完"}, "finish_reason": None}]},
        {"id": "c", "choices": [{"index": 0, "delta": {"content": "。"}, "finish_reason": "stop"}]},
        "[DONE]",
    )
    stream_case(user, [], body, [100000, 100000, 100030, 100200, 100200, 100210, 100210])

    # reasoning secret split; raw reasoning returned, previews redacted
    body = sse_bytes(
        {"id": "c", "choices": [{"index": 0, "delta": {"reasoning_content": "私有 sk-stream-key-1234"}, "finish_reason": None}]},
        {"id": "c", "choices": [{"index": 0, "delta": {"reasoning_content": "567890", "content": "答"}, "finish_reason": "stop"}]},
        "[DONE]",
    )
    stream_case(user, [], body, [100000, 100000, 100030])

    # two tools interleaved, missing index shares the None key, no function-only part
    body = sse_bytes(
        {"id": "c", "choices": [{"index": 0, "delta": {"tool_calls": [
            {"index": 1, "id": "b", "type": "function", "function": {"name": "second", "arguments": "{\"n\":1"}},
            {"id": "a", "type": "function", "function": {"name": "first", "arguments": "{\"m\":2"}},
        ]}, "finish_reason": None}]},
        {"id": "c", "choices": [{"index": 0, "delta": {"tool_calls": [
            {"index": 1, "function": {"arguments": "}"}},
            {"function": {"arguments": "}"}},
        ]}, "finish_reason": "tool_calls"}]},
        "[DONE]",
    )
    stream_case(user, tools, body, [100000, 100000])

    # finish "length" -> truncated draft not published
    body = sse_bytes(
        {"id": "c", "choices": [{"index": 0, "delta": {"content": "截断内容"}, "finish_reason": "length"}]},
        "[DONE]",
    )
    stream_case(user, [], body, [100000, 100000])

    # missing finish_reason (clean EOF without DONE) -> incomplete
    body = sse_bytes(
        {"id": "c", "choices": [{"index": 0, "delta": {"content": "草稿"}, "finish_reason": None}]},
    )
    stream_case(user, [], body, [100000, 100000])

    # tool call missing id/name: final preview + tokens emitted before the error
    body = sse_bytes(
        {"id": "c", "choices": [{"index": 0, "delta": {"tool_calls": [
            {"index": 0, "id": "", "function": {"name": "get_news", "arguments": "{}"}}
        ]}, "finish_reason": "tool_calls"}]},
        "[DONE]",
    )
    stream_case(user, tools, body, [100000, 100000])

    # provider error event -> APIError
    body = sse_bytes({"error": {"message": "provider exploded", "type": "upstream_error", "code": "upstream_error"}})
    stream_case(user, [], body, [100000])

    # malformed SSE JSON -> JSONDecodeError (ValueError; verbatim message)
    stream_case(user, [], "data: {not json}\n\n", [100000])
    stream_case(user, [], "data: not json\n\n", [100000])

    # cancel after first stream preview -> KeyboardInterrupt, draft not published
    body = sse_bytes(
        {"id": "c", "choices": [{"index": 0, "delta": {"content": "未核验草稿"}, "finish_reason": None}]},
        {"id": "c", "choices": [{"index": 0, "delta": {"content": "后文"}, "finish_reason": "stop"}]},
        "[DONE]",
    )
    stream_case(user, [], body, [100000, 100000], cancel_on_first_stream_event=True)

    # multiline data, CRLF, comments, usage-only block, DONE with suffix
    body = (
        ": keepalive\r\n"
        'data: {"id":"c","choices":[{"index":0,"delta":{"content":"甲"},"finish_reason":null}]}\r\n\r\n'
        'data: {"id":"c","choices":[{"index":0,\r\n'
        'data: "delta":{"content":"乙"},"finish_reason":"stop"}]}\r\n\r\n'
        'data: {"id":"c","choices":[],"usage":{"completion_tokens":2,"prompt_tokens":1,"total_tokens":3}}\r\n\r\n'
        'data: [DONE] trailing\r\n\r\n'
        'data: {"id":"c","choices":[{"index":0,"delta":{"content":"忽略"},"finish_reason":"stop"}]}\r\n\r\n'
    )
    stream_case(user, [], body, [100000, 100000, 100030, 100200, 100200, 100210, 100210])

    # assistant reasoning_content and tool result round-trip in the request body
    roundtrip_messages = [
        {"role": "user", "content": "查一下"},
        {"role": "assistant", "content": "", "tool_calls": [
            {"id": "call-0", "type": "function", "function": {"name": "get_news", "arguments": "{\"keyword\": \"\"}"}}
        ], "reasoning_content": "先查工具。"},
        {"role": "tool", "tool_call_id": "call-0", "content": "{\"items\": []}"},
    ]
    body = sse_bytes(
        {"id": "c", "choices": [{"index": 0, "delta": {"content": "完成"}, "finish_reason": "stop"}]},
        "[DONE]",
    )
    stream_case(roundtrip_messages, tools, body, [100000, 100000])

    # unknown fields and reasoning alias ignored; role-only delta
    body = sse_bytes(
        {"id": "c", "system_fingerprint": "fp", "choices": [{"index": 0, "delta": {"role": "assistant", "content": "hi", "reasoning": "alt"}, "finish_reason": "stop"}]},
        "[DONE]",
    )
    stream_case(user, [], body, [100000, 100000])

    # ---- non-streaming through chat.completions.create (SDK + loopback) vs driver (scripted)
    def nonstream_case(body_value, status=200, headers=None, body_text=None, **extra):
        inp = {"env": dict(base_env), "model": "fake", "messages": [{"role": "user", "content": "你好"}],
               "status": status, "headers": headers or {}}
        if body_text is not None:
            inp["body_text"] = body_text
        else:
            inp["body_text"] = json.dumps(body_value, ensure_ascii=False)
        inp.update(extra)
        add("nonstream", inp)

    def completion(message, usage=None, finish="stop", model="m1", extra=None):
        payload = {"id": "chatcmpl-1", "object": "chat.completion", "created": 1, "model": model,
                   "choices": [{"index": 0, "message": message, "finish_reason": finish}]}
        if usage is not None:
            payload["usage"] = usage
        if extra:
            payload.update(extra)
        return payload

    nonstream_case(completion(
        {"role": "assistant", "content": "hi", "reasoning_content": "think"},
        usage={"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3,
               "prompt_cache_hit_tokens": 7,
               "completion_tokens_details": {"reasoning_tokens": 5, "audio_tokens": None},
               "prompt_tokens_details": None},
    ))
    nonstream_case(completion(
        {"role": "assistant", "content": None, "reasoning_content": "r", "tool_calls": [
            {"id": "call-1", "type": "function", "function": {"name": "get_news", "arguments": "{\"keyword\": \"\"}"}},
            {"id": "call-2", "type": "function", "function": {"name": "get_quotes", "arguments": "{\"symbols\": [\"510300\"]}"}},
        ]},
        usage={"completion_tokens": 2, "prompt_tokens": 1, "total_tokens": 3},
        finish="tool_calls",
    ), tools=tools, max_tokens=8192)
    nonstream_case(completion({"role": "assistant", "content": "hi", "reasoning": "alt"}))
    nonstream_case(completion({"role": "assistant", "content": None}))
    nonstream_case({"object": "chat.completion", "created": 1, "model": "m", "choices": [
        {"index": 0, "message": {"role": "assistant", "content": "hi"}, "finish_reason": "stop"}]})
    nonstream_case(completion({"role": "assistant", "content": "hi"},
                              usage={"completion_tokens": 2, "prompt_tokens": 1}))
    nonstream_case(completion({"role": "assistant", "content": "hi"},
                              usage={"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3, "extra_usage": {"x": 1}}))
    nonstream_case({"id": "x", "model": "m", "choices": []})
    nonstream_case({"id": "x", "model": "m"})
    nonstream_case({"id": "x", "model": "m", "choices": [None]})
    nonstream_case({"id": "x", "model": "m", "choices": [{"index": 0, "message": None, "finish_reason": "stop"}]})
    nonstream_case({"id": "x", "model": "m", "choices": [{"index": 0, "message": {"role": "assistant", "content": None, "tool_calls": [
        {"id": "t1", "type": "function", "function": {"name": "f", "arguments": "{}"}}]}, "finish_reason": "tool_calls"}]})
    nonstream_case({"id": "x", "model": "m", "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi"}, "finish_reason": "stop"}], "usage": "x"})
    nonstream_case({"id": "x", "model": "m", "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi"}, "finish_reason": "stop"}], "usage": 0})
    nonstream_case({"id": "x", "model": "m", "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi"}, "finish_reason": "stop"}]})
    nonstream_case(None, body_text="[]")
    nonstream_case(None, body_text="null")
    nonstream_case(None, body_text="not json")
    nonstream_case(None, body_text="{not json}")
    nonstream_case(None, body_text="")
    nonstream_case(None, body_text='[1,]')
    nonstream_case(None, body_text='"abc"')
    nonstream_case(None, status=204, body_text="")
    for status, payload in [
        (400, {"error": {"message": "bad req", "type": "invalid_request_error", "param": None, "code": "bad"}}),
        (401, {"error": {"message": "unauthorized"}}),
        (403, {"error": {"message": "forbidden"}}),
        (404, {"error": {"message": "not found"}}),
        (409, {"error": {"message": "conflict"}}),
        (422, {"error": {"message": "unproc"}}),
        (429, {"error": {"message": "rate limit exceeded", "type": "rate_limit_error", "code": "rate_limit_exceeded"}}),
        (500, {"error": {"message": "boom"}}),
        (502, None),
        (418, {"error": {"message": "teapot"}}),
    ]:
        nonstream_case(payload, status=status, body_text="<html>bad gateway</html>" if payload is None else None,
                       headers={"Retry-After": "2"} if status == 429 else {})

    # ======================================================================
    # Review follow-up cases (P1/P2): URL, config, JSON, BOM/UTF-16, shapes,
    # SSE laziness/thread/id/retry, probe_tools, safe diagnostics.
    # ======================================================================

    # ---- URL port/bracket/whitespace/encoding rules (probe_url_ref.py)
    for url in [
        "http://[::1]: 80/v1", "http://[::1]:  /v1", "http://[::1]:+80/v1", "http://[::1]:-0/v1",
        "https://api.example.org: 443/v1", "https://api.example.org:443 /v1", "https://api.example.org:+443/v1",
        "http://[::1]:1_0/v1", "http://[::1]:08/v1", "http://[::1]:0/v1", "http://[::1]:65535/v1",
        "http://[::1]:65536/v1", "http://[::1]:-1/v1", "http://[::1]:/v1",
        "https://[::1]:80:90/v1",
        "https://::1]/v1", "http://::1]/v1", "https://[::1/v1", "https://[::1]x/v1",
        "https://[foo]/v1", "https://[127.0.0.1]/v1", "https://[v1]/v1", "https://[v1.x]/v1",
        "https://x/v1\n", "https://x/v1\n\t", "https://x/v1 ", " https://x/v1", "  https://x/v1  ",
        "https://x/v1\t/path", "https://x/v\t1", "https://x/v1\r\n", "\thttps://x/v1",
        "https://x/v1\x00", "https://x/v1\x1f", "https://x/v1? ", "https://x/v1# ",
        "https://x/v1?", "https://x/v1#", "https://x/v1?#", "https://x/v1?#x", "https://x?",
        "https://x/v1/%2e%2e/x", "https://x/v1/%2E%2E/x", "https://x/v1/.%2e/x", "https://x/v1/../v2",
        "https://x/v1/./v2", "https://x/v1/%2e/x", "https://x/v1/%2f/x", "https://x/v1/%41/x",
        "http://:@127.0.0.1/v1", "http://@127.0.0.1/v1", "http://127.0.0.1/v1@x", "http://%40@127.0.0.1/v1",
        "https://x\\v1", "https://x/v1\\v2", "http:\\\\127.0.0.1/v1", "http://127.0.0.1\\v1",
        "https://x/v1;param", "https://x/v1/", "https://x", "https://x:", "https://x:abc/v1",
        "https://x:99999/v1", "http://127.0.0.1:18789/v1 ", "http://127.0.0.1:18789/ v1",
        "http://127.0.0.1:18789/v1%20", "http://127.0.0.1:18789/v1|",
    ]:
        add("url", {"base_url": url})

    # ---- config edge cases: empty/null baseUrl alias, non-string values, env home
    for name in [
        "c_empty_base.json", "c_null_base.json", "c_int_base.json", "c_bool_base.json",
        "c_int_key.json", "c_bool_key.json", "c_list_key.json", "c_dict_key.json",
        "c_int_model.json", "c_bool_model.json", "c_list_model.json", "c_dict_model.json",
    ]:
        add("config", {"env": {"QAGENT_CONFIG": str(CONFIG_FIXTURES / name)}, "home": home})
    add("config", {"env": {"USERPROFILE": ""}, "use_env_home": True})
    add("config", {"env": {}, "use_env_home": True})
    add("config", {"env": {"HOMEPATH": "/home/x", "HOMEDRIVE": "Z:"}, "use_env_home": True})

    # ---- redaction: NaN / Infinity are rejected by clean (allow_nan=False)
    add("redact", {"env": {"LLM_API_KEY": "private-token"}, "value": {"x": float("nan")}, "previews": []})
    add("redact", {"env": {"LLM_API_KEY": "private-token"}, "value": {"x": float("inf")}, "previews": []})
    add("redact", {"env": {"LLM_API_KEY": "private-token"}, "value": {"x": float("-inf")}, "previews": []})
    add("redact", {"env": {"LLM_API_KEY": "private-token"}, "value": {"a": [float("nan")]}, "previews": []})

    # ---- SSE decoder additional cases (id/event empty, retry int, NEL/VT, CR, BOM)
    for label, raw in [
        ("id_empty_only", b"id:\n\n"),
        ("event_empty_only", b"event:\n\n"),
        ("id_empty_then_data", b"id:\n\ndata: x\n\n"),
        ("id_empty_data", b"id:\ndata: x\n\n"),
        ("id_empty_then_id", b"id:\n\nid: 1\ndata: x\n\n"),
        ("event_empty_data", b"event:\ndata: x\n\n"),
        ("id_empty_then_event", b"id:\n\nid: 1\n\n"),
        ("retry_underscore", b"retry: 1_000\n\n"),
        ("retry_huge", b"retry: 99999999999999999999\n\n"),
        ("retry_plus", b"retry: +5\n\n"),
        ("retry_minus", b"retry: -3\n\n"),
        ("retry_space", b"retry:  10 \n\n"),
        ("retry_bad_then_good", b"retry: bad\nretry: 7\n\n"),
        ("retry_good_then_bad", b"retry: 7\nretry: bad\n\n"),
        ("retry_underscore_bad", b"retry: 1__0\n\n"),
        ("retry_lead_underscore", b"retry: _10\n\n"),
        ("id_nul", b"id: a\x00b\ndata: x\n\n"),
        ("bom_line", b"\xef\xbb\xbfdata: x\n\n"),
        ("nel_in_data", b"data: a\xc2\x85b\n\n"),
        ("vt_in_data", b"data: a\xc2\x8bb\n\n"),
        ("cr_only", b"data: a\rdata: b\r\r"),
        ("three_blank", b"data: a\n\n\n\ndata: b\n\n"),
        ("utf8_truncated_two", b"data: \xe2\x82"),
        ("utf8_truncated_three", b"data: \xe2\x82\xac\xe2"),
        ("utf8_bad_continuation", b"data: a\xc3\n\n"),
    ]:
        add("sse", {"chunks_hex": sse_chunks(raw)})
    add("sse", {"chunks_hex": sse_chunks(b"data: \xe2\x82", size=1)})
    add("sse", {"chunks_hex": sse_chunks(b"retry: 1_000\n\n", size=1)})

    # ---- streaming: thread.*, lazy decoding, DONE-before-bad-bytes, id/retry, NaN
    def stream_raw(body, clock=(100000, 100000), **extra):
        inp = {"env": dict(base_env), "model": "fake", "messages": [{"role": "user", "content": "x"}],
               "tools": [], "sse_hex_chunks": sse_chunks(body), "clock_ms": list(clock)}
        inp.update(extra)
        add("stream", inp)

    def chunk_event(delta, finish=None, **extra):
        return json.dumps({"id": "c", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}], **extra}, ensure_ascii=False)

    DONE = "data: [DONE]\n\n"
    ok_chunk = chunk_event({"content": "x"}, "stop")
    stream_raw("event: thread.message\ndata: " + ok_chunk + "\n\n" + DONE, [100000])
    stream_raw("event: thread.error\ndata: " + json.dumps({"error": {"message": "boom", "type": "upstream_error", "code": "upstream_error"}}) + "\n\n" + DONE, [100000])
    stream_raw("event: error\ndata: " + json.dumps({"error": {"message": "boom", "type": "upstream_error", "code": "upstream_error"}}) + "\n\n" + DONE, [100000])
    stream_raw("event: thread.message\ndata: " + json.dumps({"error": {"message": "boom"}}) + "\n\n" + DONE, [100000])
    stream_raw("event: thread.message\ndata: {bad\n\n" + DONE, [100000])
    stream_raw(("data: " + ok_chunk + "\n\n" + DONE).encode("utf-8") + b"data: {\xff}\n\n", [100000, 100000])
    stream_raw(("data: " + ok_chunk + "\n\n").encode("utf-8") + b"data: \xff\n\n", [100000, 100000])
    stream_raw(("data: " + ok_chunk + "\n\n").encode("utf-8") + b"data: \xff", [100000, 100000])
    stream_raw(("data: " + ok_chunk + "\n\n").encode("utf-8") + b"data: {\xff}\n\n", [100000, 100000])
    stream_raw("id:\n\ndata: " + ok_chunk + "\n\n" + DONE, [100000, 100000])
    stream_raw("event:\n\ndata: " + ok_chunk + "\n\n" + DONE, [100000, 100000])
    stream_raw("id:\n\n" + "data: " + ok_chunk + "\n\n" + DONE, [100000, 100000])
    stream_raw("retry: 1_000\n\n" + "data: " + ok_chunk + "\n\n" + DONE, [100000, 100000])
    stream_raw("retry: 99999999999999999999\n\n" + "data: " + ok_chunk + "\n\n" + DONE, [100000, 100000])
    stream_raw("data: NaN\n\n" + DONE, [100000])
    stream_raw("data: " + chunk_event({"content": "a"}, "stop", x=float("nan")) + "\n\n" + DONE, [100000, 100000])
    stream_raw("data: " + json.dumps({"id": "c", "error": None, "choices": [{"index": 0, "delta": {"content": "x"}, "finish_reason": "stop"}]}) + "\n\n" + DONE, [100000, 100000])
    stream_raw(DONE, [100000])

    # ---- non-stream: malformed JSON, deep nesting, BOM/UTF-16/invalid bytes, charset
    for text in [
        "{", "[1", '{"a":1', "  ", "tru", "01", "1.", "1e", '{"a":"\n"}', '{"a":"\\u12"}',
        '{"a":"\\ud800"}', '{"a":NaN}', "[1,2}", "[1,]", '{"a":1,}', "{} x", "not json",
        "{not json}", "[1,]", '"abc', "", "null", "[]",
        json.dumps({"a": float("nan")}), json.dumps({"a": float("inf")}),
    ]:
        nonstream_case(None, body_text=text)
    nonstream_case(None, body_text="[" * 2000 + "]" * 2000)
    nonstream_case(None, body_text="[" * 3000 + "]" * 3000)
    ok_payload = {"id": "c1", "object": "chat.completion", "created": 1, "model": "m1",
                  "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi"}, "finish_reason": "stop"}]}
    ok_raw = json.dumps(ok_payload, ensure_ascii=False)
    for label, raw_bytes in [
        ("bom_utf8", b"\xef\xbb\xbf" + ok_raw.encode("utf-8")),
        ("utf16le_bom", b"\xff\xfe" + ok_raw.encode("utf-16-le")),
        ("utf16be_bom", b"\xfe\xff" + ok_raw.encode("utf-16-be")),
        ("utf32le_bom", b"\xff\xfe\x00\x00" + ok_raw.encode("utf-32-le")),
        ("utf16le_nobom", ok_raw.encode("utf-16-le")),
        ("utf16be_nobom", ok_raw.encode("utf-16-be")),
        ("utf8_double_bom", b"\xef\xbb\xbf\xef\xbb\xbf" + ok_raw.encode("utf-8")),
        ("invalid_utf8", b'{"id":"\xff"}'),
        ("invalid_utf8_mid", b'{"id":"a\xc3b"}'),
    ]:
        add("nonstream", {"env": dict(base_env), "model": "fake",
                          "messages": [{"role": "user", "content": "x"}],
                          "status": 200, "headers": {}, "body_hex": raw_bytes.hex()})
    gbk_err = json.dumps({"error": {"message": "超时 额度 rate limit", "type": "upstream_error", "code": "upstream_error"}}, ensure_ascii=False).encode("gbk")
    add("nonstream", {"env": dict(base_env), "model": "fake", "messages": [{"role": "user", "content": "x"}],
                      "status": 400, "headers": {"Content-Type": "application/json; charset=gbk"}, "body_hex": gbk_err.hex()})
    nonstream_case({"error": {"message": 123, "type": "upstream_error", "code": "upstream_error"}}, status=429,
                   headers={"Retry-After": "1..2"})
    nonstream_case(None, status=400, body_text="{")
    nonstream_case(None, status=400, body_text="[1,2]")

    # ---- non-stream shapes (non-array tool_calls / choices / non-string fields / usage)
    def call_obj(name, arguments):
        return {"id": "t1", "type": "function", "function": {"name": name, "arguments": arguments}}

    for label, tc in [
        ("dict", {"a": 1}), ("dict0", {"0": call_obj("capability_probe", "{\"token\":\"ok\"}")}),
        ("str3", "abc"), ("str1", "a"), ("str0", ""), ("int5", 5), ("int0", 0), ("true", True),
        ("false", False), ("list0", []), ("null", None), ("list_int", [5]), ("list_str", ["a"]),
        ("list_obj", [{}]), ("fn_null", [{"id": "t1", "type": "function", "function": None}]),
        ("fn_str", [{"id": "t1", "type": "function", "function": "x"}]),
        ("fn_empty", [{"id": "t1", "type": "function", "function": {}}]),
        ("fn_ok", [call_obj("capability_probe", "{\"token\":\"ok\"}")]),
    ]:
        nonstream_case(completion({"role": "assistant", "content": "hi", "tool_calls": tc}))
    for label, message in [
        ("content_int", {"role": "assistant", "content": 5}),
        ("content_bool", {"role": "assistant", "content": True}),
        ("content_list", {"role": "assistant", "content": []}),
        ("content_dict", {"role": "assistant", "content": {"a": 1}}),
        ("content_zero", {"role": "assistant", "content": 0}),
        ("reasoning_int", {"role": "assistant", "content": "hi", "reasoning_content": 5}),
        ("reasoning_list", {"role": "assistant", "content": "hi", "reasoning_content": []}),
        ("reasoning_bool", {"role": "assistant", "content": "hi", "reasoning_content": True}),
        ("id_int", {"role": "assistant", "content": None, "tool_calls": [{"id": 5, "type": "function", "function": {"name": "capability_probe", "arguments": "{\"token\":\"ok\"}"}}]}),
        ("id_bool", {"role": "assistant", "content": None, "tool_calls": [{"id": True, "type": "function", "function": {"name": "capability_probe", "arguments": "{\"token\":\"ok\"}"}}]}),
        ("arg_int", {"role": "assistant", "content": None, "tool_calls": [call_obj("capability_probe", 5)]}),
        ("arg_none", {"role": "assistant", "content": None, "tool_calls": [{"id": "t1", "type": "function", "function": {"name": "capability_probe", "arguments": None}}]}),
        ("name_int", {"role": "assistant", "content": None, "tool_calls": [call_obj(5, "{}")]}),
    ]:
        nonstream_case(completion(message))
    for label, model in [("model_int", 5), ("model_bool", True), ("model_list", []), ("model_null", None)]:
        nonstream_case(completion({"role": "assistant", "content": "hi"}, model=model))
    for label, usage in [
        ("nested_str", {"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3, "completion_tokens_details": {"reasoning_tokens": "2"}}),
        ("top_str", {"prompt_tokens": "1", "completion_tokens": 2, "total_tokens": 3}),
        ("nested_extra", {"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3, "prompt_tokens_details": {"cached_tokens": "5", "zzz": 1}}),
        ("float", {"prompt_tokens": 1.5, "completion_tokens": 2, "total_tokens": 3}),
        ("dict_usage", {"a": 1}),
        ("nan_usage", {"prompt_tokens": float("nan"), "completion_tokens": 1, "total_tokens": 2}),
        ("inf_usage", {"prompt_tokens": 1, "completion_tokens": float("inf"), "total_tokens": 2}),
    ]:
        nonstream_case(completion({"role": "assistant", "content": "hi"}, usage=usage))
    for label, choices in [
        ("int5", 5), ("int0", 0), ("true", True), ("false", False),
        ("dict0", {"0": {"index": 0, "message": {"role": "assistant", "content": "hi"}, "finish_reason": "stop"}}),
        ("dicta", {"a": 1}), ("dict_empty", {}), ("str3", "abc"), ("str0", ""), ("null", None),
    ]:
        nonstream_case({"id": "x", "model": "m", "choices": choices})
    for label, message in [("int5", 5), ("str", "x"), ("list", []), ("null", None), ("empty", {})]:
        nonstream_case({"id": "x", "model": "m", "choices": [{"index": 0, "message": message, "finish_reason": "stop"}]})

    # ---- probe_tools cases via loopback (exact request body + Python failure classes)
    def probe_case(message, label, status=200):
        body = json.dumps({"id": "c", "model": "m", "choices": [{"index": 0, "message": message, "finish_reason": "stop"}]}, ensure_ascii=False)
        add("probe", {"env": dict(base_env), "model": "m", "status": status, "headers": {}, "body_text": body})

    for label, message in [
        ("dict", {"role": "assistant", "content": "ok", "tool_calls": {"a": 1}}),
        ("dict0", {"role": "assistant", "content": None, "tool_calls": {"0": call_obj("capability_probe", "{\"token\":\"ok\"}")}}),
        ("str1", {"role": "assistant", "content": None, "tool_calls": "a"}),
        ("str3", {"role": "assistant", "content": None, "tool_calls": "abc"}),
        ("int5", {"role": "assistant", "content": None, "tool_calls": 5}),
        ("true", {"role": "assistant", "content": None, "tool_calls": True}),
        ("list0", {"role": "assistant", "content": None, "tool_calls": []}),
        ("null", {"role": "assistant", "content": None, "tool_calls": None}),
        ("list_int", {"role": "assistant", "content": None, "tool_calls": [5]}),
        ("list_none", {"role": "assistant", "content": None, "tool_calls": [None]}),
        ("list_str", {"role": "assistant", "content": None, "tool_calls": ["a"]}),
        ("fn_null", {"role": "assistant", "content": None, "tool_calls": [{"id": "t1", "function": None}]}),
        ("fn_str", {"role": "assistant", "content": None, "tool_calls": [{"id": "t1", "function": "x"}]}),
        ("fn_empty", {"role": "assistant", "content": None, "tool_calls": [{"id": "t1", "function": {}}]}),
        ("name_int", {"role": "assistant", "content": None, "tool_calls": [call_obj(5, "{\"token\":\"ok\"}")]}),
        ("args_int", {"role": "assistant", "content": None, "tool_calls": [call_obj("capability_probe", 5)]}),
        ("args_none", {"role": "assistant", "content": None, "tool_calls": [{"id": "t1", "function": {"name": "capability_probe", "arguments": None}}]}),
        ("args_badjson", {"role": "assistant", "content": None, "tool_calls": [call_obj("capability_probe", "{")]}),
        ("args_ok", {"role": "assistant", "content": None, "tool_calls": [call_obj("capability_probe", "{\"token\":\"ok\"}")]}),
        ("args_extra", {"role": "assistant", "content": None, "tool_calls": [call_obj("capability_probe", "{\"token\":\"ok\",\"x\":1}")]}),
        ("two_calls", {"role": "assistant", "content": None, "tool_calls": [call_obj("capability_probe", "{\"token\":\"ok\"}"), call_obj("capability_probe", "{\"token\":\"ok\"}")]}),
        ("other_name", {"role": "assistant", "content": None, "tool_calls": [call_obj("other", "{\"token\":\"ok\"}")]}),
        ("id_missing", {"role": "assistant", "content": None, "tool_calls": [{"function": {"name": "capability_probe", "arguments": "{\"token\":\"ok\"}"}}]}),
        ("tc_missing", {"role": "assistant", "content": "ok"}),
        ("msg_missing", None),
    ]:
        probe_case(message, label)
    add("probe", {"env": dict(base_env), "model": "m", "status": 400, "headers": {},
                  "body_text": json.dumps({"error": {"message": "bad", "type": "invalid_request_error"}})})
    return cases


# ---------------------------------------------------------------------------- runner


def run_rust(cases, rust_bin):
    payload = "".join(
        json.dumps({"id": case["id"], "op": case["op"], "input": case["input"]}, ensure_ascii=False) + "\n"
        for case in cases
    )
    completed = subprocess.run(
        [str(rust_bin)], input=payload, capture_output=True, text=True, encoding="utf-8", timeout=120
    )
    if completed.returncode != 0:
        raise SystemExit(f"llm-driver failed ({completed.returncode}): {completed.stderr[-2000:]}")
    outputs = {}
    order = []
    for line in completed.stdout.split("\n"):
        if not line.strip():
            continue
        row = json.loads(line)
        outputs[row["id"]] = row["output"]
        order.append(row["id"])
    return outputs, order


def main():
    global LOOPBACK
    parser = argparse.ArgumentParser()
    parser.add_argument("--write-golden", action="store_true")
    parser.add_argument("--rust-bin", default=str(RUST_BIN))
    args = parser.parse_args()

    # The Python reference constructs real OpenAI SDK clients; httpx parses the host's proxy
    # environment into URL patterns, and an entry such as NO_PROXY="[::1]" makes every client
    # construction raise InvalidURL before the URL under test is examined. Keep the comparison
    # deterministic and independent of the machine's network configuration.
    for name in [key for key in os.environ if key.lower() in (
        "http_proxy", "https_proxy", "all_proxy", "no_proxy",
    )]:
        del os.environ[name]

    CONFIG_FIXTURES.mkdir(parents=True, exist_ok=True)
    (CONFIG_FIXTURES / "reasonix_a.json").write_text(
        json.dumps({"apiKey": "sk-file-key-1234567890", "baseUrl": "https://file.example/v1", "model": "from-file"}),
        encoding="utf-8")
    (CONFIG_FIXTURES / "reasonix_b.json").write_text(
        json.dumps({"apiKey": "sk-file-b-1234567890", "base_url": "http://127.0.0.1:18789/v1",
                    "model": "deepseek-v4-flash-vision-exp"}), encoding="utf-8")
    (CONFIG_FIXTURES / "invalid.json").write_text("{not json", encoding="utf-8")
    (CONFIG_FIXTURES / "list.json").write_text("[]", encoding="utf-8")
    (CONFIG_FIXTURES / "unknown_only.json").write_text('{"other": 1}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_empty_base.json").write_text(
        '{"apiKey":"k","baseUrl":"","base_url":"https://alias.example/v1"}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_null_base.json").write_text(
        '{"apiKey":"k","baseUrl":null,"base_url":"https://alias.example/v1"}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_int_base.json").write_text('{"apiKey":"k","baseUrl":123}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_bool_base.json").write_text('{"apiKey":"k","baseUrl":true}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_int_key.json").write_text(
        '{"apiKey":123,"baseUrl":"https://api.example/v1"}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_bool_key.json").write_text(
        '{"apiKey":true,"baseUrl":"https://api.example/v1"}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_list_key.json").write_text(
        '{"apiKey":["k"],"baseUrl":"https://api.example/v1"}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_dict_key.json").write_text(
        '{"apiKey":{"a":1},"baseUrl":"https://api.example/v1"}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_int_model.json").write_text(
        '{"apiKey":"k","model":7,"baseUrl":"https://api.example/v1"}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_bool_model.json").write_text(
        '{"apiKey":"k","model":true,"baseUrl":"https://api.example/v1"}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_list_model.json").write_text(
        '{"apiKey":"k","model":["m"],"baseUrl":"https://api.example/v1"}', encoding="utf-8")
    (CONFIG_FIXTURES / "c_dict_model.json").write_text(
        '{"apiKey":"k","model":{"a":1},"baseUrl":"https://api.example/v1"}', encoding="utf-8")

    LOOPBACK = Loopback()
    cases = build_cases()
    rust_outputs, rust_order = run_rust(cases, args.rust_bin)
    golden_rows = []
    mismatches = 0
    for case in cases:
        if os.environ.get("DIFF_TRACE"):
            print(f"TRACE {case['id']}", file=sys.stderr, flush=True)
        python_output = PY_OPS[case["op"]](case["input"])
        rust_output = rust_outputs.get(case["id"])
        if rust_output is None:
            mismatches += 1
            print(f"MISSING rust output: {case['id']}")
        elif canonical(rust_output) != canonical(python_output):
            mismatches += 1
            print(f"MISMATCH {case['id']}:")
            print(f"  py: {canonical(python_output)}")
            print(f"  rs: {canonical(rust_output)}")
        golden_rows.append({"id": case["id"], "op": case["op"], "input": case["input"], "output": python_output})
    LOOPBACK.server.shutdown()
    if mismatches:
        print(f"differential FAILED: {len(cases) - mismatches}/{len(cases)} matched, {mismatches} mismatches")
        return 1
    GOLDEN.parent.mkdir(parents=True, exist_ok=True)
    # Golden rows keep the INPUT's insertion order (request bodies and `encoded` depend on
    # it); outputs are compared through `canonical()` by golden.rs.
    GOLDEN.write_text(
        "".join(json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n" for row in golden_rows),
        encoding="utf-8",
    )
    print(f"differential OK: {len(cases)}/{len(cases)} matched; golden {GOLDEN.name} = {GOLDEN.stat().st_size} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
