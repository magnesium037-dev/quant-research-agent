# `src/qagent/store.py` → `rust/store` — manual pure-Rust port (design B)

Status: **manual port complete and verified by differential/golden tests; NOT a rust-anything
bridged unit and no container `gate` is claimed.** The original Python source is untouched.

## Why rust-anything `bridge` cannot take this unit (measured 2026-12-19)

Command (from repo root, crate dir deliberately empty so `bridge` can run):

```text
rust-anything bridge <repo> src/qagent/store.py -o rust/store --name store \
  --allocator rusty_alloc --end-state scaffold
```

Result (exit 1; identical with `--force`):

```text
error: every export of `src/qagent/store.py` must stay in Python: Store (class: public attribute
`connection` set by `__init__`, public attribute `home` set by `__init__`)
```

Root cause: rust-anything's Python class audit (`src/lang/python.rs`, `public_attribute_writes`,
tested by `tests/audit2_python.rs`) puts a class in "stay in Python" when a method writes a public
attribute. `src/qagent/store.py:29` writes `self.home = Path(home)` and `:31` writes
`self.connection = sqlite3.connect(...)`. With no other public export, `bridge` refuses the file;
`--force` only covers `keep`/`blocked` units and parse errors, and `--keep` has no effect here.

Probe in a temp copy of `store.py` (deleted; repo untouched) found the next layers:

1. After renaming the two attributes to `_home`/`_connection`, `bridge` still refused:
   `Store (class: record_experiment: mutates its argument result in place (assigns an element))`.
   That is a false positive: `store.py:212` rebinds `result = json.loads(_json(result))` to a new
   dict before `:227` assigns `result["holdout_previously_viewed"]`, so the caller's dict is not
   mutated (`tests/test_store.py:97`, and `tests/store_test.rs` checks it). Rewriting `:227` to
   `recorded = {**result, ...}` in the probe made `bridge` accept the class (ctor + 23 methods).
2. Even with the class bridged, a usable `record` is blocked:
   - `record --from-tests`: the Python hook wraps only `manifest.exports` (module-level functions),
     not `manifest.classes` (`from_tests.rs:285-291`). `store.py` exports only `Store`, so real test
     calls would be captured 0 times; `--explore-states` would have to use generated inputs.
   - Class exploration on the probe crate with small bounds
     (`record --messages --count 3 --explore-states 4 --explore-depth 2`) produced **11,236 class
     cases / 32 MB in a few minutes and was still running** when stopped. Every case constructed
     `Store({"$path": ".hidden"})`, sharing one DB; `list_runs` results contained runs created by
     earlier cases.
   - Returned rows contain `uuid4().hex` ids and `datetime.now` timestamps. `--pin-clock` pins
     `time`/`datetime`/`random` but **not** `uuid.uuid4` (`driver.py:332-405`, which uses
     `os.urandom`), and `diff` compares returned values exactly, so ids could never match.
   - External setup in tests (legacy table created directly, trigger installed through
     `store.connection.executescript`) is not part of a recorded call case.

The probe also confirmed a real `bridge` trap for later units: driven by a private-attribute copy
with deterministic hooks, it generated `Store` signatures and class-state cases; a Python class
whose only writes are private attributes crosses, one with public attribute writes plus in-place
argument element assignment does not.

## Alternative shipped here (design B)

A plain Rust library crate, not bridged: `Store` keeps the original's ten tables, the
`category` migration, `busy_timeout=15s`, `PRAGMA foreign_keys = ON`, rollback-journal transactions
(deferred for plain writes, `BEGIN IMMEDIATE` for `memory_approve`/`memory_reject`/
`record_experiment`), canonical JSON (`sort_keys`, compact, `ensure_ascii=False`, CPython float
repr), UTC `+00:00` timestamps with microseconds when non-zero, `date.fromisoformat(...).isoformat()`
normalization, Python truthiness, sqlite3 parameter-binding errors (`Error binding parameter N:
type 'list' is not supported`), and the original exception classes/messages
(`ValueError: 记忆不存在`, `sqlite3.IntegrityError: FOREIGN KEY constraint failed`, ...).

