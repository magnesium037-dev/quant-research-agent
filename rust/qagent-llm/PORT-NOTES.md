# `src/qagent/agent.py` model core → `rust/qagent-llm` — direct pure-Rust port (ADR-007)

Status: **configuration + transport + SSE/stream assembly + redaction core ported and verified
offline by unit, loopback, and Python↔Rust differential tests. NOT wired into `run_research`
and no `gate` is claimed.** No PyO3, no `async-openai`/`openai-api-rs`/`openai` Python package,
no Python runtime needed by the crate; the original Python and other Rust crates are untouched
(only `rust/qagent-llm/` was added). No commits/pushes were made. No real model was called, no
real credential was used, and no secret is stored in the repository (all keys are synthetic
test strings).

## Real numbers (final verification)

- `cargo test --offline`: **30 lib unit tests + 1 golden test + 12 loopback integration tests
  = 43 passed, 0 failed** (plus 0 binary/doc tests). Loopback suite ~2 s wall clock.
- `python tests/differential.py`: **114/114 cases matched, 0 mismatches**; golden
  `tests/golden/expected.jsonl` = **69,342 bytes** on disk. `golden.rs` replays all 114 cases
  against `llm-driver.exe` without Python and passes.
- `cargo fmt --all` clean; `cargo clippy --offline --all-targets -- -D warnings` clean (the
  crate has one documented `#![allow(clippy::result_large_err)]` for `ModelError`, 152 bytes).
- Differential harness is offline except loopback `127.0.0.1` servers for the Python SDK side;
  Rust side is scripted/loopback only. `NO_PROXY=127.0.0.1,localhost` must be set for the
  Python differential on machines with a system proxy (the script sets it inside the patched
  env; run it with `NO_PROXY` set for the parent process's own httpx env).

## Files

- `Cargo.toml`, `Cargo.lock`, `.gitignore` — independent workspace. Deps: `reqwest 0.12.28`
  (`rustls-tls`, no native-tls, no `http2`/`system-proxy` features), `tokio 1.54.2`
  (`macros`,`rt`,`sync`,`time`), `serde`/`serde_json` (`preserve_order`, `arbitrary_precision`),
  `url 2.5`, `bytes 1`. No `eventsource-stream`; SSE is a 150-line state machine.
- `src/error.rs` — `ModelError` (Python class name + `str(exc)` + Value-error flag + internal
  status/code/type/retry-after/provider message), `visible_text()` = `str(exc)` for
  `ValueError`/`JSONDecodeError`/`UnicodeDecodeError` subclasses else class name,
  `safe_diagnostic()` = pilot `safe_model_error` projection (no provider body), custom `Debug`
  that never prints provider bodies or keys.
- `src/config.rs` — `model_config`/`resolve_client_config`, `ConfigSource`,
  `SystemConfigSource`, offline `MemoryConfigSource`; env priority, `QAGENT_CONFIG` /
  `~/.reasonix/config.json`, `apiKey`/`model`/`baseUrl`/`base_url`, aliases, defaults, `source`,
  exact `缺少模型配置: ...` / `缺少 LLM_MODEL` semantics, `AttributeError` for non-object config
  root, redacted `Debug` for `ModelConfig`/`ClientConfig`.
- `src/endpoint.rs` — CPython-`urlsplit`-compatible validation: HTTPS or literal loopback
  `127.0.0.1`/`::1` HTTP only, no embedded credentials/query/fragment, invalid/out-of-range
  port → `LLM_BASE_URL 端口无效`, other rejections → the single acceptance message; endpoint
  join = base raw path + trailing slash + `chat/completions` (matches the SDK's
  `_enforce_trailing_slash` + `_prepare_url`).
- `src/pyjson.rs` — CPython-compatible JSON writer (`ensure_ascii=False`, insertion order,
  default `", "`/`": "` or compact, `repr(float)` rules, `-0` integer → `0`), `loads` with
  `JSONDecodeError` mapping for common malformed inputs, truthiness/type names, canonical
  (sorted-key) output for driver/golden.
- `src/redact.rs` — `Redactor` + `clean`/`encoded`/`stream_preview`: full `LLM_API_KEY`/
  `FEISHU_APP_SECRET` replacement, `sk-...{12,}` for `clean`, `sk-...*` + split-credential
  holdback for previews, control-character stripping (note `\r` is removed per the original
  regex; only `\t`/`\n` survive), redacted `Debug`.
- `src/sse.rs` — byte-level `SseDecoder` matching the SDK's `SSEDecoder` (CR/LF/CRLF, comments,
  multi-line `data` joined by `\n`, dispatch only on blank line, trailing event without blank
  line dropped, `id` retention, `retry` int parse, invalid UTF-8 → `UnicodeDecodeError` text).
