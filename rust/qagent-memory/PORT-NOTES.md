# `src/qagent/memory.py` → `rust/qagent-memory` — direct pure-Rust port

Status: **direct port complete and verified by differential/golden tests; NOT a rust-anything
bridged unit and no unit `gate` is claimed** (ADR-007). The original Python is untouched; no
PyO3; `rust/store`, `rust/qagent-core` and the other agents' crates were read but not
modified; no commits/pushes were made; `rust/MAP.md` was not edited by this task.

## Why this is a direct port

`memory.py` has no pandas/numpy dependency, but it is a stateful module over duck-typed
`store.get_run` / `store.home` with exact Python dict insertion order, `len(str)` character
budgets (not UTF-8 bytes), Python `json.dumps` spacing/escaping/float repr, arbitrary-precision
`int` text, `str()`/truthiness, and exception texts. Per ADR-007 the rules are rewritten on
Rust data structures (`serde_json::Value` with `preserve_order` + `arbitrary_precision`) and
verified against the original Python by golden vectors + a live differential harness, without
accepting known differences.

## Files

- `Cargo.toml`, `.gitignore`, `Cargo.lock` — standalone workspace; deps: `serde_json 1.0.157`
  (`preserve_order`, `arbitrary_precision`), `chrono 0.4` (`clock`, `std`), `store` (path
  `../store`, optional, enabled by default feature `store-adapter`).
- `src/lib.rs` — module exports, underscore aliases (`_valid_state`, `_turn`, `_excerpt`,
  `_excerpt_turn`, `_snapshot`, `_atomic_write`, `_json`), constants.
- `src/error.rs` — `MemoryError { class, message }`; `Display = "Class: message"`;
  `class_name()/message()`; `is_missing_record()` for the three classes caught around
  `store.get_run` in `prepare_memory` (`ValueError`, `KeyError`, `AttributeError`).
- `src/pyjson.rs` — Python-compatible JSON text: `dumps` (default `", "` / `": "` spacing,
  `ensure_ascii=False`, `allow_nan=False`), `dumps_indent(…, 2)` for `render_memory`/export,
  `dumps_compact` for the differential harness, `format_python_float` (CPython `repr(float)`).
  Integers are emitted from their raw decimal token (unbounded `int`); float tokens are
  parsed to `f64`; non-finite float tokens raise `ValueError: Out of range float values are
  not JSON compliant: inf|-inf|nan` like CPython.
- `src/pyvalue.rs` — Python semantics: truthiness, `str()`/`repr()`, `repr(str)` quoting,
  `type(value).__name__`, `str.strip()` whitespace (Unicode + U+001C..U+001F), `==` for
  mixed int/float/bool, hashability, arbitrary-precision integer text and `existing + len`
  for `compacted_turns`.
- `src/memory.rs` — the module port: constants, `STATE_PROPERTIES`/`STATE_KEYS`/`STATE_LABELS`,
  `utc_now_iso`/`isoformat_utc`, `empty_memory`, `valid_state`, `turn`, `excerpt`,
  `excerpt_turn`, `snapshot`, `prepare_memory`, `compact_input`, `apply_summary`,
  `fallback_summary`, `finalize_memory`, `render_memory`, `Redaction`/`clean`/
  `redact_serialized`, `atomic_write`/`atomic_write_with`, `ExportPaths`,
  `export_memory`/`export_memory_with`.
- `src/backend.rs` — `RunStore` / `ExportStore` traits (`get_run(&Value)`, `home()`), blanket
  impls for `&mut S`, and the `store-adapter` impl for `rust/store::Store` (maps
  `StoreError` → `MemoryError`; missing run stays `ValueError: 运行不存在`).
- `src/harness.rs`, `src/bin/memory-driver.rs` — fixture runner used by golden and
  differential; export cases use the real `rust/store::Store` in a temp directory.
- `tests/memory_test.rs` — 20 Rust tests: the 17 `tests/test_memory.py` scenarios plus real
  store lineage and helper probes.
- `tests/fixtures/cases.json` (+ `tests/make_fixtures.py`) — 162 static cases; large synthetic
  strings use the shared `{"$repeat": [str, n]}` / `{"$concat": [...]}` shorthand.
