# `src/qagent/paper.py` + `src/qagent/paper_runner.py` → `rust/qagent-paper` — direct port (ADR-007)

Status: **direct pure-Rust port complete for the declared domain, verified by a Python↔Rust
differential/golden and offline tests; the `paper` CLI branch is covered by Rust integration
tests (real `store::Store`, not in the differential); NOT wired into `rust/app`, NOT registered
in `rust/MAP.md` (lead integrates).** No PyO3, no Python runtime in the crate, no network in
default tests, original Python and other crates untouched, no commits/pushes.

## Files

- `Cargo.toml`, `Cargo.lock`, `.gitignore` — standalone workspace. Deps: `qagent-core`
  (path; calendar/frame/rank/format-date types), `qagent-data` (path; `DataClient` adapter,
  `Clock`/`PyDateTime`, `parse_py_date`), `store` (path; SQLite run history adapter),
  `jiff 0.2`, `serde_json 1` (`preserve_order`, `arbitrary_precision`), `sha2`, `regex`,
  `uuid`, `chrono`; Windows/Linux lock FFI is raw (`kernel32!LockFileEx` / `flock`) so no
  platform crate is needed.
- `src/state.rs` — `paper.py`: constants, create/status/list/trajectory/step, snapshot
  capture/digest, `_target`/`_observation`/`_account_view`/`_public`, `_execute`, `_mark`,
  stale/audit/completion/failure rows.
- `src/decimal.rs` — Python `decimal` needed by the unit: exact construction (trailing zeros
  and exponent preserved), `+`/`-`/`*`/`/` with `ROUND_HALF_EVEN` at 28 (default) and 40
  (`step_session` localcontext) digits, Python exponent rules (add aligns to min exponent,
  multiply adds exponents, division preferred exponent for exact quotients), `quantize(...,
  ROUND_DOWN)` to 1e-12, `max`/`min`, `float()` and `str()` (`to-scientific-string`).
- `src/json.rs` — insertion-ordered Python-JSON tree: parse preserving int vs float tokens
  (needed to re-hash a stored snapshot), compact/canonical(`sort_keys`)/pretty(`indent=2`,
  `ensure_ascii=False`) writers, CPython float text (`qagent_core::format_python_float`),
  Python truthiness/equality helpers, `serde_json` bridge for the store.
- `src/persist.rs` — `_folder`/`_path` resolution (symlink/`..` guards, Windows verbatim
  prefix stripped), `_locked` (in-process gate + non-blocking OS byte lock, 20 ms retry,
  5 s → `TimeoutError("Paper session is busy")`), `_save` (same-directory temp, fsync, atomic
  replace, temp cleanup), `_load` file bounds/UTF-8, `list_sessions` candidate scan.
- `src/provider.rs` — `PaperDataProvider` trait (`get_calendar`, `get_history(source,...)`),
  `DataClientProvider` (production: `DataClient::get_history` / `get_tencent_history` /
  `get_calendar`; explicit source, no fallback), `FixtureProvider` + call log for tests;
  `HistoryInput`/`HistorySource`.
- `src/runner.rs` — `paper_runner.py`: `run_session` with `RunnerBackend` (status + research
  injected; fixed prompt text, ≤150 steps, advance/stale/run-id attribution rules, error
  texts, result shape), `ScriptedBackend` for offline tests.
- `src/cli.rs` — `paper` CLI branch: `create` (SQLite run history, `creation_run_id`, failed
  creation row `{"error","start","end","history_source"}`), `list`, `status`, `step`,
  `export` (atomic `home/paper/exports/<id>.json` pretty + newline, `{path, session_id,
  exported_steps}`), `run` (exit 1 for partial/failed); `agent.clean` redaction
  (env `LLM_API_KEY`/`FEISHU_APP_SECRET`, `sk-…` ≥12); `RunLedger` + `StoreLedger` adapter;
  minimal parser for the six paper commands.
- `src/bin/paper-driver.rs` — offline differential/golden driver (14 scenarios, 147 lines).
- `tests/make_fixtures.py`, `tests/fixtures/scenarios.json` — synthetic calendars + 14
  scenario definitions (`core_flow`, `visibility`, `gap_partial_fill`, `sell_before_buy`,
  `short_week_negative`, `hold_reject_completion`, `validation`, `failed_step`,
  `stale_observation`, `audit_context`, `invalid`, `create_errors`, `provider_akshare`,
  `runner`).
