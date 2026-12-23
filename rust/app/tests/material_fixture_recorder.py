"""Offline remote-material fixture helpers imported by `scripts/record_original.py`.

Kept under `rust/app/tests/` (not `scripts/`) so `rust-anything obligations` does not
scan this recorder test harness as production error paths. The recorder adds
`<repo>/rust/app/tests` to `sys.path` at runtime and imports this module only while a
`QAGENT_APP_FIXTURE` document is loaded.

Public entry points used by `scripts/record_original.py`:
- `start_material_fixture(fixture)` -> handle or None; validates the optional `materials`
  block and starts the loopback HTTP fixture server.
- `stop_material_fixture(handle)` -> stops it (registered as an ExitStack callback).
- `run_material_worker(real_run, worker_python, fixture, command, args, kwargs)` ->
  `subprocess.run` replacement while a materials fixture is active: matches the
  `[python, "-m", "qagent.materials", location]` worker and runs it as `.venv` Python
  `-c _FAKE_MATERIAL_WORKER`, which executes the real `materials._fetch`/`_parse` against
  the loopback fixture server and keeps the worker's JSON/error/timeout semantics.
"""
import os
import re
import socketserver
import threading
import time
from pathlib import Path
from urllib.parse import urlsplit


_MATERIAL_MAX_BODY = 64 * 1024 * 1024
_MATERIAL_MAX_CHUNK = 1024 * 1024
_MATERIAL_MAX_DELAY_MS = 60000
_MATERIAL_DEFAULT_CHUNK = 65536
_MATERIAL_HEADER_NAME = re.compile(r"^[A-Za-z0-9!#$%&'*+.^_`|~-]+$")
_MATERIAL_REASONS = {
    200: "OK",
    201: "Created",
    204: "No Content",
    301: "Moved Permanently",
    302: "Found",
    303: "See Other",
    304: "Not Modified",
    307: "Temporary Redirect",
    308: "Permanent Redirect",
    400: "Bad Request",
    401: "Unauthorized",
    403: "Forbidden",
    404: "Not Found",
    405: "Method Not Allowed",
    408: "Request Timeout",
    429: "Too Many Requests",
    500: "Internal Server Error",
    502: "Bad Gateway",
    503: "Service Unavailable",
    504: "Gateway Timeout",
}


def _material_int(value, default, low, high, field):
    if value is None:
        return default
    if isinstance(value, bool) or not isinstance(value, int) or not low <= value <= high:
        raise ValueError(f"{field} must be an integer in {low}..={high}")
    return value


def _material_bool(response, field):
    value = response.get(field)
    if value is None:
        return False
    if not isinstance(value, bool):
        raise ValueError(f"{field} must be a boolean")
    return value


def _material_body(response):
    present = [
        field
        for field in ("body", "body_hex", "body_repeat")
        if response.get(field) is not None
    ]
    if len(present) > 1:
        raise ValueError("only one of body/body_hex/body_repeat may be set")
    if not present:
        return b""
    field = present[0]
    if field == "body":
        text = response["body"]
        if not isinstance(text, str):
            raise ValueError("body must be a string")
        body = text.encode("utf-8")
    elif field == "body_hex":
        text = response["body_hex"]
        if not isinstance(text, str) or len(text) % 2 or not re.fullmatch(r"[0-9a-fA-F]*", text):
            raise ValueError("body_hex must be an even-length hex string")
        body = bytes.fromhex(text)
    else:
        spec = response["body_repeat"]
        if not isinstance(spec, dict) or set(spec) - {"text", "count"}:
            raise ValueError("body_repeat must be a {text,count} object")
        text = spec.get("text")
        count = spec.get("count")
        if not isinstance(text, str) or isinstance(count, bool) or not isinstance(count, int) or count < 0:
            raise ValueError("body_repeat needs text (string) and count (non-negative integer)")
        raw = text.encode("utf-8")
        if len(raw) * count > _MATERIAL_MAX_BODY:
            raise ValueError(f"body_repeat exceeds {_MATERIAL_MAX_BODY} bytes")
        body = raw * count
    if len(body) > _MATERIAL_MAX_BODY:
        raise ValueError(f"body exceeds {_MATERIAL_MAX_BODY} bytes")
    return body