- `src/wire.rs` — messages and `ToolCall`/`AssistantMessage` (incl.
  `assistant_context_message()` that keeps `content: ""` and conditional `reasoning_content`),
  `ChatRequest`/`StreamRequest` with SDK on-wire key order, `ChatResponse`/`Choice`/
  `ResponseMessage` loose parsing + Python failure classes (`TypeError`/`IndexError`/
  `AttributeError`), `Chunk`/delta/tool-fragment parsing, `usage_dump` matching
  `CompletionUsage.model_dump(exclude_none=True)` field order and extras, `capability_probe_tool`.
- `src/stream.rs` — `StreamAssembler`, `ModelEvent` (`stream`/`tokens`), `EventSink`,
  `NoopSink`: content/reasoning/tool index accumulation (missing index shares the `None` key),
  immediate budgets (`模型工具请求超过预算`, `模型输出超过上下文预算`), 50 ms preview throttle via
  injected clock (two `monotonic()` calls on emit like the original), `finish_reason`
  allow-list (`模型输出未完整结束（截断或连接中断），草稿未发布`), final preview + `tokens`
  before `模型工具调用缺少 ID 或名称`, `reasoning` empty → `None`, tool order = first appearance.
- `src/runtime.rs` — `Clock` (`SystemClock` starting at 1e6 s so the first preview always
  emits, `FixedClock`, `ManualClock`, `SequenceClock`), `Sleeper` (`TokioSleeper`,
  `NoopSleeper`, `RecordingSleeper`), `CancelToken` (thread-safe `threading.Event` analogue
  with async `.cancelled()`).
- `src/transport.rs` — `HttpTransport` (`post`, `post_stream`), `ByteStream`, `HttpRequest`
  (redacted `Debug`), `ReqwestTransport` (rustls, `Policy::none()` redirects, connect + read
  idle timeouts, optional total timeout & proxy bypass, no retry), `ScriptedTransport`/
  `ScriptedReply` (offline queue, records requests, counts explicit stream closes).
- `src/client.rs` — `ModelClient` trait (`create`, `streamed_message`, `close`),
  `OpenAiClient`, `ClientOptions` (45 s connect/read-idle defaults, no total deadline,
  `min_request_interval` pilot pacing, injectable clock/sleeper/redactor), `client_from_env`,
  `client_from_config`, `client_with_transport`, `main_loop_request`, `streamed_request`.
  `streamed_message` races next-chunk against `CancelToken`; checks cancellation before each
  SSE event and after EOF; always closes the stream (guard/drop) before validation; reads
  non-2xx bodies (≤4 MiB) and maps status → SDK class; mid-stream read errors → `ReadTimeout`/
  `RemoteProtocolError` (matching httpx, visible as class names).
- `src/probe.rs` — `probe_tools` (one `capability_probe` call, `tool_choice="auto"`,
  `max_tokens=4096`, exact `模型未通过工具调用能力检查`, Python failure classes for malformed
  choices/arguments).
- `src/bin/llm-driver.rs` — offline JSONL differential driver (`config`, `url`, `redact`,
  `sse`, `stream`, `nonstream`); scripted transport only.
- `src/lib.rs` — re-exports.
- `tests/differential.py` — Python reference using the original `qagent.agent` functions and
  the installed OpenAI SDK 2.54.0 against a loopback `ThreadingHTTPServer`, plus the SDK's
  `SSEDecoder`; writes/compares the golden.
- `tests/golden/expected.jsonl` — 114 rows (input + Python output, input order preserved).
- `tests/golden.rs` — Python-free golden replay.
- `tests/loopback_test.rs` — raw `TcpListener` loopback server tests over the real
  reqwest/rustls transport (request bytes, split UTF-8 SSE, usage, 429/400/500/418 mapping,
  no retry, redirects not followed, connection refused, create timeout, stream read timeout,
  prompt cancellation, scripted stream close on success/truncation/cancel, injected
  clock/sleeper pacing, default 45 s/no-retry constants).