- `tests/differential.py` — Python replay (`PYTHONPATH=src`, `.venv`), byte comparison,
  121 scenario assertions mirroring the original tests, golden writer (`--write-golden`).
- `tests/golden/scenarios.expected.jsonl` — 147 lines, **1,654,861 bytes**, literal Python
  output (home path normalized to `<HOME>`; session IDs pinned via `uuid4` patch).
- `tests/golden.rs`, `tests/paper_test.rs`, `tests/runner_test.rs`, `tests/cli_test.rs`,
  `tests/common/mod.rs` — offline tests (no Python needed).

## Public interface (wiring)

- Core (`state`): `create_session(home, start, end, CreateOptions { initial_cash, histories,
  calendar, history_source, provider, clock, session_id })`, `status_session`,
  `list_sessions`, `get_trajectory(home, id, limit: i64)`, `step_session(home, id, action,
  summary, case_ids, &StepOptions { audit_context, expected_as_of, execute_failure })`,
  `step_request` for the untyped driver domain (`ActionInput`, `SummaryInput`,
  `CaseIdsInput`, `AuditContext`). `CreateOptions::session_id`/`execute_failure` and
  `StoreLedger::open_with_hooks` are deterministic test hooks (documented).
- Data: implement `PaperDataProvider`; `DataClientProvider::new(Arc<DataClient>, Arc<dyn
  Clock>)` is the production adapter. `HistorySource::{Akshare,Tencent}` is explicit.
- Time: `qagent_data::time::Clock` (`SystemClock`, `FixedClock`); `_today` is
  `clock.now_utc().to_offset(+08:00).date()`, `last = min(end, today - 1 day)`.
- Store: `RunLedger` (`create_run(question, kind)`, `finish_run(id, result, status)`);
  `StoreLedger::open(home)` wraps `store::Store::new`; `summary()` returns sorted run rows for
  assertions. `cli::dispatch(home, args, out, err, &mut CliDeps)` opens the store like
  `cli.main`; `dispatch_with_ledger` accepts an injected ledger.
- Runner: implement `RunnerBackend::{status_session, run_research}`; the app's agent adapter
  supplies `run_research(question, store, client, model, on_progress, paper_session_id)`
  (question + `paper_session_id` + home are the observable request; `client`/`model`/
  `on_progress` are backend configuration).
- Reused from dependencies (not copied): `qagent_core::{validate_calendar, validate_frame,
  weekly_schedule, rank_momentum, TradingCalendar, RawDateFrame, RawIndex, STRATEGY_ID,
  STRATEGY_VERSION, UNIVERSE_VERSION, LOOKBACK, TOP_K, format_date, format_python_float,
  PyValue}`; `qagent_data::{DataClient, HistoryFrame, Clock, PyDateTime, parse_py_date,
  date_to_days, days_to_date, format_date}`; `store::Store`. `qagent-planning` is not a
  dependency: it exposes no paper account/plan types, and its private decimal is fixed at 28
  digits with normalized trailing zeros (paper needs 28/40-digit contexts and
  exponent-preserving account strings).

## Python semantics kept (differential-verified byte-for-byte)

- `create_session`: date parsing (`date.fromisoformat` text, `isoformat()` equality,
  ordering/6-year bound, today exclusion), `initial_cash` (`bool` → `"Expected a finite
  number"`, Decimal(str(...)), `0 < cash <= 1e9`), calendar validation/coverage/range/warmup
  selection, fixed ten-symbol injected-history coverage, injected slicing, `adjust == "hfq"`,
  `validate_frame`, provider error collapse to `"{symbol}: paper history unavailable,
  incomplete, or invalid; no session created"`, metadata source default/200-char truncation,
  snapshot key set/order (`strategy_id, strategy_version, universe_version, price_basis,
  source, metadata, dates, calendar, columns, prices`), canonical SHA-256 `snapshot_id`,
  initial account/benchmark strings, atomic save under the lock, public payload.
- `_public`/`_observation`/`_account_view`/`_target`: field order, 5-bar window, raw snapshot
  floats in `bars`, weekly schedule/available pairs/`rebalance` vs `wait`, momentum via
  28-digit Decimal division/subtraction then `float`, `rank_momentum` weights/ranks order,
  `cash_weight` Decimal sum, net value/return/turnover/actual weights at context precision
  (28 in `_public`/`before`, 40 in `step` output), `last_step` `None` or trajectory row,
  limitations, benchmark definition.