- `tests/golden/expected.jsonl` — 162 lines, 631,933 bytes, produced by the original Python
  (`differential.py --write-golden`), sha256
  `bd0ea4911242bd341001decfcecdb1f5033b85b0cb3b6cc43d77fd57bee147f3`.
- `tests/golden.rs` — runs `memory-driver` on the fixtures and compares bytes with golden,
  plus coverage assertions (no Python needed).
- `tests/differential.py` — live Python↔Rust differential: original `qagent.memory` with
  `PYTHONPATH=src`, patched `_now`, patched `qagent.store.uuid4`, explicit redaction env
  keys, optional failing `os.replace`, comparing every output line byte for byte (values,
  key order, emitted `.json`/`.md` bytes, error class+text, temp cleanup, store state).

## Public interface

| Python | Rust |
|---|---|
| `RECENT_BUDGET`, `SUMMARY_LIMIT`, `COMPACT_INPUT_BUDGET`, `MAX_CHAIN` | same-named `usize` consts (`12000`, `4000`, `24000`, `100`) |
| `STATE_PROPERTIES` | `STATE_PROPERTIES: [StateProperty; 6]` (`name`, `kind`, `max_length`, `max_items`, `item_max_length`) + `STATE_KEYS` |
| `empty_memory(run_id, parent_run_id=None)` | `empty_memory(run_id: &str, parent_run_id: Option<&str>, now: &str) -> Value` |
| `_valid_state(state)` | `valid_state(&Value) -> bool` (`_valid_state` alias) |
| `_turn(item)` | `turn(&Value) -> Value` |
| `_excerpt(text, limit)` | `excerpt(&str, usize) -> String` |
| `_excerpt_turn(turn, budget)` | `excerpt_turn(&Value, usize) -> Result<Value, MemoryError>` |
| `_snapshot(value)` | `snapshot(&Value) -> Result<Value, MemoryError>` |
| `prepare_memory(store, run_id, parent_run_id=None, previous=None)` | `prepare_memory(&mut S, &str, Option<&str>, Option<&Value>, now: &str) -> Result<(Value, Vec<Value>), MemoryError>` where `S: RunStore + ?Sized` |
| `compact_input(working, overflow)` | `compact_input(&Value, &[Value]) -> Result<Value, MemoryError>` |
| `apply_summary(working, overflow, text, method="model")` | `apply_summary(&mut Value, &[Value], &str, &str) -> Result<(), MemoryError>` |
| `fallback_summary(working, overflow)` | `fallback_summary(&Value, &[Value]) -> Result<String, MemoryError>` |
| `finalize_memory(working, run_id, question, report, status)` | `finalize_memory(&Value, &str, &str, &str, &str, now: &str) -> Result<Value, MemoryError>` (input not mutated) |
| `render_memory(working)` | `render_memory(&Value) -> Result<String, MemoryError>` |
| `_atomic_write(path, content)` | `atomic_write(&Path, &str) -> Result<(), MemoryError>`; `atomic_write_with(path, content, replace: FnMut(&Path, &Path) -> io::Result<()>)` for fault injection |
| `export_memory(store, run_id)` | `export_memory(&mut S, &str) -> Result<ExportPaths, MemoryError>` where `S: ExportStore + ?Sized`; `ExportPaths { json, text }` + `to_value()`; `export_memory_with(store, run_id, &Redaction, replace)` |
| `agent.clean(value)` / `encoded(value)` | `clean(&Value, &Redaction) -> Result<Value, MemoryError>`; `redact_serialized(&str, &Redaction)`; `Redaction::{none, new, from_process, from_lookup}` |
| `_json(value)` | `json_text(&Value) -> Result<String, MemoryError>` (`_json` alias) |

Time is injected as an explicit `now` string for the three functions that call `_now()`
(`empty_memory`, `prepare_memory`, `finalize_memory`); `utc_now_iso()` reproduces
`datetime.now(timezone.utc).isoformat()` (`+00:00`, six fractional digits only when
non-zero) for production callers. Redaction secrets and the atomic replace operation are
injected for exports so nothing depends on ambient env or real time.