Public API: `Store::{new, with_hooks, connection, close}` and all 23 `Store` methods with the
original's argument order (`serde_json::Value`/`impl Into<Value>` for Python-untyped values,
`ttl_seconds: i64`). `with_hooks` injects UUID/clock sources for deterministic tests; `new` uses
`uuid4().hex` and `datetime.now(timezone.utc)`. `Store::connection()` returns the live
`rusqlite::Connection`; a closed store returns `sqlite3.ProgrammingError: Cannot operate on a
closed database.`

Files:

- `Cargo.toml`, `Cargo.lock` — `rusqlite 0.44.0` (bundled `libsqlite3-sys 0.41.0`), `serde_json
  1.0.157` (`preserve_order`), `sha2 0.10.9`, `uuid 1.29.3` (`v4`), `chrono 0.4.46`.
- `src/store.rs`, `src/pyjson.rs`, `src/pyvalue.rs`, `src/error.rs`, `src/lib.rs` — the port.
- `src/scenario.rs`, `src/bin/store-driver.rs` — deterministic scenario runner + DB dumper used by
  the golden test and the Python differential script.
- `tests/store_test.rs` — 14 Rust tests mirroring `tests/test_store.py` plus storage expectations
  from `tests/test_memory.py`, `tests/test_agent.py`, `tests/test_cli.py` and probed edge cases.
- `tests/fixtures/scenarios.json` — 11 scenarios, 235 steps (all 23 methods + `close`).
- `tests/golden/scenarios.expected.json` — byte-exact compact JSON produced by the original Python
  under deterministic ids/clock; sha256 `a0690bf8c95a7f5f9606afe0d7d225e89449013d1502df52ead6b4c036ff493f`.
- `tests/golden.rs` — 3 golden tests (no Python needed; `cargo test` checks byte equality).
- `tests/differential.py` — live Python↔Rust differential and cross-DB interop harness.

## Verification numbers (2026-12-19, Windows x64, Rust 1.99.1, MSVC BuildTools 14.44, Python 3.12.10)

- Baseline original tests `pytest tests/test_store.py tests/test_memory.py tests/test_agent.py -q`:
  **50 passed, 8 subtests passed in 1.45s**.
- `cargo test`: **25 passed, 0 failed** — 8 lib unit tests, 3 golden tests, 14 `store_test.rs`
  tests (no tests failed, none ignored).