- `step_session`: pre-lock validation order (`expected_as_of` regex → audit context fields →
  `prompt_version`), attempt-limit check before stale check, stale row shape/order and saved
  state before raising, validation/`rejected_completed` rows and texts, 40-digit candidate
  execution, sell-before-buy, `min(delta, cash/price/(1+FEE))` + `ROUND_DOWN` to 1e-12,
  fees/notional/cash/position strings (exponent-preserving, e.g. 18-decimal cash), benchmark
  equal-weight first execution only, `_mark` peak/drawdown, `partial_or_unfilled`,
  `revealed_bars` (opening, 5 columns), output account/benchmark at 40 digits, failed row
  discarding the candidate and hiding the injected exception/future dates, row key order,
  canonical state bytes (account/benchmark strings + trajectory).
- `status_session`/`list_sessions`/`get_trajectory`: `_load` validation (version, session id
  == stem, snapshot digest, int cursor bounds, attempt limit ≤2500, ≤50 MB, strict UTF-8),
  all load failures → `"Paper session unavailable or invalid"` without echoing data; symlink
  and non-32-hex files skipped; last 100 list rows; trajectory limit 1..2000, last-N rows;
  persisted trajectory rows reload with sorted keys (matching Python `json.loads` of the
  sorted-key file) while the immediate `step_session` return keeps insertion order.
- `paper_runner`: fixed prompt, 1..150 validation before I/O, completed short-circuit,
  before/after `as_of` change + `advanced` + generation `run_id` attribution, 1-counted-but-
  incomplete break, exact error texts, result field order, final status lookup.
- CLI branch: create run record + cleaned stored result + `creation_run_id` appended; failed
  creation row/status + original error propagation; export path/content/step count; exit
  codes (0, 1 for partial run, 2 for malformed paper args, 1 for errors); `错误: ` +
  `clean(detail)` where only `ValueError`/`FileNotFoundError` print the message.
- `paper_data`: not re-ported here; `qagent-data` owns `parse_history`/`get_tencent_history`
  (its `tests/data_test.rs` includes the three `tests/test_paper_data.py` scenarios and the
  differential covers hfq/`day`/`qfqday` refusal). `DataClientProvider` only forwards source
  and range.

## Verification numbers (2026-12-20, Windows x64, Rust 1.99.1, Python 3.12.10)

- `cargo test --offline` (manifest `rust/qagent-paper/Cargo.toml`): **33 passed, 0 failed,
  0 ignored** — 8 lib unit tests (`decimal` 5, `json` 2, `cli::clean` 1), 1 golden, 12
  `paper_test.rs`, 7 `runner_test.rs`, 5 `cli_test.rs`.
- `cargo clippy --offline --all-targets -- -D warnings`: **clean (0 warnings)**.
- `cargo fmt -- --check`: **clean** (exit 0).
- `tests/differential.py` (offline; original `qagent.paper` / `qagent.paper_runner`, Python
  pandas + `.venv`, Rust `paper-driver`): **14 scenarios / 147 lines; 147/147 byte-exact;
  0 mismatches; 121 scenario assertions passed; golden 1,654,861 bytes; golden_matches=True**
  (`--write-golden` regenerates it from Python). No `known-diffs`/relaxed comparisons.
- Original Python tests were not modified. Scenario mapping: `test_paper.py` 11 scenarios
  (`core_flow`, `visibility`, `gap_partial_fill`, `sell_before_buy`, `short_week_negative`,
  `hold_reject_completion` incl. concurrency-equivalent coverage via Rust test, `failed_step`,
  `create_errors`, provider path in `provider_akshare`, `validation`), `test_paper_runner.py`
  5 scenarios + 5 extras (`runner`), `test_paper_provenance.py` (`stale_observation`),
  `test_paper_cli.py` 4 scenarios in `cli_test.rs` (real Store), `test_paper_data.py` via
  `qagent-data`.

Reproduce from the repository root:

```powershell
cd rust\qagent-paper
F:\环境\rust\cargo\bin\cargo.exe test --offline
F:\环境\rust\cargo\bin\cargo.exe clippy --offline --all-targets -- -D warnings
F:\环境\rust\cargo\bin\cargo.exe fmt -- --check
cd ..\..
$env:PYTHONPATH = 'src'
.venv\Scripts\python.exe rust\qagent-paper\tests\make_fixtures.py                 # regenerate scenario fixture
.venv\Scripts\python.exe rust\qagent-paper\tests\differential.py                 # compare + golden freshness
.venv\Scripts\python.exe rust\qagent-paper\tests\differential.py --write-golden  # regenerate golden from Python
```