def _material_response(raw, url):
    if not isinstance(raw, dict):
        raise ValueError(f"materials.responses[{url}]: response must be an object")
    fields = {
        "status",
        "reason",
        "headers",
        "body",
        "body_hex",
        "body_repeat",
        "chunked",
        "chunk_size",
        "chunk_delay_ms",
        "omit_content_length",
        "delay_ms",
    }
    unknown = set(raw) - fields
    if unknown:
        raise ValueError(f"materials.responses[{url}]: unknown fields {sorted(unknown)}")
    status = _material_int(raw.get("status"), 200, 100, 599, f"materials.responses[{url}].status")
    reason = raw.get("reason")
    if reason is None:
        reason = _MATERIAL_REASONS.get(status, "Status")
    elif not isinstance(reason, str) or not reason or not all(0x20 <= ord(c) <= 0x7E for c in reason):
        raise ValueError(f"materials.responses[{url}].reason must be non-empty printable ASCII")
    headers = []
    raw_headers = raw.get("headers")
    if raw_headers is not None:
        if not isinstance(raw_headers, dict):
            raise ValueError(f"materials.responses[{url}].headers must be an object")
        for name, value in raw_headers.items():
            if not _MATERIAL_HEADER_NAME.match(name):
                raise ValueError(f"materials.responses[{url}]: invalid header name {name!r}")
            if not isinstance(value, str) or any(not 0x20 <= ord(c) <= 0x7E for c in value):
                raise ValueError(
                    f"materials.responses[{url}]: header {name} must be printable ASCII"
                )
            headers.append((name, value))
    lower = [name.lower() for name, _ in headers]
    if "transfer-encoding" in lower:
        raise ValueError(f"materials.responses[{url}]: use chunked instead of Transfer-Encoding")
    if "connection" in lower:
        raise ValueError(f"materials.responses[{url}]: Connection is fixed by the server")
    has_content_length = "content-length" in lower
    body = _material_body(raw)
    chunked = _material_bool(raw, "chunked")
    omit_content_length = _material_bool(raw, "omit_content_length")
    chunk_size = _material_int(
        raw.get("chunk_size"), _MATERIAL_DEFAULT_CHUNK, 1, _MATERIAL_MAX_CHUNK,
        f"materials.responses[{url}].chunk_size",
    )
    chunk_delay_ms = _material_int(
        raw.get("chunk_delay_ms"), 0, 0, _MATERIAL_MAX_DELAY_MS,
        f"materials.responses[{url}].chunk_delay_ms",
    )
    delay_ms = _material_int(
        raw.get("delay_ms"), 0, 0, _MATERIAL_MAX_DELAY_MS,
        f"materials.responses[{url}].delay_ms",
    )
    if chunked and omit_content_length:
        raise ValueError(f"materials.responses[{url}]: chunked and omit_content_length conflict")
    if chunked and has_content_length:
        raise ValueError(f"materials.responses[{url}]: chunked and Content-Length conflict")
    if omit_content_length and has_content_length:
        raise ValueError(f"materials.responses[{url}]: omit_content_length and Content-Length conflict")
    return {
        "status": status,
        "reason": reason,
        "headers": headers,
        "body": body,
        "chunked": chunked,
        "chunk_size": chunk_size,
        "chunk_delay_ms": chunk_delay_ms,
        "omit_content_length": omit_content_length,
        "delay_ms": delay_ms,
    }


def _material_route(url, port):
    parsed = urlsplit(url)
    if (
        parsed.scheme != "http"
        or not parsed.hostname
        or parsed.username is not None
        or parsed.password is not None
        or parsed.fragment
    ):
        raise ValueError(f"materials.responses[{url}]: only credential/fragment-free http:// URLs")
    try:
        url_port = parsed.port
    except ValueError as exc:
        raise ValueError(f"materials.responses[{url}]: invalid port: {exc}") from exc
    if (url_port or 80) != port:
        raise ValueError(f"materials.responses[{url}]: URL port must equal materials.port={port}")
    target = parsed.path or "/"
    if parsed.query:
        target += "?" + parsed.query
    return target