- `tests/fixtures/config/*.json` — synthetic config fixtures for differential (synthetic keys
  only).

## Coverage against the Python original / tests

| Original behavior | Covered by |
| --- | --- |
| `model_config`: env priority, file fallback, `QAGENT_CONFIG`, keys/aliases/defaults/source, `setdefault` redaction key | `config` unit tests + differential `config_*` (11 cases) |
| `client_from_env`: missing config text, URL rules and exact messages, `max_retries=0`, `timeout=45.0`, endpoint join | `endpoint` unit tests, URL differential (27 cases incl. `LoopbackGatewayTests` accept/reject lists ± edges) |
| `clean`/`encoded` secrets, `sk-` rules, Unicode/float/order | `redact` unit tests + differential `redact_*` (3 cases, nested values, split keys, non-ASCII keys, control chars) |
| `stream_preview` split-credential holdback, final flag, `sk-` variants, control chars | unit + differential previews |
| `probe_tools` request/validation/errors (`tests/test_agent.py:172-178`) | `probe` unit tests with FakeClient-style double |
| SSE decoder (`_streaming.py`) | differential `sse_*` (21 cases: 1/2/3-byte chunks, CRLF/CR, multiline data, comments, id/retry/NUL, EOF without blank line, invalid UTF-8) + unit tests |
| `streamed_message` chunk order/accumulation/budget/finish/usage/tool assembly/final events (`tests/test_tui.py:53-91`, `tests/test_agent.py` roundtrip) | `stream` unit tests + differential `stream_*` (10 real-SDK-vs-Rust cases over loopback/scripted: reasoning, split args, missing index, usage-only, finish length/missing, missing tool id, APIError, malformed JSON, cancel, multi-line CRLF, reasoning/assistant roundtrip, throttled previews with injected clock) |
| Non-streaming `create`, `usage.model_dump(exclude_none=True)`, message extraction, response tool calls, HTTP error class map | differential `nonstream_*` (28 cases: usage extras/details, aliases, nulls, missing fields, 200 invalid JSON/non-object, 400/401/403/404/409/422/429/500/502/418, 204) + loopback tests |
| 45 s connect/read-idle timeout, no auto retry, no redirects, cancel & close | loopback tests (`create_read_timeout`, `streaming_read_timeout`, `redirects_are_not_followed`, status/no-retry count, `cancel_interrupts...`, `scripted_stream_is_closed...`); constants test |
| `reasoning_content` round-trip, assistant `content: ""`, final answer not appended, `None` omission | `wire` unit tests, differential `stream_*` request body, `assistant_context_message` |

FakeClient protocol equivalents: `ModelClient` + `ScriptedTransport` record exact requests
(`tests` and driver); `probe` uses a fake `ModelClient`; `streamed_message` is driven by
scripted SSE bytes rather than monkey-patched SDK objects.

## Known differences / not covered (explicit)

- **Not ported (next step):** `run_research` loop, `TOOLS`/`PAPER_TOOLS`/`episode_tools` schemas
  (only `capability_probe`), message/prompt assembly, `compress_memory`, tool dispatch/caching,
  citations/reports, memory integration, `route_intent`, `validate`, store/events. No
  end-to-end research run.
- **Dependency version:** `reqwest 0.12.28` (rustls + ring) instead of the research's 0.13.5.
  The local crate cache lacks `h2`/NASM for 0.13 + aws-lc, and `qagent-data` already builds on
  0.12.28. `read_timeout` + `connect_timeout` give the same read-idle/no-total-deadline
  semantics. **HTTP/2 is disabled** (HTTP/1.1 only); `system-proxy` feature is off, so proxy
  behavior is not verified against Python `trust_env` (tests use `no_proxy`). TLS/HTTPS is
  compiled (rustls/webpki roots) but never exercised against a live TLS server.
- **Redirects:** disabled by requirement (`Policy::none()`), unlike the Python SDK's
  `follow_redirects=True`; a 3xx surfaces as `APIStatusError` (deliberate hardening, tested).