## Store injection and `rust/store` adapter

- `RunStore::get_run(&mut self, run_id: &Value)` models the duck-typed `store.get_run(cursor)`
  call; the argument is a JSON value because a stored payload's `parent_run_id` is untyped in
  Python. `ExportStore: RunStore` adds `home() -> &Path` for `store.home`.
- `rust/store::Store` implements both when feature `store-adapter` is enabled (default):
  `Store::get_run(run_id.clone())` mapped to `MemoryError`, `home()` returns `&self.home`.
  `&mut S` also implements both traits. Missing runs from the store arrive as
  `ValueError: 运行不存在`, which `prepare_memory` catches as a missing parent record exactly
  like the original (the `KeyError`/`AttributeError` branches are covered by the test double).
- Lineage tests use a `Records` double, mirroring `tests/test_memory.py`; **export
  success/failure/retry/tamper/redaction scenarios all run against the real SQLite store**
  (no fake success path). `previous` remains a JSON value like the original (None, string,
  number, list of turns, dict).

## Python semantics preserved

- `_json`/`_json([result])` budget checks use exactly CPython's serialization: spaces after
  `,`/`:`, raw UTF-8, `\u00xx` for C0 controls, `\n`/`\t` escapes, `1.0`, `-0.0`, `1e+16`,
  full decimal digits for arbitrary-precision ints; character counts are Unicode scalar
  counts (`len(str)`), not bytes. `render_memory` and the JSON export use `indent=2` with
  Python's layout (empty containers inline, `": "`, `,\n`, trailing `\n`).
- `_excerpt`: 15-char marker; when `len(text) > limit`, `room = max(0, limit-15)`,
  head `(room+1)//2`, tail `room//2`; `limit <= 15` yields the marker alone; `len <= limit`
  returns the whole text.
- `_excerpt_turn`: copies the input object and sets `truncated=True` (existing key position
  kept, new key appended); limit shrink `max(0, int(limit * .7) - 1)`; accepts when
  `_json([result])` fits; falls back to `{"question": "", "answer": "", "truncated": true}`
  when both limits reach 0. Preserves the source turn's key order (`run_id` first for parent
  rows, `question` first for normalized turns).
- `_turn`: non-dict items become `str(item)` (`None`→`None`, `5`→`5`, list → Python repr);
  `question`/`answer`/`report` fallback rules; `run_id`/`status` only when non-null and
  truncated to 100 scalars; `truncated` uses Python truthiness (`"false"` is truthy, `0` is
  falsy).
- `_snapshot`: validation order (object → `schema_version == 1` with `1.0`/`true` accepted →
  `session_id` str → exact 6-key state/limits → `recent_turns` list → summary dict/text ≤4000
  → `compacted_turns` exact `type is int` and `>= 0`, bool/float rejected, arbitrary size
  accepted); deep-copies extra keys and key order; normalizes only `recent_turns` via `_turn`
  and `warnings` (strings, last 20; missing/non-list → `[]`).
- `prepare_memory`: truthy `parent_run_id` ignores `previous`; chain traversal checks the
  cycle before `get_run`, catches `ValueError`/`KeyError`/`AttributeError` as a missing
  record, prefers the first valid snapshot walking upward (invalid snapshots warn and keep
  walking), records each visited row's `id`/`question`/raw `report` (default `""`; explicit
  `null` stays `null`)/`status`, stops on falsy parent link, warns on more than 100 rows
  (`for … else` semantics: exactly 100 rows ending at the root does not warn), prepends older
  turns in oldest-first order, sets `session_id` from the oldest recovered row when the
  snapshot/blank session id equals the new `run_id`, overwrites `run_id`/`parent_run_id`/
  `updated_at`/`run_status`, keeps whole turns newest-first until `RECENT_BUDGET` and moves
  `turns[:index+1]` to overflow, excerpting the newest turn with the budget warning if it
  alone does not fit; warnings are deduplicated first-wins and tail-limited to 20. The
  previous branch takes all-for-≤100 / last 100 with the over-100 warning, normalized via
  `_turn`.
