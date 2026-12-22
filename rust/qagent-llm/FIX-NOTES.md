# qagent-llm REVIEW fixes (2026-12-21)

Response to [REVIEW.md](REVIEW.md). The implementing agent was interrupted by an API quota error; the worktree was verified and finished here.

## Verified on this worktree

- `cargo test --offline`: 42 lib + 1 golden + 13 loopback + 4 TLS tests pass (60 tests).
- `cargo clippy --offline --all-targets -- -D warnings`: clean.
- `cargo fmt -- --check`: clean.
- `tests/differential.py`: **368/368 matched**; golden `expected.jsonl` 260,829 bytes. This supersedes the 114-case baseline in PORT-NOTES.

Coverage added to the differential: private CA via `SSL_CERT_FILE` and missing/invalid CA files (local TLS loopback), redirects (follow, loop to 20 hops), malformed JSON shapes and error text, UTF-16/BOM/invalid response bytes, non-array/non-string `tool_calls` and response fields, SSE id/event/retry edge cases, bad UTF-8 and `[DONE]` ordering, URL port/bracket/whitespace/percent/backslash/userinfo forms, config type edge cases, redaction of NaN/Infinity.

## Notes for the next session

- `tests/differential.py` now removes `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`/`NO_PROXY` (any case) from the process environment before building the Python reference. The host's `NO_PROXY` contained `[::1]`, which makes httpx fail every `OpenAI(...)` construction with `InvalidURL: Invalid port: ':1]'`; without this, URL cases compare an environment failure against a working Rust endpoint. This is test isolation, not a change to client behavior.
- `ToolCall` now keeps raw `Option<Value>` fields and `function_present`; `ResponseMessage` keeps `tool_calls_raw`; `AssistantMessage.content` / `reasoning_content` are raw `Value`/`Option<Value>`. `qagent-agent` and `rust/app` were updated for the new types and retested.
- Known remaining limits: real provider HTTP/2, proxy and TLS live probes were not run; only loopback HTTP/TLS fixtures. See the review for any item not covered by the 368 cases.

## REVIEW-2 round (2026-12-21, second pass)

Scope: `rust/qagent-llm` only, no commit/push. All findings below were reproduced and
re-verified against the original Python 3.12.10 + openai 2.54.0 + httpx 0.28.1 environment
over loopback/scripted transports; no real model or external network was used.

### Verified on this worktree

- `cargo test --offline`: **46 lib + 1 golden + 15 loopback + 4 TLS = 66 passed**.
- `cargo clippy --offline --all-targets -- -D warnings`: clean.
- `cargo fmt -- --check`: clean.
- `tests/differential.py` (`.venv\Scripts\python.exe`, `PYTHONPATH=src`): **532/532 matched**;
  golden `expected.jsonl` 927,192 bytes. The first 369 golden lines are byte-identical to the
  previous recording (prefix check), i.e. the original 368 cases were not altered; 164 cases
  were appended for REVIEW-2.
- New fixtures: `tests/fixtures/config/c_{bom,list,dict}_base.json`,
  `c_str_model_unicode.json`; home-source cases create temporary home dirs under `%TEMP%`.

### Fixed

- **N-P1-1 deep-nesting abort (P1).** CPython's recursion limit is stack-depth dependent; measured
  at the differential frame depth: `json.loads(bytes)` (non-stream response) parses 2995 nested
  containers and raises `RecursionError` at 2996; `json.loads(str)` (SSE event data, config file)
  parses 2997 and raises at 2998. `pyjson` now enforces `MAX_JSON_DEPTH_BYTES = 2995` /
  `MAX_JSON_DEPTH_TEXT = 2997` and returns `RecursionError` before building deeper values.
  Parsing already ran on a 16 MiB worker; the crash was in recursive `Value` drop/clone on the
  caller's stack. Added iterative `drop_deep` / `clone_deep` / `depth_within`, an iterative
  `Drop for ChatResponse`, iterative drops for SSE values, config documents, parsed error
  bodies, and a depth guard in `dumps` (`RecursionError` instead of stack overflow).
  Deep values in never-surfaced raw fields are shallow-guarded. `model_config` now propagates
  `RecursionError` (Python's `except (OSError, ValueError, TypeError)` does not catch it).
  Differential cases: non-stream objects 1700/2000/2990/2995/2996/2997/3000, valid choices +
  deep extra 1705/2000/2990, mixed `[{"a":` 1700/2000, stream 1700/2000/2990/2997/2998/3000,
  config 1705/2000/2990/2997/3050; all match Python. `llm-driver` (1 MiB main stack) no longer
  aborts.
- **N-P2-1 streaming `tool_calls[].index` keys.** `ToolIndex` (`None`/`Int`/`Bool`/`Float`/`Str`)
  plus whole-list Pydantic validation: when every part validates, indexes are coerced
  (`"0"`→0, `"01"`→1, `true`→1, `1.0`→1, `" 1 "`→1, `"1_0"`→10, big ints stay ints); when any
  part fails (missing index, `id:5`, `type:5`, `function:"x"`, non-int index…) the whole list
  falls back to loose raw keys, with Python dict equality (`True==1==1.0`, strings distinct,
  `NaN` merges because CPython's JSON decoder returns one cached NaN object, unhashable
  list/dict index → `TypeError`). 26 streaming differential cases incl. cross-chunk merging.
- **N-P2-2 unicode error texts.** UTF-8 now reports `bytes in position S-E` when 1–2 valid
  continuation bytes were consumed (and single `byte 0xNN` for lead-only); UTF-16/32 report the
  endian-specific codec name (`utf-16-le/be`, `utf-32-le/be`) with real byte positions including
  BOM offsets and exact `truncated data` ranges. `json.loads(bytes)` uses `errors="surrogatepass"`,
  so lone/paired surrogates parse on to the JSON decoder (lone surrogates become U+FFFD, the
  documented Rust-string deviation) while truncation/out-of-range still raise
  `UnicodeDecodeError`. 14 SSE + 17 non-stream differential cases.
- **N-P2-5 usage coercion.** `usage_dump` now implements Pydantic validation of the whole
  `CompletionUsage` (required int fields; bool→0/1, integral finite floats, strings with
  optional sign/single underscores/`.0+` fraction, `"1.0"`/`" 2 "`/`"1_0"`→int; `"١٢"`,
  `"1.5"`, `"1__0"`, NaN/inf fail) and the SDK's loose fallback (top-level raw, detail objects
  still validated independently, extras raw). 23 non-stream + 4 stream cases.