def _parse_material_fixture(raw):
    """Validate the fixture `materials` block → (port, {path[?query]: route})."""
    if not isinstance(raw, dict):
        raise ValueError("materials must be an object")
    unknown = set(raw) - {"port", "responses"}
    if unknown:
        raise ValueError(f"materials has unknown fields {sorted(unknown)}")
    port = raw.get("port")
    if isinstance(port, bool) or not isinstance(port, int) or not 1 <= port <= 65535:
        raise ValueError("materials.port must be an integer in 1..65535")
    responses = raw.get("responses")
    if not isinstance(responses, dict) or not responses:
        raise ValueError("materials.responses must be a non-empty URL→response object")
    routes = {}
    for url, response in responses.items():
        target = _material_route(url, port)
        parsed = _material_response(response, url)
        if target in routes:
            raise ValueError(f"materials.responses duplicate route: {target}")
        routes[target] = parsed
    return port, routes


def _material_not_found():
    return {
        "status": 404,
        "reason": "Not Found",
        "headers": [("Content-Type", "text/plain; charset=utf-8")],
        "body": b"fixture: no response for requested path",
        "chunked": False,
        "chunk_size": _MATERIAL_DEFAULT_CHUNK,
        "chunk_delay_ms": 0,
        "omit_content_length": False,
        "delay_ms": 0,
    }


class _MaterialRequestHandler(socketserver.BaseRequestHandler):
    """One request per connection; mirrors `material_fixture.rs`'s response writer."""

    def handle(self):
        try:
            self._handle()
        except OSError:
            pass

    def _handle(self):
        self.request.settimeout(10)
        data = b""
        while b"\r\n\r\n" not in data and len(data) < 65536:
            chunk = self.request.recv(4096)
            if not chunk:
                break
            data += chunk
        request_line = data.split(b"\r\n", 1)[0].decode("latin-1", "replace")
        parts = request_line.split(" ")
        target = parts[1] if len(parts) >= 2 else "/"
        route = self.server.routes.get(target, self.server.not_found)
        if route["delay_ms"]:
            time.sleep(route["delay_ms"] / 1000.0)
        self._write_head(route)
        body = route["body"]
        if route["chunked"]:
            size = route["chunk_size"]
            for index in range(0, len(body), size):
                piece = body[index:index + size]
                self.request.sendall(
                    ("%x\r\n" % len(piece)).encode("ascii") + piece + b"\r\n"
                )
                if route["chunk_delay_ms"]:
                    time.sleep(route["chunk_delay_ms"] / 1000.0)
            self.request.sendall(b"0\r\n\r\n")
        elif body:
            if route["chunk_delay_ms"]:
                size = route["chunk_size"]
                for index in range(0, len(body), size):
                    self.request.sendall(body[index:index + size])
                    time.sleep(route["chunk_delay_ms"] / 1000.0)
            else:
                self.request.sendall(body)

    def _write_head(self, route):
        lines = [f"HTTP/1.1 {route['status']} {route['reason']}"]
        lower = []
        for name, value in route["headers"]:
            lower.append(name.lower())
            lines.append(f"{name}: {value}")
        if route["chunked"]:
            lines.append("Transfer-Encoding: chunked")
        elif "content-length" not in lower and not route["omit_content_length"]:
            lines.append(f"Content-Length: {len(route['body'])}")
        lines.append("Connection: close")
        self.request.sendall(("\r\n".join(lines) + "\r\n\r\n").encode("latin-1"))


class _MaterialServer(socketserver.ThreadingTCPServer):
    allow_reuse_address = False
    daemon_threads = True

    def __init__(self, port, routes):
        self.routes = routes
        self.not_found = _material_not_found()
        super().__init__(("127.0.0.1", port), _MaterialRequestHandler)

    def handle_error(self, request, client_address):
        return None