- `compact_input`: old summary/turns provenance, `truncated`, summary shrink loop against
  half the input budget (`limit = limit * 3 // 4`, `_excerpt`), `per_turn =
  max(120, (24000 - json(summary) - 300) // max(1, turns))`, `_excerpt_turn(_turn(turn),
  per_turn)`, then middle-turn deletion (`del turns[len//2]`) while over budget and finally
  re-excerpt with budget 1000. Empty overflow is handled.
- `apply_summary`: text must be a non-whitespace string ≤4000 (Python whitespace including
  U+001C..U+001F), method `model`/`extractive`; `compacted_turns` adds `len(overflow)`
  (int/bool/float Python addition, huge int preserved); `last_compacted_run_id` is the raw
  `overflow[-1].get("run_id")` (missing/null → `null`, numbers preserved); summary key order
  `text, method, compacted_turns, last_compacted_run_id`; mutates `working["summary"]`
  keeping its position.
- `fallback_summary`: exact header, optional `此前摘要：` excerpt at 1400, room from 4000 -
  header - parts; >20 turns selects first 10 + last 10; `limit = max(60, room // n - 40)`;
  per-turn `运行 <run_id|未留档>\n问题：…\n回答：…` with excerpts at `limit // 2`; final
  `[:4000]` character slice.
- `finalize_memory`: clone (deep copy), update `run_id`/`updated_at`/`run_status`, append the
  untruncated current turn; input remains unchanged.
- `render_memory`: exact Markdown template, labels/order, `暂无压缩摘要`/`未设置` placeholders,
  list join with `；`, empty list renders nothing after `：`, fenced `json.dumps(indent=2)`
  full state, trailing newline.
- `export_memory`: validates `run_id` with ASCII `[A-Za-z0-9_-]{1,100}` before touching the
  store; missing/null `working_memory` → `这条旧记录没有会话状态`; `_snapshot` validation (its
  error text propagates) then `clean` (JSON round-trip, env secrets in fixed order
  `LLM_API_KEY`, `FEISHU_APP_SECRET`, then greedy `sk-[A-Za-z0-9_-]{12,}`; sequential
  replacements can feed the next one); resolved `<home>/memory`; `_atomic_write` for
  `<run_id>.json` (`indent=2` + `\n`) and `<run_id>.md` (`render_memory`); returns both
  absolute paths; failed second replace leaves the first file, cleans the `.tmp`, propagates
  `OSError`, and a retry overwrites both.