- **N-P2-6 `retry:` Unicode.** `parse_python_int` now matches Python `int()`: `str.strip()`
  Unicode whitespace (not U+001C..1F), Unicode Nd digits, signs, single underscores between
  digits; `python_isdigit` (CPython `str.isdigit` range table) added for `Retry-After`.
  10 SSE + 10 stream cases (`١٢`, `１２`, `٥`, `٠`, `१२`, `\u00a05`, `5\u00a0`, `5\u3000`,
  `\u30005`, `1_0`).
- **N-P2-3 redirects (partial).** Location headers are decoded like httpx (whole collection:
  ascii → utf-8 → latin-1), parsed with httpx URL rules, `http:/final` gets the previous host
  and the scheme's default port (request leaves the loopback server), `urljoin`-compatible
  relative/query/fragment resolution, previous fragment reattached, and redirect-URL userinfo
  is stripped before handing the URL to reqwest so it never becomes Basic auth (same-origin
  keeps Bearer, cross-origin strips Authorization). Fixes raw UTF-8 `Location: /café` →
  `GET /caf%C3%A9`, `http:/final`, userinfo→no Basic. Loopback test
  `redirect_location_edges_match_httpx` covers these plus known deviations below.
- **N-P2-10 `close()` reuse.** `OpenAiClient` tracks closed state (`AtomicBool`); `close()` makes
  later `create`/`streamed_message` raise `APIConnectionError` without sending (matching the
  closed httpx client), closing twice stays harmless. Loopback test
  `closed_client_rejects_later_calls_like_the_sdk`.
- **N-P2-7 strict IDNA hosts.** Non-ASCII hosts are validated with strict IDNA2008-like rules
  before punycode conversion: fullwidth/halfwidth, symbols (`☃`), format chars (ZWSP/BOM/soft
  hyphen), non-NFC combining marks, disallowed backslash/underscore/percent, empty or
  hyphen-edged/`--`-in-3-4 labels → `InvalidURL`; `例子.测试`, `例え.テスト`, `faß.de`, `é.com`,
  `x。y.com` still resolve to the same punycode as Python. 17 differential URL cases + config
  `baseUrl` with BOM + unit test `strict_idna_hosts_match_httpx`.
- **N-P3-1 error diagnostics.** `http_status` and `stream_api_error` now drill one more
  `error.get("error", error)` level for the pilot-safe projection (nested
  `{"error":{"error":{…},"type":…}}` → code/type/mentions match), while `str(exc)`/visible
  message stays the immediate error's. `Retry-After` uses CPython `str.isdigit()` (`²`, `¹`,
  Arabic-Indic/fullwidth digits accepted; `1..2`, `½`, `1.5`, words rejected). 7 non-stream +
  6 stream cases.
- **N-P3-2 config.** `normalize_home_path` mirrors `WindowsPath` for a home prefix (forward
  slashes → backslashes, duplicate separators and `.` components removed, trailing separators
  stripped except roots, `..` kept verbatim like pathlib, `""`/`.` → empty relative prefix).
  `baseUrl` list/dict now raises `TypeError: unhashable type` as `urlsplit` does; int/bool/float
  stay `AttributeError`. Cases: `USERPROFILE` with `\u3\.`, `homes//u5`, trailing `\\` + default
  home file; `c_list_base.json`, `c_dict_base.json`.
- Response header decoding now follows httpx's ascii → utf-8 → latin-1 fallback (needed for
  `Retry-After: 0xB2` → `²` and raw UTF-8 `Location`).

### Not fixed / known remaining (honest boundaries)