- `cargo clippy --all-targets -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- `tests/differential.py` (original Python `Store` vs Rust `store-driver`, deterministic
  `uuid4`/clock patched on both sides):
  - 11 scenarios / 235 steps (175 ok results, 60 errors) / 11 SQLite dumps / 50 dumped rows;
  - **python==rust (steps+dumps, text-exact): 246/246** (235 results + 11 dumps);
  - full output text identical (162,135 bytes); golden matches Python: True;
  - **cross-DB / interop checks: 8/8** — Rust opens/dumps the Python-created `research.db`,
    Python opens/dumps the Rust-created `research.db`, both logical dumps are equal, and Python
    `Store` and Rust `Store` each open both databases and return equal `memory_list`/`list_runs`.
- `mismatches: 0`; no `known-diffs`/`known-failures` were created (none exist in this crate).

## Reproduce

Build/test needs the MSVC C compiler for bundled SQLite; `cargo` on PATH can resolve to a shim,
so call the real binaries:

```powershell
cmd /c "call F:\环境\Microsoft\BuildTools\VC\Auxiliary\Build\vcvars64.bat && F:\环境\rust\cargo\bin\cargo.exe test --manifest-path rust\store\Cargo.toml"
cmd /c "call F:\环境\Microsoft\BuildTools\VC\Auxiliary\Build\vcvars64.bat && F:\环境\rust\cargo\bin\cargo.exe clippy --manifest-path rust\store\Cargo.toml --all-targets -- -D warnings"
.venv\Scripts\python.exe rust\store\tests\differential.py
.venv\Scripts\python.exe rust\store\tests\differential.py --write-golden   # regenerate golden from Python
```

`differential.py` imports `qagent.store` from `src/` itself, patches `qagent.store.uuid4` and
`qagent.store.datetime` (deterministic counter / UTC clock) and never edits the original. It needs
`rust/store/target/debug/store-driver.exe` (built by the cargo commands or `cargo build --bin
store-driver`); pass `--rust-bin` to point elsewhere.

## Not covered / known limits (do not claim these)

- **No rust-anything gate**: `bridge`/`record`/`diff`/`contract`/held-out/`gate` were not run and
  cannot pass as-is; this crate is not wired into `rust/app` or `MAP.md`. Verification is the
  handwritten 235-step differential + 25 Rust tests, not generated/fuzzed coverage.
- **Value domain**: `serde_json::Value` (and so the public API) cannot hold Python `NaN`/`Infinity`,
  arbitrary-precision ints beyond `i64`/`u64`, lone surrogates or non-string dict keys. The
  original's `finish_run({"value": nan}) -> ValueError: Out of range float values are not JSON
  compliant: nan` is implemented in the JSON writer but unreachable through the Rust API; big ints
  beyond `i64` on SQLite bind map to `OverflowError: Python int too large to convert to SQLite
  INTEGER` (exact text), while JSON payloads beyond `u64` are not representable.
- **Corrupted/external data**: `json.loads` failures on tampered TEXT payloads use
  `json.JSONDecodeError` as the class but the message is `serde_json`'s, not CPython's; non-UTF-8
  TEXT/BLOB columns and BLOB values are not represented (schema never writes them). Snapshot hash
  mismatch is covered and exact.
- **Type narrowing in the Rust API**: `ttl_seconds` is `i64` (Python accepts float seconds);
  keyword arguments/defaults become explicit positional arguments; `memory_id`/`run_id`/
  `snapshot_id`/`last_run_id`/`status`/`category` accept JSON values through `impl Into<Value>` and
  reproduce the probed Python errors for `list`/`dict`/number/bool/None, but arbitrary Python
  objects cannot be passed.
- **Filesystem errors**: `OSError` wording from `mkdir`/directory failures is Rust's
  `std::io::Error` text, not Python's `[Errno N] ...` format; no scenario covers it.
- **`date.fromisoformat`**: calendar (`YYYY-MM-DD`, `YYYYMMDD`) and ISO week (`YYYY-Www[-D]`,
  `YYYYWww[D]`) forms plus probed errors are implemented against Python 3.12. Exact message
  precedence for combinations of invalid year/month/day/week was probed on representative cases,
  not exhaustively fuzzed; datetime forms are not accepted (same as `date.fromisoformat`).
- **Ordering ties**: `pairing_list` (`ORDER BY created_at`), `channel_binding_list`
  (`ORDER BY updated_at DESC`), `memory_list`/`get_run` ties rely on the same SQL as Python;
  scenarios advance the deterministic clock to avoid ties, so tie order is not explicitly asserted.
- **Concurrency**: `busy_timeout(15s)` and `BEGIN IMMEDIATE` are set, but multi-thread/multi-process
  contention, locked-DB error wording and WAL/journal behavior were not exercised. Python's
  `sqlite3` reports SQLite 3.49.1; the bundled rusqlite SQLite version differs, yet schema text,
  rows and all tested error strings matched.
- **Other modules**: `memory.py`, `agent.py`, `cli.py` are not ported here; only their storage
  expectations were folded into `store_test.rs` / scenarios (`test_agent.py` uses `FakeStore`, not
  this `Store`). `memory.export_memory`'s own redaction/atomic-write behavior is out of scope.
- **`pairing_request` overflow**: out-of-range `ttl_seconds` returns `OverflowError` with Python's
  `date value out of range` wording for datetime overflow; `timedelta` range validation wording
  for astronomically large values was not matched.

Next step (for the lead/user): decide whether to wire this crate at the `app lift` stage (or treat
it as an accepted non-gated unit). To make it a normal rust-anything unit instead, the original
`src/qagent/store.py` would need approved source edits (`_home`/`_connection` + read-only properties,
and the `record_experiment` local-dict rewrite), plus engine work for class `--from-tests` hooks
and `uuid4` pinning — see the blocker section.