class _MaterialFixture:
    """Loopback fixture server for the `materials` block (parent process side)."""

    def __init__(self, port, routes):
        deadline = time.monotonic() + 2.0
        while True:
            try:
                self.server = _MaterialServer(port, routes)
                break
            except OSError as exc:
                if time.monotonic() >= deadline:
                    raise ValueError(f"cannot listen on 127.0.0.1:{port}: {exc}") from exc
                time.sleep(0.02)
        self.port = port
        self.thread = threading.Thread(
            target=self.server.serve_forever,
            kwargs={"poll_interval": 0.05},
            name=f"material-fixture-{port}",
            daemon=True,
        )
        self.thread.start()

    def stop(self):
        server, self.server = self.server, None
        if server is not None:
            server.shutdown()
            server.server_close()
        if self.thread is not None:
            self.thread.join(timeout=2)
            self.thread = None


# Runs under the repo `.venv` Python (bs4/pypdf) and executes the real `_fetch`/`_parse`:
# identical to `materials.py`'s `__main__`, except `_addresses` maps every validated
# fixture URL to the loopback fixture listener (the URL's own host is only used for the
# `Host` header). Non-`http://` URLs and URLs on another port fail with the same
# "Document unavailable: network error" message Rust's fixture reader returns, without
# contacting any endpoint.
_FAKE_MATERIAL_WORKER = r'''
import ipaddress
import json
import os
import socket
import sys
from urllib.parse import urlsplit

from qagent import materials as m


def _addresses(url):
    parsed = urlsplit(url)
    if (parsed.scheme not in ("http", "https") or not parsed.hostname or parsed.username or
            parsed.password or any(ord(c) < 32 for c in url)):
        raise ValueError("Only public HTTP(S) URLs without credentials are allowed")
    host = parsed.hostname.encode("idna").decode("ascii")
    port = parsed.port or (443 if parsed.scheme == "https" else 80)
    fixture_port = int(os.environ["QAGENT_MATERIAL_FIXTURE_PORT"])
    if parsed.scheme != "http" or port != fixture_port:
        raise ValueError("Document unavailable: network error")
    try:
        literal = ipaddress.ip_address(host)
    except ValueError:
        literal = None
    if literal is not None and literal != ipaddress.IPv4Address("127.0.0.1"):
        raise ValueError("Document unavailable: network error")
    return parsed, host, port, (
        socket.AF_INET, socket.SOCK_STREAM, 6, "", ("127.0.0.1", fixture_port))


m._addresses = _addresses
try:
    content, mime, final_url = m._fetch(sys.argv[1])
    result = m._parse(content, mime, final_url)
except Exception as exc:
    result = {"error": str(exc) if isinstance(exc, (ValueError, TimeoutError)) else type(exc).__name__}
sys.stdout.buffer.write(json.dumps(result, ensure_ascii=False).encode("utf-8"))
'''


REPO_ROOT = Path(__file__).resolve().parents[3]


def start_material_fixture(fixture):
    """Validate/start the fixture's optional `materials` block; None when absent."""
    materials_block = fixture.get("materials")
    if materials_block is None:
        return None
    port, routes = _parse_material_fixture(materials_block)
    return _MaterialFixture(port, routes)


def stop_material_fixture(handle):
    """Stop a handle returned by `start_material_fixture` (ExitStack callback)."""
    if handle is not None:
        handle.stop()


def run_material_worker(real_run, worker_python, fixture, command, args, kwargs):
    """`subprocess.run` replacement while a materials fixture is active.

    Material-worker commands run the fake worker (real `_fetch`/`_parse` against the
    loopback fixture server); every other command passes through to `real_run`.
    """
    if (
        isinstance(command, (list, tuple))
        and len(command) >= 4
        and command[1] == "-m"
        and command[2] == "qagent.materials"
    ):
        env = dict(kwargs.get("env") or os.environ)
        source = str(REPO_ROOT / "src")
        env["PYTHONPATH"] = source + (
            os.pathsep + env["PYTHONPATH"] if env.get("PYTHONPATH") else ""
        )
        if len(command) != 4:
            raise RuntimeError("unexpected qagent.materials worker command shape")
        env["QAGENT_MATERIAL_FIXTURE_PORT"] = str(fixture.port)
        return real_run(
            [str(worker_python), "-c", _FAKE_MATERIAL_WORKER, command[3]],
            *args,
            **{**kwargs, "env": env},
        )
    return real_run(command, *args, **kwargs)