- **N-P2-3 items 2 & 5 (`%2e%2e` preserved, literal backslash path).** Redirect resolution
  produces the httpx paths, but `reqwest`/`url` normalizes `%2e%2e` → `/` and `\` → `/` before
  sending (`/v1/%2e%2e/final` → `/final`, `/v1\final` → `/v1/final`). Fixing needs a raw-path
  HTTP client (hyper/http) instead of `reqwest::Url`; documented in the loopback test, which
  asserts the current rewrite.
- **N-P2-4 `NO_PROXY` semantics.** `host:port`, CIDR and `*` still use reqwest's matcher
  (opposite of httpx `URLPattern`); not reworked. Needs an httpx-compatible proxy selector.
- **N-P2-8 TLS.** `SSL_CERT_DIR` hashed directories (`<hash>.0`) are still not loaded
  (fail-closed); `SSL_CERT_FILE=<dir>` still maps OS errors to `FileNotFoundError` instead of
  `PermissionError`.
- **N-P2-9 raw deflate (RFC 1951 without zlib header).** Still `APIConnectionError`; would need
  a custom decompressing `ByteStream` or disabling reqwest's auto-deflate.
- **N-P2-10 cancellation timing and write/pool timeouts** unchanged (known design deviation:
  Rust cancels promptly while Python waits for the next chunk; no write/pool timeout).
- **N-P3-1 `error.code`/`error.type` as list/dict**: pilot raises `TypeError: unhashable type`;
  `safe_diagnostic` keeps returning `None` (safer; documented, not emulated).
- **N-P3-3 non-string `model`**: `ChatRequest`/`StreamRequest::model` remains `String`;
  `qagent-agent` still stringifies config `model` (`7` → `"7"`). The crate itself keeps raw
  `ModelConfig.model`; wiring change belongs to `qagent-agent` (out of this scope).
- **IDNA edge**: UTS-46 vs IDNA2008 divergences beyond the review cases (e.g. final sigma `ς.com`
  becomes `σ` through the `url` crate's UTS-46) are not handled.
- **`py_repr`** (used for non-string `api_key`/messages) is still recursive; `dumps` has the
  depth guard but `clean`/report formatting of a >800-deep *provider message* value would hit
  the `RecursionError` guard rather than Python's repr recursion text.
- **Flaky pre-existing test**: `loopback_test::streaming_over_real_loopback_handles_split_utf8_and_usage`
  depends on real `SystemClock` 50 ms preview throttling; it failed once under parallel load and
  passed on all reruns. Not caused by this round's behavior changes; untouched.
- Still not exercised: real provider HTTP/2, live proxy/TLS beyond loopback fixtures, write/pool
  timeouts, deep values inside `message`/`usage` extras that Python's own `json.dumps` in the
  driver would reject.

## REVIEW-2 round 2 (2026-12-21, remaining items)

Scope: `rust/qagent-llm` only, no commit/push; `Cargo.toml` adds `flate2 = "1"` (already in
the lock via reqwest) and drops reqwest's `deflate` feature (handled manually), plus `Cargo.lock`
records only that dependency edge. Original Python/other crates/app untouched.

### Verified on this worktree

- `cargo test --offline`: **48 lib + 1 golden + 18 loopback + 5 TLS = 72 passed**, 0 failed.
- `cargo clippy --offline --all-targets -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- `tests/differential.py`: **545/545 matched**; golden `expected.jsonl` 940,951 bytes
  (SHA-256 `EDA4E139…66009`, stable across two consecutive runs); first 369 lines
  byte-identical to the previous golden (the 532-case round was not altered; 13 non-string
  `model` cases appended). Deep-config/home fixtures now use deterministic paths under
  `tests/fixtures/` (`config/deep_*.json`, `home/…`) instead of `%TEMP%` so the golden
  (which embeds inputs) is reproducible.
- `cargo check --offline` in `rust/qagent-agent` (unchanged) still compiles against the new
  public API.
- Pre-existing flaky test `loopback_test::streaming_over_real_loopback_handles_split_utf8_and_usage`
  (real `SystemClock` + 50 ms preview throttle under parallel load) now injects a fixed
  `SequenceClock`; it asserts the same 3-event sequence deterministically and passed in
  repeated full runs.

### Fixed this round

- **N-P2-4 `NO_PROXY` semantics (httpx `URLPattern`).** `ReqwestTransport` no longer relies on
  reqwest's env proxy matcher. New `ProxyConfig` (also injectable via `ClientOptions.proxy` /
  `TransportOptions.proxy`; `None` reads the environment like httpx `trust_env`) + mount table:
  `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY` (missing `://` gets `http://`), `NO_PROXY` split on
  commas with httpx's rules (`*` → no proxies at all; bare domain → `*example.com` matching
  itself and subdomains; `.example.com` → subdomains only; `host:port` keeps the port and
  matches only that port; IPv4/IPv6/localhost exact; IPv4-looking CIDR `127.0.0.0/8` becomes an
  exact `127.0.0.0` pattern and therefore does NOT bypass; `scheme://host` patterns supported),
  sorted by `URLPattern.priority` (port first, longer host, longer scheme); per-hop selection
  so redirects to another host/scheme re-evaluate proxies; env discovery mirrors Python's
  `getproxies_environment` (lowercase wins, empty lowercase removes, `REQUEST_METHOD` ignores
  uppercase `HTTP_PROXY`; registry fallback is intentionally not emulated — documented).
  Loopback test `no_proxy_matches_httpx_url_pattern_semantics` runs a local HTTP proxy against
  a closed target port and covers: proxy used by default, `host:port` bypass, other-port not
  bypassed, CIDR not bypassing, `*`, host-only, whitespace-padded list, `ALL_PROXY`,
  `HTTPS_PROXY` not used for `http://`.
- **N-P2-8 TLS.** `SSL_CERT_DIR` now loads OpenSSL hashed entries (`<8hex>.<n>`; PEM or DER,
  sorted, tolerant of unrelated/corrupt files; the root store is sanitized if any entry is
  invalid) and trusts them, matching Python `create_default_context(capath=dir)`. Unhashed,
  missing or file paths still leave built-ins disabled and fail the handshake like Python.
  `SSL_CERT_FILE=<directory>` now raises `PermissionError` at client construction (was
  `FileNotFoundError`); other read errors map to `OSError`. Loopback test
  `tls_cert_dir_hashed_entries_are_trusted_and_cert_file_dir_is_permission_error` covers a
  `2bf68920.0` hashed CA dir (create over TLS succeeds), unrelated/corrupt entries ignored,
  `SSL_CERT_FILE=<dir>` → `PermissionError`, missing `SSL_CERT_DIR` fail-closed.