- **Malformed JSON error text:** `pyjson::loads` maps common serde failures to CPython
  `JSONDecodeError` messages/positions (every malformed-JSON case in the differential matches,
  including `not json`, `{not json}`, `[1,]`, `"abc"`, empty body, non-object `[]`/`null`);
  exotic inputs (deep escape/UTF-16 surrogate cases, non-ASCII column positions) may differ in
  wording.
- **Invalid UTF-8 messages:** common single-byte/invalid-continuation/truncated sequences match
  CPython's `UnicodeDecodeError`; exotic sequences may differ.
- **Config edge cases:** non-string config values (`{"apiKey": 123}`) are treated as absent
  (Python keeps the value and fails later); an empty `?`/`#` suffix in `LLM_BASE_URL` is
  accepted like Python but dropped from the endpoint, whereas httpx folds it into the path;
  non-empty query/fragment is rejected. `QAGENT_CONFIG` is not `~`-expanded (same as Python);
  `Path.home()` fallback uses `USERPROFILE` then `HOMEDRIVE`+`HOMEPATH` on Windows, `HOME`
  elsewhere.
- **`clean` value model:** operates on `serde_json::Value`; Python's `default=str` for
  arbitrary objects and `allow_nan=False` for non-finite floats are not reachable through
  `Value` (NaN/Infinity cannot be stored). A config-file API key is redacted only when the
  caller passes it (`ModelConfig::redactor()` / `ClientOptions.redactor`), because this port
  does not mutate `std::env` like Python's `setdefault`.
- **Malformed chunk/response shapes:** reasonable Python-compatible classes are produced for
  non-object chunks/choices/delta and missing `choices`/`message`/`function`; truthy non-array
  `tool_calls` and non-integer tool `index` are treated as empty/`None` rather than iterating
  Python objects. Not exercised by real gateways.
- **Headers:** sends only `Authorization: Bearer`, `Content-Type: application/json`, and
  `Accept: application/json` (the SDK sends `application/json` for streaming too); no
  `X-Stainless-*`/`User-Agent`/`OpenAI/Python` headers. Request bodies match the SDK
  byte-for-byte for the covered call shapes (`ChatRequest`, `StreamRequest` including
  `stream_options`, `extra_body` appended last, `response_format`/`tool_choice`/`tools` order).
- **Error body cap:** non-2xx bodies are read up to 4 MiB (streaming) / truncated to 4 MiB
  (unary); Python reads the whole body. Not visible in reports either way.
- **httpx class granularity:** non-stream transport errors map to `APITimeoutError` or
  `APIConnectionError`; mid-stream read timeout → `ReadTimeout`, other read errors →
  `RemoteProtocolError` (verified against httpx for timeout and premature close). Other httpx
  subclasses (e.g. `ReadError`, `ConnectError` details) are not distinguished.
- **`probe_tools`** is covered by unit tests only (not in the loopback differential);
  `extra_body`/pilot throttling is unit-tested for pacing (`min_request_interval`) but the
  pilot's `audited_create`/`audited_stream` wrapper and `safe_model_error` keyword list are
  replicated only as `safe_diagnostic()`; not validated against `scripts/run_episode_pilot.py`.