- `_atomic_write`: temp `.memory-*.tmp` in the target directory, UTF-8 bytes with no newline
  translation, replace, unlink temporary on any failure/missing ignored. Windows
  `Path.resolve()` verbatim prefix (`\\?\`, `\\?\UNC\`) is stripped so returned paths match
  Python (`C:\…`).
- Exact error classes/messages: `ValueError: 会话状态格式无效，已从运行原文恢复`,
  `ValueError: 会话摘要格式无效，已从运行原文恢复`, `ValueError: 摘要须为1–4000字符`,
  `ValueError: 无效摘要方法`, `ValueError: 无效的运行 ID`, `ValueError: 这条旧记录没有会话状态`,
  `KeyError: 'id'`/`'summary'`/… and `AttributeError` texts for malformed working inputs.

## Verification numbers (2026-12-20, Windows x64, Rust 1.99.1, Python 3.12.10)

- `cargo test --offline` (`rust/qagent-memory`): **44 passed, 0 failed, 0 ignored** —
  22 lib unit tests, 2 golden tests (`tests/golden.rs`), 20 integration tests
  (`tests/memory_test.rs`; all 17 `tests/test_memory.py` scenarios + real-store lineage).
- `cargo clippy --offline --all-targets -- -D warnings`: clean (0 warnings).
- `cargo fmt -- --check`: clean.
- `tests/differential.py` (live original `qagent.memory` vs `memory-driver`):
  **162 cases, 162 Python lines / 162 Rust lines, mismatches: 0, golden_stale: 0,
  631,933 bytes identical on both sides** (outputs include emitted `.json`/`.md` files,
  error class+message, retry/tamper/cleanup state). Fixture `cases.json`: 237,314 bytes
  (sha256 `535333f45b84e3645a172842660e26652f205593fe5defe1c0a4b3293735bd13`).
  Functions: `prepare_memory` 27, `export_memory` 22, `compact_input` 9, `apply_summary` 13,
  `fallback_summary` 11, `render_memory` 8, `snapshot` 22, `turn` 12, `excerpt` 9,
  `valid_state` 12, `json` 5, `clean` 2, `finalize_memory` 5, `atomic_write` 2,
  `empty_memory` 3. Error paths: 29 cases with `ok=false` at the top level, plus 15 failing
  nested export steps across refusal/retry/tamper scenarios (the export failure cases record
  errors per step in `steps[]` and also verify cleanup/store state).
- Original `PYTHONPATH=src .venv\Scripts\python.exe -m unittest tests.test_memory -v`:
  **17 passed** (unchanged Python).
- `cargo check --offline --no-default-features --lib`: clean (memory crate without store).
- No `known-diffs`/`known-failures`, no accepted differences, no `gate`/held-out claims; no
  network is used by fixtures, golden or differential.

Reproduce from the repo root:

```powershell
$env:PATH = "F:\环境\rust\cargo\bin;$env:PATH"
cargo test --offline --manifest-path rust\qagent-memory\Cargo.toml
cargo clippy --offline --all-targets --manifest-path rust\qagent-memory\Cargo.toml -- -D warnings
cargo fmt --check --manifest-path rust\qagent-memory\Cargo.toml
.venv\Scripts\python.exe rust\qagent-memory\tests\differential.py
.venv\Scripts\python.exe rust\qagent-memory\tests\differential.py --write-golden   # regenerate golden from Python
.venv\Scripts\python.exe rust\qagent-memory\tests\make_fixtures.py                 # regenerate cases.json
$env:PYTHONPATH = "src"; .venv\Scripts\python.exe -m unittest tests.test_memory -v
```

`differential.py` needs `rust\qagent-memory\target\debug\memory-driver.exe` (built by
`cargo test` or `cargo build --bin memory-driver`); `--rust-bin <path>` overrides it. The
golden test (`cargo test`) does not need Python at all.

## Not covered / deliberate boundaries (do not claim these)

- **No rust-anything gate / MAP update / CLI wiring**: this crate is not wired into
  `rust/app` and not registered in `MAP.md` by this task (lead integrates). Original
  Python is unchanged.
- **Typed boundaries**: `run_id`, `question`, `report`, `status`, `method`, `text` are `&str`
  and `parent_run_id` is `Option<&str>`. Python's non-string `run_id`/`parent_run_id`
  truthiness/coercion forms (e.g. `parent_run_id=0`, bool, numeric ids matched by SQLite
  affinity) are not represented; a truthy non-string parent link inside a stored payload is
  still passed to `RunStore::get_run` as a `Value`. `method` non-string (Python
  `无效摘要方法`) is a compile-time type. `state`/`working`/`previous`/store rows are JSON
  `Value`s, so arbitrary extra keys and malformed shapes are handled.
- **Export IO error text**: real filesystem errors use Rust's `io::Error` text (`OSError:
  <os message>`) rather than Python's `[Errno N]`/`[WinError N]` formatting; the injected
  replace failure (`OSError: synthetic write failure`) is text-exact. `Path.resolve()`
  behavior on symlinks/junctions/short-name paths was not differentially probed beyond
  ordinary temp directories (canonicalize + verbatim-prefix strip).
- **`clean` JSON-decode errors**: redaction is applied to serialized JSON like Python; if a
  pathological env secret corrupts JSON syntax, the error class is `json.JSONDecodeError` but
  the message is `serde_json`'s, not CPython `json.decoder`'s. `clean`'s `default=str` is not
  needed because the Rust value is already JSON; Python-side NaN/Infinity literals (which
  `json.loads` accepts but JSON does not) cannot be parsed by `serde_json` — the covered
  non-finite case is the raw `1e999` float token.
- **Ambient environment**: default `export_memory` reads `LLM_API_KEY`/`FEISHU_APP_SECRET`
  from the process env like the original; fixtures/differential/export unit tests pass an
  explicit `Redaction` so runs never depend on ambient secrets.
- **Cross-crate store number boundary**: export reads/writes through `rust/store`. Its
  canonical JSON serializes integers beyond `u64`/`i64` via `f64` (pre-existing store
  behavior), so exporting `> u64` integer fields through a Rust-written DB would not match
  Python's full int digits; memory's own functions (`snapshot`, `apply_summary` count,
  `render_memory`, `compact_input`, `export` over a row already read as raw JSON) preserve
  arbitrary-precision `compacted_turns`/extra fields (golden covers `snapshot`/`apply`/
  `render` with `10**30`). The differential export fixtures stay within i64 to isolate this
  port; cross-DB interop with big ints is not separately tested here (store's own 8/8
  interop covers normal data).
- **Temp names / repr categories**: `.memory-<pid>-<counter>.tmp` is unique but not
  Python's random name (never observable in outputs; only `*.tmp` cleanup is checked).
  `repr(str)`'s non-printable test is an approximation (`is_control`/`is_whitespace`) for
  exotic Unicode categories (e.g. Cf) in `str(list)` of non-dict turn items; C0 controls,
  DEL, quotes, backslashes, and common Unicode are covered.
- **`_turn` on exotic non-dict input**: numbers/bools/null/strings/lists of JSON values are
  covered; Python objects with custom `__str__` are outside the JSON boundary. `excerpt_turn`
  on non-object/missing-key turns returns Python-looking `TypeError`/`KeyError` rather than
  Python's exact internal message (callers always pass `_turn` output).
- **Unported neighbors**: `agent.py` (`run_research`, tool loop, `update_working_state`),
  `cli.py`/TUI/Feishu and `episode_runner.py` are out of scope; only the memory module and
  the `clean` part it imports from `agent.py` are ported here.

## Wiring plan for `rust/store` / `memory` CLI / `agent`

1. **CLI `memory export RUN_ID`** (`rust/app/src/units/commands.rs`): add
   `Request::MemoryExport(String)` for `("memory", ["export", id])` (same positional rule as
   `state`), open `Store::new(home)`, call
   `qagent_memory::export_memory(&mut store, &id)`; on `Ok(paths)` return
   `paths.to_value()` (`{"json": ..., "text": ...}`) so the existing output renderer prints
   it exactly like Python; on `Err(MemoryError)` map to `StoreError` (`class`, `message`) —
   `ValueError` messages (`无效的运行 ID`, `这条旧记录没有会话状态`, snapshot format errors)
   are printed by `error_detail`/`format_error` unchanged, `OSError` prints as the class
   name like the Python `错误: OSError` path. `memory state`/`list`/`pending` stay as they
   are; `memory export` should not hold a second store connection beyond the command.
2. **Agent port** (`agent.py` → later Rust): replace memory imports with this crate:
   `empty_memory(run_id, parent, &utc_now_iso())`; `prepare_memory(&mut store, run_id,
   parent.as_deref(), previous.as_ref(), &now)` (real `Store` implements `RunStore`; note
   `&mut`); `compact_input`, `apply_summary`, `fallback_summary`, `finalize_memory`,
   `render_memory`, `export_memory`; `clean`/`encoded` become `qagent_memory::clean(value,
   &Redaction::from_process())` and `json_dumps(&clean(..))` so credential redaction has one
   implementation (the existing `rust/app` `output.rs` redaction helper can stay for CLI
   output, or be replaced by `redact_serialized`).
3. **Failure handling**: in `run_research`, an export `OSError` becomes a warning
   `导出失败，可从原记录重建` while the canonical working memory is still finished to the
   store (as in `tests/test_memory_agent.py`); warnings are later deduplicated/limited by
   `prepare_memory` and preserved verbatim by export.
4. **Model compression loop**: pass `compact_input(&working, &overflow)` as the JSON prompt
   payload; on valid `summary` text call `apply_summary(working, &overflow, text, "model")`;
   on invalid/missing/cancelled output call `fallback_summary(working, &overflow)` and
   `apply_summary(..., "extractive")` before `finalize_memory`.