- **N-P2-9 raw deflate (RFC 1951).** reqwest's `deflate` feature is disabled; the transport
  decodes `Content-Encoding: deflate` like httpx's `DeflateDecoder` (zlib first, raw deflate
  fallback) for complete responses (2xx and error bodies) and buffers deflate-encoded streams.
  `Accept-Encoding` is now sent as `gzip, deflate` (httpx default); gzip continues to be
  decoded by reqwest. Loopback test `raw_zlib_deflate_and_gzip_bodies_decode_like_httpx`
  covers raw deflate 200, zlib deflate 200, gzip 200, the `Accept-Encoding` request header,
  and a raw-deflate 429 error body (code/mentions/Retry-After).
- **N-P2-10 cancellation timing (opt-in exact mode).** New `ClientOptions.cancel_after_chunk`
  (default `false` keeps the existing prompt TUI cancel that the existing test
  `cancel_interrupts_stream_promptly_and_closes` locks in). With `true` the stream loop blocks
  for the next chunk like Python's `for chunk in stream`, checks cancellation only after a
  chunk arrives, and therefore reports `ReadTimeout` when the server stalls past the read
  timeout instead of `KeyboardInterrupt`. Loopback test `cancel_after_chunk_matches_python_timing`
  verifies both the delayed-chunk `KeyboardInterrupt` and the stalled-stream `ReadTimeout`.
  qagent-agent can opt in by setting the field; default behaviour is unchanged.
- **N-P3-3 non-string `model` request body (crate side).** `ChatRequest` / `StreamRequest` keep
  `model: String` (so existing readers such as `qagent-agent`'s `agent-driver` keep
  compiling) and gain `model_value: Option<Value>` + `with_model_value(impl Into<Value>)`;
  `to_json` emits the raw value when set. `probe_tools(client, model: impl Into<Value>)` sends
  the raw value and derives its display string. `main_loop_request`/`streamed_request` keep
  `impl Into<String>`; raw callers chain `.with_model_value(...)`. Differential cases cover
  `model: 7 / true / 1.5 / ["m"] / {"a":1}` for non-stream, stream and probe (13 cases, bodies
  byte-identical to Python).
- **N-P3-1 `code`/`type` as list/dict**: kept the infallible, safer `safe_diagnostic`
  projection (unhashable values report `None` instead of raising `TypeError` in the pilot);
  unit test `list_code_and_type_stay_safe_instead_of_pilot_typeerror` documents the deliberate
  difference. Nested-error and `Retry-After` Unicode behaviour covered by
  `nested_error_envelope_and_retry_after_unicode_match_pilot`.

### Remaining / blocked