`differential.py` needs `rust\qagent-paper\target\debug\paper-driver.exe` (built by `cargo
test`/`cargo build --bin paper-driver`); `--rust-bin` overrides. The golden test needs no
Python. No live network request was made.

## Not covered / declared limits (do not claim these)

- **CLI differential**: `test_paper_cli.py` scenarios are covered by `cli_test.rs` against
  the real `store::Store` (create tencent source + run history, failed creation row, list +
  export content/count/limits/errors, partial batch exit 1 + steps=150, redaction), but the
  `paper` CLI branch is **not** part of `differential.py`/golden (its outputs contain temp
  home paths and random run/session ids; the Rust tests pin them with test hooks). Argparse
  is not ported: only the six paper commands are parsed, malformed args exit 2 without
  argparse usage text, and top-level `cli.main` (`QAGENT_HOME`, store open/close, model
  config, other commands) is app wiring.
- **`DataClientProvider` adapter** compiles but is exercised only by construction-level
  wiring; the offline differential uses `FixtureProvider`. No live AKShare/Tencent probe; no
  Tencent GBK/hfq source parsing here (owned by `qagent-data`).
- **Agent wiring**: `paper_runner` takes `RunnerBackend`; the real `agent.run_research`
  (`client`, `model`, `on_progress`, tool loop, SSE) is outside this crate. Error propagation
  from a raising research/status backend is implemented but not in the differential (Python
  `StopIteration`/provider errors; `research_error` scenario not included).
- **Lock**: concurrent two-thread serialization is tested; the 5 s `Paper session is busy`
  timeout path and cross-process contention were not exercised; Unix `flock` branch is
  compiled only on Unix and not run on this Windows host.
- **Typed input boundary**: the Rust API accepts `&str` dates/session id, `i64` limit,
  `CashValue`, and typed `ActionInput`/`SummaryInput`/`CaseIdsInput`/`AuditContext`. The
  driver decodes non-string actions/summaries/ids, non-int limits/steps, bool/float
  `prompt_version`, and missing/extra audit keys to match Python; direct Rust callers cannot
  pass those Python types (documented typed boundary). Non-string `start`/`end`,
  non-mapping `histories`/non-DataFrame frames, NaN/Inf snapshot numbers, and >i128 stored
  integers are outside the typed domain.
- **Malformed-but-rehashed state**: `_load` validates version/session/digest/cursor/attempt
  limit, then typed conversion also requires snapshot/account/trajectory shapes. A crafted
  file with a recomputed `snapshot_id` but malformed account/rows returns `"Paper session
  unavailable or invalid"` where Python might raise a later `KeyError`/`TypeError`; the tamper
  case (changed snapshot price without rehashing) matches. Loaded snapshot integer price
  tokens would be emitted as floats in observations (valid created snapshots always contain
  floats). The state JSON parser rejects `NaN`/`Infinity` tokens (Python loads then fails the
  strict digest dump; same invalid outcome for created states).
- **Decimal edges**: verified by differential scenarios, targeted unit probes and 121
  assertions; not fuzzed. Extreme exponents/subnormals, absurd prices where `float(Decimal)`
  overflows, `quantize` precision overflow, and `Decimal` division by zero are mapped to
  errors (only reachable through invalid/crafted states or extreme synthetic prices).
- **CLI redaction**: `clean` covers env `LLM_API_KEY`/`FEISHU_APP_SECRET` replacement and
  `sk-…` (≥12 chars) redaction; escaping interactions when a secret contains JSON-escaped
  characters are approximated by dumping→replacing→parsing like the original.
- **Provider/injected metadata**: `metadata[symbol].source` is `Option<String>` with default
  `"injected_synthetic"` / provider label; Python `str(attrs["source"])` for non-string attrs
  is not modelled. Python `frame.attrs.get("adjust")` absent = hfq is modelled.
- **`qagent-paper` not registered in `rust/MAP.md` and not wired into `rust/app`**; MAP edit
  is the lead's integration step.

Next step (lead): wire `DataClientProvider`, `StoreLedger`, and the app's agent adapter into
`rust/app`/`qagent-cli`, register the unit in `rust/MAP.md` with these numbers, then decide
whether the CLI branch should join the differential once `cli.py` is ported.