- **No `client.close()` connection teardown verification:** `ModelClient::close` is a no-op
  (reqwest's pool drops with the client); stream close is verified explicitly on every path.
- **`catch`/`message` payloads:** non-stream `message` fields other than `content`,
  `reasoning_content`, `tool_calls` are kept in `ResponseMessage.raw` but not typed; unknown
  fields are preserved in `ChatResponse.raw`/`Usage` extras.

## Wiring for the next step (`run_research` / CLI / TUI)

The future loop should hold `Arc<dyn ModelClient>` (production `OpenAiClient` from
`client_from_env()`; tests implement `ModelClient` like `FakeClient`) and a `Redactor`.

```rust
// Setup (equivalent of `client = client or client_from_env(); model = model or model_config()["model"]`)
let client: Arc<dyn ModelClient> = Arc::new(client_from_env()?);
let model = /* explicit model or */ model_config(&SystemConfigSource)?.model;
let redactor = model_config(&SystemConfigSource)?.redactor(); // env secrets + config-file key
let cancel = CancelToken::new(); // cancel_event analogue; UI/thread may call cancel.cancel()

// Non-streaming round:
let request = main_loop_request(&model, messages.clone(), available_tools.clone());
let response = client.create(&request).await?;
if let Some(usage) = response.usage_dump()? {
    emit("tokens", redactor.clean(&usage)?);
}
let choice = response.first_choice()?;
let message = choice.into_assistant_message(response.usage_dump()?, response.model());
emit("reasoning", message.reasoning_content.clone().unwrap_or_else(|| "本轮接口未返回推理内容。".into()));
if message.tool_calls.is_empty() {
    let answer = message.content; // completed
} else {
    if let Some(assistant) = message.assistant_context_message() { messages.push(assistant); }
    // dispatch each tool, push tool_message(&tool.id.unwrap(), &encoded_payload)
}

// Streaming round:
let sink = |event: ModelEvent| match event {
    ModelEvent::Stream { .. } => { let (kind, value) = ("stream", event.value()); emit(kind, redactor.clean(&value)?); }
    ModelEvent::Tokens { .. } => { let (kind, value) = ("tokens", event.value()); emit(kind, redactor.clean(&value)?); }
};
let request = streamed_request(&model, messages.clone(), available_tools.clone());
match client.streamed_message(&request, &sink, &cancel).await {
    Ok(message) => { /* same assistant/tool handling; reasoning_content already None when empty */ }
    Err(error) if error.is_cancelled() => { /* status cancelled; failures += "用户取消，保留已完成工作。" */ }
    Err(error) => {
        let visible = error.visible_text();
        let detail = match redactor.clean(&Value::String(visible))? { Value::String(text) => text, other => other.to_string() };
        failures.push(detail); // status partial
    }
}

// probe: probe_tools(&*client, &model).await?;  // exact "模型未通过工具调用能力检查"
// compression: ChatRequest::new(&model, prompt).with_response_format(json!({"type":"json_object"})).with_max_tokens(4096)
//              -> response.first_choice()?; require finish_reason == Some("stop") && tool_calls.is_empty();
//              -> pyjson::loads(choice.message.content.as_deref().unwrap_or(""))?
```

Tool definitions (`TOOLS`/`PAPER_TOOLS`) stay in the future agent module as `Vec<Value>` and
are passed through verbatim (`ChatRequest::with_tools` / `StreamRequest::new`); `tools: None`
omits the key, `Some(vec![])` sends `[]`. `MAX_TOOL_CALLS` (24), `MAX_CONTEXT` (160000),
`MAX_TOOL_ARGUMENTS` (16000), `DEFAULT_TIMEOUT_SECS` (45), `MAX_RETRIES` (0) are exported.
`ClientOptions` covers the pilot overrides (`connect_timeout` 10 s / `read_timeout` 180 s /
`total_timeout: None`, `min_request_interval`, `extra_body` via `StreamRequest::with_extra_body`)
without placing pilot logic in the core.

## Reproduction

```powershell
cd rust\qagent-llm
cargo fmt --all -- --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline

cd ..\..
$env:NO_PROXY = "127.0.0.1,localhost"
.venv\Scripts\python.exe rust\qagent-llm\tests\differential.py            # compare; 114/114
.venv\Scripts\python.exe rust\qagent-llm\tests\differential.py --write-golden
```

(`Cargo.lock` is cached for offline builds in this environment; the local `cargo` shim on PATH
can hang when a relay proxy is configured, so use `F:\环境\rust\cargo\bin\cargo.exe` or the
npm `cargo.cmd` shim.)

## Later review rounds (REVIEW-2/3/4) — known differences after fixes

The earlier bullets above describe the first port; later rounds added private CA / `SSL_CERT_DIR`
hashed lookup, redirects, proxy/`NO_PROXY`, raw deflate, raw-path HTTP hops, gzip/deflate and
`MultiDecoder` stacking, non-string `model_value`, bounded deep-JSON parsing, and Python-compatible
SSE/tool-index/usage/error projection. Remaining deliberate differences / boundaries:

- **HTTPS raw-path.** Raw HTTP/1.1 hops exist for both `http` and `https` targets whose path
  contains `%2e` (any case) or `\`. HTTPS raw hops use rustls with the same trust roots as the
  reqwest clients (`SSL_CERT_FILE`/hashed `SSL_CERT_DIR`/webpki built-ins), SNI/hostname
  verification, and plain-HTTP proxy CONNECT tunnels (`CONNECT host:port`, `Host`, `Accept:
  */*`, `Proxy-Authorization`, require `200`, then the verbatim origin-form request inside
  TLS); `NO_PROXY` and `HTTPS_PROXY`/`ALL_PROXY` selection apply as on the reqwest path.
  Remaining boundaries: an `https://` proxy scheme (TLS-to-proxy) with a raw-path target falls
  back to reqwest (path normalized); raw HTTPS is HTTP/1.1 only (no ALPN h2; no client
  certificates); the CONNECT tunnel requires a `200` response; raw TLS handshake/tunnel use the
  connect timeout component.
- **Deep-nesting `RecursionError` threshold is fixed, not stack-adaptive.** Rust raises
  `RecursionError` at 2996 containers for response bytes and 2998 for JSON text (SSE/config),
  matching the differential frame depth; CPython's limit follows the live call stack and can
  move a few levels in other callers. The former stack-overflow abort is fixed (iterative
  drop + depth guards); only the exact boundary/message may differ.
- **Multi-member gzip.** Rust's `MultiGzDecoder` decodes all concatenated gzip members; httpx's
  `GZipDecoder` (single zlib object) returns only the first member. Rare edge, kept in favour
  of complete decoding.
- **Stacked `Content-Encoding`.** Buffered responses (unary, raw-path streams, error bodies)
  follow httpx's `MultiDecoder` (all recognised encodings, reverse order, unknown skipped).
  Reqwest-path *streaming* responses only handle single `gzip` (reqwest) and single `deflate`
  (buffered decoder); a multi-token `Content-Encoding` on a reqwest-path stream is not decoded
  incrementally.
- **Error bodies:** after decoding, non-2xx bodies are truncated to 4 MiB (Python reads the
  whole body). Same limiting unit for raw/gzip/deflate/reqwest.
- **`NO_PROXY` with bracketed IPv6 (`[::1]`, `[::1]:8080`):** Python httpx raises `InvalidURL`
  during client construction; Rust accepts the entry and continues. Deliberately more
  available, not replicated.
- **SOCKS proxies:** parsed from the Windows registry / env for parity, but reqwest is built
  without the `socks` feature (Python fails at construction with `ImportError`/`ValueError`
  unless `socksio` is installed; Rust fails with `InvalidURL`). `ProxyOverride` is not read
  (CPython's `getproxies_registry` does not expose it either); Windows registry reading is
  parser-tested only (not integration-tested, to avoid mutating the user's proxy settings);
  `REG_EXPAND_SZ` values are not expanded.
- **Cancellation timing:** default remains prompt TUI cancellation; Python's "check only after
  the next chunk / read timeout" behaviour is available via `ClientOptions.cancel_after_chunk`.
  Write/pool timeouts still have no Rust counterpart.
- **Request headers:** no `User-Agent`/`X-Stainless-*`/`OpenAI/Python`; raw and proxy hops send
  `Connection: close`; raw-path request headers are written as UTF-8 (internal headers are
  ASCII). Semantically relevant fields (method, raw target, `Host`, `Proxy-Authorization`,
  `Authorization`, `Accept-Encoding`, `Content-Type`, `Content-Length`) match.
- **Bodies/streams:** raw-path responses are read to EOF and buffered (non-streaming raw hop,
  buffered raw SSE, raw gzip/deflate decoded before SSE); `DeflateByteStream` buffers deflate
  SSE; raw HTTP/1.0, 1xx responses, raw proxy CONNECT and raw HTTPS are not handled.
- **IDNA:** strict IDNA2008-like validation covers the reviewed hosts; UTS-46/IDNA2008 edge
  divergences (e.g. final sigma `ς.com`) can still differ; lone surrogates become U+FFFD;
  `py_repr` remains recursive (dumps has a depth guard).
- **`safe_diagnostic`:** unhashable `error.code`/`error.type` (list/dict) report `None` instead
  of raising the pilot's `TypeError` (deliberately safer). `model_value` is available on
  `ChatRequest`/`StreamRequest`; callers (e.g. `qagent-agent`) must use it to send non-string
  model values raw.