- **N-P2-3 items 2 & 5 (`%2e%2e` preserved, literal `\` in request path) — blocked on the HTTP
  client.** Redirect resolution (endpoint.rs `resolve_redirect`) produces and keeps the httpx
  targets (`/v1/%2e%2e/final`, `/v1\final`), but `reqwest::Request` only accepts a
  `url::Url`, and the `url` crate normalizes `%2e%2e` → `..` and `\` → `/` for special
  schemes before the request is written (verified by loopback: `/v1/%2e%2e/final` → `/final`,
  `/v1\final` → `/v1/final`). Fixing needs a raw request-target client; the minimal option is
  a plain-HTTP/1.1 client over `tokio::net::TcpStream` (hyper/http or manual framing) used for
  hops whose target contains `%2e`/`%2E`/`\`, with rustls for the HTTPS case — not implemented
  in this budget. `redirect_location_edges_match_httpx` asserts the current rewrite and
  documents the deviation.
- **qagent-agent wiring for N-P3-3 (not changed, per scope):** crate-side API is ready; the
  remaining wiring is to pass the raw configured model value instead of `py_str(&config.model)`
  at `loop_.rs` (`run_research_async` currently stores `model_owned: Option<String>` and builds
  `StreamRequest`/`ChatRequest`/`probe_tools` from `&str`). Proposed interface: keep
  `AgentConfig.model: Option<String>` for display/logging; add `model_value: Option<Value>`
  sourced from `ModelConfig.model`; build requests as
  `streamed_request(display, messages, tools).with_model_value(model_value.clone())` and
  `ChatRequest::new(display, messages).with_model_value(...)`, and call
  `qagent_llm::probe_tools(client, model_value.clone())` (the qagent-agent wrapper's
  `model: &str` can stay or gain a `Value` variant). No other crate changes are needed.
- **Windows registry proxy fallback** is not emulated (`getproxies()` falls back to the
  registry only when no proxy env vars are present; Python reads it, Rust reads env only).
- **Cancellation default** remains the prompt TUI behaviour (exact Python timing is opt-in via
  `cancel_after_chunk`); write/pool timeouts still have no Rust counterpart.
- **HTTPS raw-path / deflate-compressed SSE**: raw-path fix above; deflate streams are
  buffered rather than decoded incrementally.

## REVIEW-2 round 3 (2026-12-21, raw-path redirects + Windows registry proxy)

Scope: `rust/qagent-llm` only, no commit/push, no other crate/app/Python changes. Round-2
work was already committed by the integrator (`c4738b6`); this round changes only
`Cargo.toml` (tokio `net` + `io-util` features; no new crates), `src/transport.rs`, and
`tests/loopback_test.rs`.

### Verified on this worktree

- `cargo test --offline`: **50 lib + 1 golden + 18 loopback + 5 TLS = 74 passed**, 0 failed.
- `cargo clippy --offline --all-targets -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- `tests/differential.py`: **545/545 matched**; golden `expected.jsonl` 940,951 bytes,
  SHA-256 `EDA4E139…66009` — unchanged from round 2 (no new driver-level cases needed; these
  are transport-level behaviours verified by loopback tests); first 369 golden lines still
  byte-identical.
- `cargo check --offline` in `rust/qagent-agent` (unchanged) passes; its `Cargo.lock` is not
  modified (the registry FFI links `advapi32` directly instead of adding `windows-sys` to
  `qagent-llm`, which would have drifted downstream lockfiles).

### Fixed this round

- **N-P2-3 items 2 & 5 — raw request targets (`%2e%2e`, literal backslash) for plain-HTTP
  hops.** `ReqwestTransport` now sends hops whose target contains `%2e` (any case) or `\`
  through a minimal HTTP/1.1 client: `tokio::net::TcpStream`, `Host`/`Content-Length`/
  `Connection: close`, the verbatim request target extracted from the URL string (so
  `url::Url` normalization no longer rewrites `/v1/%2e%2e/final` or `/v1\final`), then reads
  the response to EOF and parses status/headers (ascii→utf-8→latin-1 header decoding) and
  body (Content-Length, chunked, or close-delimited). Redirects keep the existing method/
  header/body rules; a raw hop that redirects back to a normal path resumes the reqwest
  client. `post`/`post_stream` consume either a reqwest response or the buffered raw response
  (raw-path streams are buffered before SSE assembly). Loopback test
  `redirect_location_edges_match_httpx` now asserts the exact request-line paths
  `/v1/%2e%2e/final` and `/v1\final` (matching Python httpx probes), plus: raw hop in a
  redirect chain (`302 → raw GET → 302 → reqwest GET → 200`), chunked raw response, 307 raw
  POST with body + same-origin Bearer preserved, and a streaming request redirected to a raw
  path.
- **Windows registry proxy fallback (no proxy env at all).** `ReqwestTransport::new` now
  mirrors `getproxies() or getproxies_registry()`: if the `*_proxy` environment dict is empty
  (not even `NO_PROXY` or an unknown scheme like `NODE_USE_ENV_PROXY`), it reads
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` `ProxyEnable`/
  `ProxyServer` via direct `advapi32` FFI and parses it like Python's
  `getproxies_registry` (`host:port`, `scheme=addr;...`, `http://`/`socks4://` prefixes, SOCKS
  filling http/https, malformed entry stops parsing). Verified against Python on this host:
  both return `http/https = http://127.0.0.1:7890`. Unit test
  `registry_proxy_parsing_matches_python_getproxies_registry` covers the parser; the registry
  read itself is not integration-tested to avoid mutating the user's proxy settings.

### Remaining / boundaries

- **HTTPS raw-path redirects** still go through reqwest (its `url` crate normalizes
  `%2e%2e`/`\`); raw-target sending is only implemented for `http` hops (loopback tests are
  plain HTTP). Extending it needs a rustls/hyper raw client with the same root configuration.
- **SOCKS proxies from the registry** (`socks4://…`) are parsed for parity but reqwest is
  built without the `socks` feature, so client construction fails with `InvalidURL` where
  Python would need `socksio`; not part of the reviewed scenarios.
- Windows registry `ProxyOverride` is intentionally not read (CPython's
  `getproxies_registry` does not expose it as `no_proxy` either).
- Raw-path responses are buffered (non-streaming incremental read) and raw-path request
  headers are written as UTF-8 (all headers used here are ASCII); HTTP/1.0/1xx/proxy
  CONNECT/auth handshakes are not handled by the minimal client.

## REVIEW-3 round (2026-12-22): P1-1 raw-path proxy, P1-2 raw-path gzip, P2-2 localhost:port

Scope: `rust/qagent-llm` only, no commit/push, no other crate/app/Python changes. Touched
`src/transport.rs`, `tests/loopback_test.rs`, `FIX-NOTES.md`.

### Verified on this worktree

- `cargo test --offline`: **51 lib + 1 golden + 20 loopback + 5 TLS = 77 passed**, 0 failed.
- `cargo clippy --offline --all-targets -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- `tests/differential.py`: **545/545 matched**; golden 940,951 bytes, SHA-256
  `EDA4E139…66009` unchanged (no driver-level cases needed; loopback covers transport).
- `cargo check --offline` in `rust/qagent-agent` still passes; its files untouched.

### Fixed

- **P1-1 raw-path hop bypassed proxy selection.** `send_following` now calls `select_proxy`
  for raw hops too:
  - `NO_PROXY`/no proxy → raw direct request (previous behaviour);
  - plain `http://` proxy → raw HTTP/1.1 forwarded to the proxy with **absolute-form**
    request target (`POST http://host:port/v1/%2e%2e/final/chat/completions HTTP/1.1`,
    `%2e%2e`/`\` preserved verbatim), `Host` of the target, and `Proxy-Authorization: Basic`
    built from percent-decoded proxy URL userinfo (httpx-parity probe:
    `POST http://127.0.0.1:9/v1/%2e%2e/final/chat/completions HTTP/1.1`,
    `host: 127.0.0.1:9`, `proxy-authorization: Basic dXNlcjpwYXNz`, origin `authorization`
    preserved);
  - non-`http://` proxy schemes (`https://`, `socks*://`) fall back to the reqwest path
    (still selects the proxy but may normalize the path; documented).
  Loopback test `raw_path_hop_uses_http_proxy_and_respects_no_proxy`: raw `%2e%2e` target on
  a closed port through a local auth proxy (absolute-form / Host / Proxy-Authorization /
  Bearer / Accept-Encoding asserted), `NO_PROXY=127.0.0.1` and `NO_PROXY=127.0.0.1:<port>`
  bypass (direct failure, proxy untouched), and `302 → /v1/%2e%2e/final` via proxy (both
  hops proxied, raw GET target preserved).
- **P1-2 raw-path responses did not decode gzip.** Added `decode_gzip`
  (`flate2::read::MultiGzDecoder`) and `decode_raw_content_encoding`: raw buffered bodies
  use the first supported `Content-Encoding` (`gzip`/`x-gzip` or `deflate`) like httpx's
  content decoders, unknown encodings pass through, decode failures map to connection
  errors. Applied in `post` (raw response and raw error body; non-2xx wire body still capped
  at 4 MiB before decoding, same as the deflate path) and in `post_stream` (buffered raw
  body is gunzipped/inflated before SSE assembly). Loopback test
  `raw_path_responses_decode_gzip_and_deflate_like_httpx`: raw-path gzip 200 → content `ok`
  with request line `/v1/%2e%2e/final/chat/completions` and `Accept-Encoding: gzip, deflate`;
  raw-path gzip 429 → `RateLimitError` with `rate_limit_exceeded` / `rate` mention /
  `Retry-After: 3`; raw-path gzip SSE → `raw-gzip-stream`; raw-path deflate regression → `hi`.
- **P2-2 (partial) `NO_PROXY=localhost:8080`.** The `localhost` special case now checks the
  raw entry string like Python: bare `localhost` stays exact, while `localhost:8080` becomes
  `*localhost` at port 8080 and matches `sub.localhost:8080` too (unit test added in
  `proxy_mount_matching_covers_no_proxy_forms`).
- Unit tests added for raw proxy parsing / Basic auth (`raw_http_proxy_endpoint_and_basic_auth`:
  base64, percent-decoded userinfo, `http://` only).

### Remaining / boundaries (REVIEW-3 items not fixed here)

- **P2-1 deep-nesting thresholds** remain fixed constants matched to the differential frame
  depth (`bytes` 2995 / `str` 2997); Python's limit follows the live call stack, so at other
  stack depths (plain scripts, `run_research`) the `RecursionError` boundary can move by a
  few levels. Adaptive/per-caller limits were not implemented; the crash (`stack overflow`
  abort) remains fixed via iterative drop/limits.
- **P2-3 `SSL_CERT_DIR` subject-hash validation** not implemented: entries are still trusted
  by filename shape (`<8hex>.<n>`). Probe finding for the fixture CA (subject
  `CN=qagent-llm-test-ca`, UTF8String): OpenSSL/Python trusts `2bf68920.0` and rejects
  `99bed9be.0`, and `2bf68920` equals the first 4 bytes (little-endian) of
  `SHA1(subject RDNSequence content without the outer SEQUENCE tag/length)`. Strict
  validation needs OpenSSL `X509_NAME_canon` string-type canonicalization (PrintableString/
  BMP/Universal/T61/IA5/UTF-8); unverified canonicalization would reject valid entries in
  real system CA directories, so it was left out rather than risk breaking `SSL_CERT_DIR`.
- **P2-2 bracketed IPv6 in `NO_PROXY`** (`[::1]`): Python httpx raises `InvalidURL` during
  client construction (`all://*[::1]`), Rust accepts and continues; this is a
  more-available deviation, not replicated (would make the real-host env fail to construct).
- **P1-3 default wiring in `qagent-agent`** (non-string model, `cancel_after_chunk`, proxy/CA
  injection) unchanged — out of this crate's scope per instructions; interface notes stay in
  the round-2 section.
- Prior boundaries unchanged: HTTPS raw-path hops still use reqwest (path normalized);
  raw-path responses are buffered and read to EOF; raw-path 1xx/HTTP/1.0 not handled;
  SOCKS proxies unsupported by reqwest build; `ProxyOverride` not read; deflate streams
  buffered.

## REVIEW-3/4 remaining P2/P3 round (2026-12-22): SSL_CERT_DIR hash, MultiDecoder, error cap

Scope: `rust/qagent-llm` only, no commit/push, no other crate/app/Python changes. Touched
`src/cert_hash.rs` (new), `src/transport.rs`, `src/lib.rs`, `Cargo.toml` (`flate2` also as a
dev-dependency for tests; same version as the normal dependency, `Cargo.lock` unchanged),
`tests/loopback_test.rs`, `tests/tls_loopback_test.rs`, `FIX-NOTES.md`, `PORT-NOTES.md`.

### Verified on this worktree

- `cargo test --offline`: **55 lib + 1 golden + 22 loopback + 5 TLS = 83 passed**, 0 failed.
- `cargo clippy --offline --all-targets -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- `tests/differential.py`: **545/545 matched**; golden 940,951 bytes, SHA-256
  `EDA4E139…66009` unchanged.
- `cargo check --offline` in `rust/qagent-agent` still passes; its files untouched.

### Fixed

- **REVIEW-3/4 P2-3 `SSL_CERT_DIR` subject-hash validation.** New `src/cert_hash.rs`
  implements OpenSSL `X509_NAME_hash` without new dependencies (own SHA-1 + DER walker):
  parse DER certificate → subject `RDNSequence` content (without outer `SEQUENCE` tag/length) →
  canonicalise each attribute value like OpenSSL `asn1_string_canon` (decode
  `UTF8String`/`PrintableString`/`IA5String`/`T61String`/`BMPString`/`UniversalString`,
  trim, collapse inner space runs, **ASCII-only** lowercase, re-encode as `UTF8String`) →
  SHA-1 → first 4 bytes little-endian as 8 hex digits. `load_hashed_cert_dir` now only trusts
  a file when its `<8hex>` prefix equals the certificate's computed subject hash; certificates
  that cannot be parsed or whose hash does not match are skipped, corrupt/unrelated files are
  ignored (PEM bundles and DER files both supported). Canonicalisation was verified against
  `openssl x509 -subject_hash` (OpenSSL 3.5.5) for 8 generated subjects (UTF8String,
  PrintableString, IA5String email, mixed case, leading/trailing/multiple spaces, non-ASCII
  `Ünïcode CA`, multiple RDNs) plus the fixture CA (`CN=qagent-llm-test-ca` → `2bf68920`,
  raw content SHA-1 `99bed9be` rejected). Unit tests `fixture_ca_hash_matches_openssl`,
  `canonicalisation_matches_openssl_vectors`, `malformed_inputs_are_rejected`,
  `sha1_and_base64_vectors`; TLS test now also asserts a valid CA copied to `deadbeef.0` is
  not trusted (handshake fails, `APIConnectionError`) while `2bf68920.0` succeeds.
- **REVIEW-4 P3-1 stacked `Content-Encoding` (httpx `MultiDecoder`).** `decode_raw_content_encoding`
  became `decode_content_encoding`: collect every recognised token (`gzip`, `deflate`,
  `identity`) in header order, skip unknown tokens, then apply decoders in **reverse** order
  (encodings are listed in application order). Applied uniformly to reqwest-path bodies
  (reqwest recursively auto-decodes single `gzip` and strips its header; deflate and
  multi-token headers reach the helper), raw-path bodies, and buffered raw streams. Loopback
  test `content_encoding_stacking_matches_httpx_multi_decoder`: raw `gzip, deflate`
  (wire = zlib(gzip)), raw `deflate, gzip` (wire = gzip(zlib)), raw `deflate, br` (unknown
  token skipped), reqwest path `gzip, deflate`, and multi-member gzip through `MultiGzDecoder`.
  Note: multi-member gzip is decoded in full by Rust, while httpx's `GZipDecoder` (one
  `zlib.decompressobj`) returns only the first member — kept per instruction and documented
  as an edge difference.
- **REVIEW-4 P3-2 raw error body cap order.** Error bodies are now fully decoded first and
  the **decoded** bytes are truncated to 4 MiB for non-2xx responses (`ERROR_BODY_CAP`), the
  same limiting unit as the reqwest gzip path; `read_response_bytes` no longer truncates raw
  wire bytes. A small gzip/deflate error body that expands past 4 MiB now decodes and surfaces
  the status exception class (`BadRequestError`) instead of `APIConnectionError`, and its
  message is exactly 4 MiB. Loopback test `error_body_is_decoded_then_capped_at_four_mib`
  covers raw path + gzip, raw path + deflate, reqwest path + deflate, reqwest path + gzip.

### Remaining / boundaries (documented in PORT-NOTES too)

- **REVIEW-4 P2-1 HTTPS raw-path** still unimplemented: `raw_hop_target` only handles plain
  `http`, so `%2e%2e`/`\` on HTTPS URLs (base URL or redirect target) are normalized by
  reqwest's `url` crate. Raw HTTP/1.1 over TLS would need rustls/hyper with the same trust
  configuration (or a raw CONNECT tunnel); endpoint construction already preserves the path
  string, only the request line differs.
- **REVIEW-4 P2-2 deep-nesting thresholds** remain fixed constants (`bytes` 2995 / `str`
  2997) matched to the differential frame depth; Python's `RecursionError` boundary follows
  the live call stack and moves by a few levels in other contexts. Stack overflow abort stays
  fixed. Explicitly listed as a known difference in PORT-NOTES.
- **REVIEW-4 P2-4 `NO_PROXY` with bracketed IPv6 (`[::1]`, `[::1]:8080`)**: Python httpx
  raises `InvalidURL` at client construction, Rust accepts and continues (more available).
  Not replicated; documented.
- **REVIEW-4 P3-3**: SOCKS proxies parsed from registry/env but reqwest is built without the
  `socks` feature (Python: `ImportError`/`ValueError` at construction vs Rust `InvalidURL`);
  `ProxyOverride` not read (same as CPython's `getproxies_registry`); registry read itself is
  parser-tested only; `REG_EXPAND_SZ` not expanded; `read_proxy_env` uses `std::env::vars()`
  (non-Unicode env values would panic; could switch to `vars_os`); default cancellation stays
  prompt (Python timing via `cancel_after_chunk`); `User-Agent`/`X-Stainless-*` absent,
  raw/reqwest header differences remain; deflate streams are buffered; raw-path responses are
  buffered to EOF; `DeflateByteStream` and raw streams do not do incremental gzip/deflate
  with `MultiDecoder` for reqwest-path streaming multi-encoding (buffered raw path does).
- **`SSL_CERT_NAME_canon` approximations**: multi-valued RDNs (one SET with several attribute
  sequences) preserve the original order rather than re-sorting; unknown string types keep
  their original bytes; T61String is treated as latin-1. Not exercised by fixture vectors.

## REVIEW-4 P2-1 round (2026-12-23): HTTPS raw-path hops with rustls

Scope: `rust/qagent-llm` only, no commit/push, no other crate/app/Python source changes.
Touched `src/transport.rs`, `tests/tls_loopback_test.rs`, `Cargo.toml`, `Cargo.lock`,
`FIX-NOTES.md`, `PORT-NOTES.md`. `qagent-agent` source is unchanged; its generated
`Cargo.lock` needs (and got, via `cargo check`) two dependency edges for `qagent-llm`'s new
direct deps `tokio-rustls` + `webpki-roots` (both packages were already in its lock at the
same versions; no version changes).

### Verified on this worktree

- `cargo test --offline`: **55 lib + 1 golden + 22 loopback + 7 TLS = 85 passed**, 0 failed.
- `cargo clippy --offline --all-targets -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- `tests/differential.py`: **545/545 matched**; golden 940,951 bytes, SHA-256
  `EDA4E139…66009` unchanged.
- `cargo check --offline` in `rust/qagent-agent` passes (only its lock gained the two edges).

### Fixed

- **REVIEW-4 P2-1 HTTPS raw-path.** `raw_hop_target` now accepts `https` as well as `http`;
  raw-path hops whose request target contains `%2e` (any case) or `\` over HTTPS are sent as a
  minimal HTTP/1.1 request over a rustls TLS stream instead of falling back to reqwest (whose
  `url` crate normalizes the request line). The TLS client is built from the same trust roots
  as the reqwest clients (`SSL_CERT_FILE` PEM bundle, hashed `SSL_CERT_DIR` with subject-hash
  validation, or webpki built-ins), verified against the URL host (DNS SNI / IP SAN), ring
  provider, HTTP/1.1, no client certs. The raw HTTP/1.1 parser, redirect chain, proxy/NO_PROXY
  selection and body decoding are shared with the HTTP raw path.
  - `TlsRoots` now stores validated DER roots shared by reqwest and rustls
    (`valid_root_der` / `build_tls_config`); the previous reqwest-only `sanitize_roots`
    workaround was replaced by validation at load time (same leniency for bad hashed-dir
    entries, same strictness for `SSL_CERT_FILE`).
  - Proxy support for raw HTTPS: plain `http://` proxies (from `HTTPS_PROXY`/`ALL_PROXY`,
    `NO_PROXY` respected) get an httpx/httpcore-style `CONNECT host:port HTTP/1.1` request
    with `Host`, `Accept: */*`, optional `Proxy-Authorization: Basic`, must answer `200`, then
    TLS is negotiated inside the tunnel and the verbatim origin-form request is written. The
    CONNECT header shape was captured from `httpx 0.28.1` (`CONNECT 127.0.0.1:9 HTTP/1.1`,
    `Host: 127.0.0.1:9`, `Accept: */*`, `Proxy-Authorization: Basic dXNlcjpwYXNz`). HTTPS
    targets through an `https://` proxy still fall back to reqwest (documented).
  - Unclean TLS EOF (peer closes TCP without `close_notify`, as the loopback TLS server does)
    is treated as end-of-response once bytes arrived, matching Python `ssl`'s default
    `suppress_ragged_eofs`; handshake/tunnel failures map to `APIConnectionError` and read
    stalls to `APITimeoutError`/`ReadTimeout` via the existing mappings.
- **Tests** in `tests/tls_loopback_test.rs` (TlsServer now records request lines and can script
  a `302 Location: /v1/%2e%2e/final` for `/v1/redirect`):
  - `tls_raw_path_preserves_percent_dot_segments_and_backslashes`: HTTPS base with `%2e%2e`
    → request line `POST /v1/%2e%2e/final/chat/completions HTTP/1.1`; HTTPS base with `\` →
    `POST /v1\final/chat/completions HTTP/1.1`; normal HTTPS hop redirecting to a raw path →
    `POST /v1/redirect/chat/completions` then raw `GET /v1/%2e%2e/final`; without the private
    CA the raw HTTPS hop fails the handshake → `APIConnectionError` (no request reaches the
    server).
  - `tls_raw_path_uses_connect_proxy_and_respects_no_proxy`: local CONNECT proxy relays to the
    TLS server; asserts the `CONNECT 127.0.0.1:<port> HTTP/1.1` line, `Host`,
    `Accept: */*`, `Proxy-Authorization: Basic dXNlcjpwYXNz`, and the raw origin request line
    inside TLS; then `NO_PROXY=127.0.0.1` goes direct (no second CONNECT) and still preserves
    the raw target.

### Remaining / boundaries

- `https://` **proxy scheme** (TLS to the proxy) with a raw-path target still uses reqwest
  (request line normalized); only plain `http://` proxies are handled for raw hops.
- Raw HTTPS is HTTP/1.1 with no ALPN (servers that only speak HTTP/2 are not usable for raw
  hops; the reqwest path is unaffected), no client certificates, no proxy `Proxy-Connection`
  header; CONNECT accepts only `200`.
- Hostname/SAN mismatch is enforced by rustls (same webpki verifier as reqwest); the loopback
  fixture only exercises the IP-SAN success path and the missing-CA failure path.
- Other previously documented boundaries unchanged (deep-nesting fixed thresholds,
  multi-member gzip vs httpx first-member, `NO_PROXY=[::1]`, SOCKS/`ProxyOverride`, prompt
  default cancellation, stacked-encoding reqwest-path streaming only single gzip/deflate).
