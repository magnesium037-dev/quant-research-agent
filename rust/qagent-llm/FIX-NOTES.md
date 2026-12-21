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
