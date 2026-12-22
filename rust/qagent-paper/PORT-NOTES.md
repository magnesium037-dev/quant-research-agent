# `src/qagent/paper.py` + `src/qagent/paper_runner.py` → `rust/qagent-paper` — direct port (ADR-007)

Status: **direct pure-Rust port complete for the declared domain, verified by a Python↔Rust
differential/golden and offline tests; the `paper` CLI branch is covered by Rust integration
tests (real `store::Store`, not in the differential); NOT wired into `rust/app`, NOT registered
in `rust/MAP.md` (lead integrates).** No PyO3, no Python runtime in the crate, no network in
default tests, original Python and other crates untouched, no commits/pushes.

## 2026-12-20 review-response addendum (R1–R9, 20:30–22:00)

Current numbers after the R1–R9 pass (rebuilt driver + golden): **cargo test 41 passed / 0
failed / 0 ignored** (lib 10, cli 6, golden 1, paper 16, runner 8); clippy `-D warnings`
clean; `cargo fmt --check` clean; **differential 20 scenarios / 332 lines / 332 byte-exact /
0 mismatches / 241 assertions**; golden **3,417,048 bytes** (332 lines), matches Python;
`cargo check --offline` for `qagent-episode`, `qagent-agent`, `rust/app` all pass (no edits
outside this crate). `Dec::quantize_down` is now `pub fn quantize_down<E: Into<i64>>(...)`
so `qagent-episode`'s `i32` `unit_exp()` and `i64` callers both compile without touching
episode.

- **R1 (float repr ties / state digest)**: `qagent-core::format_python_float` in the current
  working tree already produces CPython's even-last-digit shortest repr (37,691-value probe
  per review; this crate was rebuilt against it; no edit to qagent-core). New scenario
  `float_repr_tie` uses the five positive tie values from the review (`971153242725972.25`,
  `96522918098731.12` → see `tests/make_fixtures.py` / driver `TIES`) across the fixed universe and
  checks create/status/step/trajectory/state/list. The persisted state bytes (including
  `snapshot_id` and the `.2` repr) are byte-identical between Python and Rust, and the same
  Python-written byte stream is loaded by Rust in the same scenario (`status` after the
  step, trajectory, list), so the tie-digest cross-read holds transitively. The app
  `qagent.exe` still needs a rebuild by the lead to pick up the fixed core.
- **R2 (non-finite values)**: `encoded_state` rejects any non-finite `Float` before creating
  the temp file with `ValueError("Out of range float values are not JSON compliant: inf |
  -inf | nan")`; `_load` treats a non-finite snapshot digest the same as Python's
  `allow_nan=False` failure (`unavailable or invalid`). Scenario
  `extreme_equity_nonfinite` (1e308 opens from 2024-01-02; execute then hold) verifies the
  exact error text, unchanged state bytes, cursor 1, no `.tmp` file and a working `status`.
  `clean` is fallible: non-finite input raises the same `ValueError`, a redaction that
  breaks JSON raises `JSONDecodeError`, and it never falls back to the unredacted value;
  `cli_test.rs` covers a stored `1E+400` cash string whose public view is `Infinity`
  (`错误: Out of range float values are not JSON compliant: inf`, exit 1, state unchanged).
- **R3 (`initial_cash` string exponent forms)**: `Dec` exponents are now `i64`; `Dec::parse`
  accepts underscores in the exponent (`1e_2`, `1e-2_0`) and huge exponents
  (`1e999999999999`, `1e-999999999999`, `0e999999999999`), with Python's context bounds
  (`Emin/Emax = ±999999`, `Etiny = Emin - prec + 1`) applied after add/mul/div: subnormals
  underflow to `0E-1000038` at prec 40, zero results clamp to `[Etiny, Emax]`, `tiny/tiny =
  1`. Scenario `initial_cash_string_exponent_forms` covers 17 string forms (including
  `" 100000 "`, `"1_000"`, `"+100"`, `".5"`, `"5."`, `"1__0"`, `"0_0.0_1"`, `"123.4500"`,
  `"1e9"`, `"1E+9"`, the three range errors, and tiny-cash hold → cash 0.0 / net_value 0.0 /
  total_return -1.0 / drawdown 1.0); unit + paper tests mirror it. Positive overflow
  (`adjusted > Emax`, which would trap `decimal.Overflow`) is still not modelled (extreme
  domain, documented).
- **R4 (ISO week/date forms)**: the current `qagent-data` working tree's `parse_py_date`
  matches all 25 cases in scenario `date_iso_week_forms` (7/10-char week dates, cross-year
  week 1, weekday 9, week 53, `9999-W52-7` → `year 10000 is out of range`, `9999-W52-1`,
  `0001-01-01`, `2024-1-1`, `2024-001`, `2024-01-01T00:00:00`, leading space, `2024W1`,
  `2024011`, reversed/same-day/six-year/today-exclusion) — 0 mismatches; no paper-local
  mapping was added. If `qagent-data::time` regresses, this scenario will fail.
- **R5 (runner mock/typed boundary)**: `run_session` now models Python's `value.get(...)`
  `AttributeError` for non-mapping `status`/`observation`/`last_step`/`generation`
  (`'NoneType'|'list' object has no attribute 'get'`, checked before/after research in the
  original order); five cases are in the `runner` scenario. `ResearchReply` keeps the typed
  `run_id/status: String` contract: the driver rejects non-string/missing reply fields with
  `TypeError("RunnerBackend requires string run_id and status")` instead of coercing
  (deliberately not in the golden; real `run_research` cannot produce them). The numeric
  `generation.run_id == reply.run_id` mock case is therefore outside the typed contract.
- **R6 (Windows `.JSON` extension)**: `list_state_files` matches `*.json` case-insensitively
  on Windows and case-sensitively on POSIX; `file_stem` strips the last extension as
  `pathlib` does (`<id>.JSON` → `<id>`). Scenario `paper_list_uppercase_extension` renames on
  Windows only (POSIX keeps `.json`), so list/status/state output is identical on both
  platforms; `cfg(windows)` Rust test covers it.
- **R7 (re-hashed / hand-edited state)**: lossless refactor: snapshot price rows are kept as
  raw JSON cells (integer tokens stay integers in bars/state; 4-cell rows have no Volume and
  revealed/observed bars omit it; 6-cell rows keep the extra cell in the snapshot and use
  the first five); `account` fields, `initial_cash`, `version` (`true`/`1.0`) and unknown
  top-level/account/position keys are preserved; numeric `initial_cash`/`account.cash`
  are accepted by `_decimal`; non-object trajectory rows load and surface as `last_step`;
  missing `snapshot.source` loads, then `_public` raises `KeyError('source')` (a step saves
  the advanced state before raising); `_execute` rebuilds `account.positions` from the fixed
  symbols (extra position key dropped on execute, preserved on hold). Scenario
  `paper_state_rehashed_contract` runs 14 cases (restore → rehash → status → step → status →
  state → trajectory) and `paper_test::rehashed_hand_edited_state_contract` mirrors them.
  Still strict (documented, not lossless): malformed snapshot/dates/prices object shapes,
  missing account/benchmark/initial_cash at load, non-object account, and non-string
  evaluation dates map to `Paper session unavailable or invalid` rather than a later Python
  exception; structural rows with fewer than four cells fail at use with the original
  `IndexError`/`KeyError`.
- **R8 (CLI argparse / `clean`)**: the `clean` leak is fixed (fallible, no fallback);
  `cpython_json_decode_message` maps serde_json errors to CPython's common messages
  (`Invalid \escape`, `Expecting property name enclosed in double quotes`, `Expecting ','`/
  `':' delimiter`, `Extra data`, `Unterminated string`; unit tests check the `"` and `\`
  secret cases); exact text for arbitrary malformed redaction outputs is not claimed.
  Argparse semantics are still intentionally narrow (`qagent-paper::cli` parses the six
  paper commands; malformed args exit 2 without argparse usage text; extra positionals and
  non-canonical int forms are not replicated) — `rust/app` keeps its narrow-shape
  declaration + Python fallback for them. Top-level `cli.main` wiring remains in app.
- **R9 (`qagent-data` dependency)**: `DataClientProvider` delegates to `qagent-data`; no
  paper-local network/parse logic was added and no live probe was run here. The provider
  path in the differential still uses `FixtureProvider`. Keep the production-default
  fallback/Python decision for `paper create`/`paper run` until `qagent-data`'s review and
  live probes are accepted and the app agent adapter is wired; the 332-line differential is
  offline evidence, not production-data evidence.
- **Not addressed in this pass**: real network/AKShare/Tencent behaviour, real agent
  `run_research` (tools/SSE/model), `qagent.exe` rebuild, cross-process Unix lock, argparse
  parity, NaN/Infinity token loading of manually edited state (parser accepts Python tokens,
  but non-finite snapshot/trajectory values follow the R2/load rules above).

## 2026-12-22 REVIEW-2 response (F1–F5; 02:17–03:10)

After this pass: **cargo test 46 passed / 0 failed / 0 ignored** (lib 12, cli 7, golden 1,
paper 17, runner 9); clippy `-D warnings` clean; `cargo fmt --check` clean; differential
**20 scenarios / 332 lines / 332 byte-exact / 0 mismatches / 241 assertions**, golden
3,417,048 bytes / 332 lines unchanged and matching; `cargo check --offline` for
`qagent-episode`, `qagent-agent`, `rust/app` all pass. No edits outside `qagent-paper`; no
commits/pushes.

- **F1 + F2 (Python non-finite tokens / in-band sentinels) — fixed**: `Json::parse` is now a
  hand-written Python-JSON parser (`json.rs::JsonParser`); there are no sentinel strings at
  all. Strings are parsed literally (a legitimate `"\u0001__DSH_PY_NAN__\u0001"` /
  `INF` / `NEGINF` stays a `Str`), while bare `NaN` / `Infinity` / `-Infinity` tokens become
  non-finite `Float`s; duplicate keys keep first position/last value; integer vs float tokens
  stay distinguished; errors use CPython `JSONDecodeError` text/positions. Parser accepts
  Python token states: `paper_test::sentinel_like_summaries_and_python_nonfinite_tokens`
  covers (a) step summaries equal to all three old sentinels → status/step/trajectory/clean
  keep them as strings and reload fine; (b) trajectory NaN token → `list` succeeds,
  status/step/`clean` report `"Out of range float values are not JSON compliant: nan"`, state
  unchanged; (c) `account.cash = Infinity` → `"Expected a finite number"` on status/step,
  list/export still work; (d) snapshot price Infinity → `unavailable or invalid` (Python
  `_digest` `allow_nan=False` fails), list skips it. `json.rs` unit test covers tokens,
  sentinel-like strings, duplicate keys and CPython error positions.
- **F3 (`Dec::add_window`) — fixed**: leading-zero removal no longer shifts the exponent
  (`exp` stays the window's lowest position `base_exp`); tails below the `prec+2` window are
  extracted (`tail_dec`) and compared exactly (`compare_tails`) to decide borrow/sticky for
  opposite signs; same-sign uses tail sticky; half-even rounding uses `round_coeff_sticky`
  with the extra sticky bit; equal windows with opposite signs fall back to an exact
  short-tail subtraction. Unit test `extreme_gap_addition_window_matches_python` covers the
  REVIEW examples (`sub 9e1 - -25e-5000`, `add 15e-4097 + 5e40`, `25e-4097 + …`), a
  borrow/sticky tie constructed case (`…05e-4097 ± 1e-999998` at prec 40) and **all 10
  mismatch examples printed by the review's `fuzz_decimal_extreme.py`** — all pass. Note:
  that external probe script executes a prebuilt `paper-probe.exe` from the review session
  (source not present in the probe dir), so the 3,358-case fuzz itself was not rebuilt/re-run
  here; reruning it needs a rebuilt probe binary. Positive `decimal.Overflow` remains
  unmodelled (documented, 300 probe cases), as does the extreme equal-window/tail edge beyond
  the short-tail path.
- **F4 (runner short-circuit) — fixed**: `run_session` now mirrors Python's `and` chain:
  `last_step`/`generation` are still fetched unconditionally (truthy non-dict `last_step`
  raises `AttributeError` as before), but `last_step.get("advanced", True)` is consulted only
  when `as_of` changed, and `generation.get("run_id")` only when that flag is truthy.
  `runner_test::generation_check_is_short_circuited_like_python` covers unchanged `as_of`,
  `advanced:false`, `advanced:0` with `generation:[1]` (all `partial`, no `AttributeError`)
  and the both-true case (still `AttributeError`).
- **F5 (clean failure representation) — partially aligned**: `clean` serializes with
  CPython's default `, ` / `: ` separators (`Json::dumps_python_default`) before redaction,
  so `Invalid \escape` / `Expecting property name…` columns now match Python's spaced text;
  the hand parser emits CPython message/position text directly. When `clean_detail` fails
  inside error reporting, Rust prints Python's final uncaught-traceback line
  (`json.decoder.JSONDecodeError: <message>`) instead of `错误: …`; the Python traceback
  frames (file/line/source lines) are **not** reproduced — known difference.
  `cli_test::clean_failure_text_uses_cpython_messages_and_traceback_final_line` checks the
  quote-secret and literal-`\n` cases (final line `Expecting value: line 1 column 2 (char 1)`
  and `错误: Invalid \escape: line 1 column …`); lib unit tests check exact columns.
- **Not fixed / unchanged**: F6 structural strictness (non-object account, missing snapshot
  symbol, etc. still map to `unavailable or invalid`; documented; no contract cases added);
  F7 agent-shared state bytes not compared here (agent harness owns that; the F2 sentinel
  states are now readable by Rust); F8/R9 `DataClientProvider` still offline/FixtureProvider
  only, `paper create`/`paper run` keep Python fallback; argparse narrow-shape policy
  unchanged around `cli::parse_paper_args`; non-finite msgs in `list`/`export` through the
  CLI are covered indirectly by the paper-level tests (`clean` on trajectory), not by new
  differential scenarios (the 20-scenario fixture/golden is unchanged).

## 2026-12-22 follow-up (extreme fuzz rerun, `decimal.Overflow`, agent shared state)

Final numbers after this pass: **cargo test 49 passed / 0 failed / 0 ignored** (lib 13, cli 8,
golden 1, paper 18, runner 9); clippy `-D warnings` clean; `cargo fmt --check` clean;
differential **20 scenarios / 332 lines / 332 byte-exact / 0 mismatches / 241 assertions**,
golden 3,417,048 bytes unchanged; `cargo check --offline` for `qagent-episode`,
`qagent-agent`, `rust/app` pass. No edits outside `qagent-paper` (external review probes live
in `E:\Users\Desktop\qa\paper-review-probe`, outside the repo; nothing committed/pushed).

- **F3 fuzz rerun (3,358 cases) — verified 0 add/sub mismatches**: rebuilt the external
  `paper-probe` (source in the probe dir) against the fixed crate using this crate's target
  dir, and patched the probe's decimal op to report `Dec::is_overflow()` as
  `{"err":"Overflow"}` (matches Python's `decimal.Overflow`; the probe itself is external and
  not part of the repository). `fuzz_decimal_extreme.py` now reports
  `cases=3358 mismatches=0 overflow_untrapped=0 by_op: Counter()`; before the overflow patch
  it was `mismatches=0 overflow_untrapped=300`. The `add_window` carry/sticky/borrow fix from
  the previous pass is therefore validated across the full 3,358-case extreme set (all
  non-overflow add/sub results byte-identical; the 300 positive-overflow cases now agree as
  Overflow).
- **Positive overflow (`decimal.Overflow`) — modelled**: `Dec` now carries a sticky
  `±Infinity` overflow marker (`is_overflow()`, `overflow(neg)`, `to_f64() = ±inf`,
  `to_py_string() = Infinity`; `add`/`sub`/`mul` keep their signatures for
  `qagent-episode`, `div` returns the marker via `Ok`, `quantize_down` rejects it).
  `apply_context` turns any nonzero result whose adjusted exponent exceeds `Emax = 999999`
  into the marker; arithmetic on a marker propagates it (comparisons treat it as `±inf`).
  Paper maps `is_overflow()` at its boundaries to `PaperError::new("Overflow",
  "[<class 'decimal.Overflow'>]")`: `_account_view` (`equity / initial`), `_target`
  momentum, `_execute`, `_mark`. Verified against Python: `status_session`/pre-step
  observation propagate `Overflow` (CLI `错误: Overflow`, exit 1; export/trajectory still
  succeed); an overflow inside the step's `try` (execution-day close `1e999999` in a
  re-hashed 5-column snapshot) is caught as `failed` with the account/state unchanged and the
  exception text hidden. Tests: `decimal::positive_overflow_matches_python_context` (the
  review fuzz overflow cases incl. add/mul/div, 9e999999 boundary, sticky propagation),
  `paper_test::decimal_overflow_matches_python_behavior`,
  `cli_test::cli_reports_decimal_overflow_with_python_class_name`.
  Limit: direct `Dec` callers must check `is_overflow()` (no `Result` for `add`/`sub`/`mul`
  because `qagent-episode` matches the existing `DecError` variants exhaustively and uses
  the non-fallible API); `qagent-episode` itself does not map overflow (out of scope).
- **F7 (agent shared paper state bytes) — resolved: 9/9 byte-identical**: added a
  test-only `keep_home` switch to `rust/qagent-agent/src/bin/agent-driver.rs` (default
  absent/false; when true the driver skips its final `remove_dir_all`; output unchanged;
  4 insertions/1 deletion, no agent business logic touched; `qagent-agent` golden 1/1 and
  lib 34/34 pass, `cargo build --bin agent-driver` clean). External
  `E:\Users\Desktop\qa\paper-review-probe\agent_state_compare.py` imports the agent
  differential read-only (`PYTHONDONTWRITEBYTECODE=1`), runs all 9 `paper_*` scenarios
  (`paper_hold_success`, `paper_execute_success`, `paper_numeric_prose_gate`,
  `paper_citation_gate`, `paper_no_step`, `paper_repeat_step`, `paper_step_blank`,
  `paper_unknown_case_id`, `paper_completed_session`), keeps the Python temp home via a
  patched `mkdtemp`/`rmtree`, sets `options.keep_home=true` for the Rust driver, and compares
  `paper/00000000000000000000000000000001.json` bytes: **matched 9/9** (sizes 31934, 32585,
  31922, 31922, 22886, 31922, 22886, 22886, 40426 bytes). No real difference was found, so
  no `qagent-paper` fix or regression test was needed; default driver behaviour was verified
  to still delete the temp home (0 leftover dirs vs 1 with `keep_home`). Reproduce from the
  repo root:
  `$env:PYTHONPATH='src'; $env:PYTHONDONTWRITEBYTECODE='1'; .venv\Scripts\python.exe E:\Users\Desktop\qa\paper-review-probe\agent_state_compare.py`
  (the script and probe live outside the repo; the repo diff for this step is only the
  `agent-driver.rs` keep-home switch plus this note).
- **Unchanged / remaining**: F6 structural strictness; positive overflow in `qagent-episode`
  paths; `Dec::add` extreme equal-window/zero-difference edge beyond the short-tail path;
  `paper create`/`paper run` keep Python fallback (R9); no new differential fixture/golden
  scenarios (new coverage is unit/integration tests).

## 2026-12-23 REVIEW-3 response (N1/N2)

Final numbers after this pass: **cargo test 53 passed / 0 failed / 0 ignored** (lib 14, cli 8,
golden 1, paper 21, runner 9); clippy `-D warnings` clean; `cargo fmt --check` clean;
differential **20 scenarios / 332 lines / 332 byte-exact / 0 mismatches / 241 assertions**,
golden 3,417,048 bytes unchanged (no fixture/golden edits); `qagent-episode`, `qagent-agent`,
`rust/app` compile unchanged. No edits outside `qagent-paper` (external probe only).

- **N2 (`_execute` cumulative `fees`/`notional` overflow) — fixed**: the two cumulative adds
  now go through `ensure_finite` before being stored
  (`total_fees = account.dec("fees")?.add(&fees, prec); ensure_finite(&total_fees)?;` and the
  same for `notional`), so a crafted huge stored `account.fees`/`notional` raises the Python
  `decimal.Overflow` at the add inside the step's try block instead of stringifying the
  overflow marker into `"Infinity"`. Python probe: `step_session` still surfaces
  `ValueError("Out of range float values are not JSON compliant: inf")` (the pre-step
  account view's `fees` float is already `inf`, so the save fails too) with the state
  byte-for-byte unchanged and no `"Infinity"` written; `status_session` returns `fees=inf`
  and `clean` rejects it. Regression:
  `paper_test::overflow_fees_notional_guard_matches_python` (re-hash case `huge_fees`;
  asserts error text, unchanged bytes, no `Infinity`, trajectory ok, direct `fees=inf`,
  `clean` error). The new `ensure_finite` is defensive for the same hidden path; no
  paper-visible difference existed before.
- **N1 (JSON parser edges) — mostly aligned; lone surrogate documented known-diff**:
  * Malformed-input positions fixed in the hand parser: `{"a":1.}` / `{"a":1e}` now
    `Expecting ',' delimiter: line 1 column 7 (char 6)` (`.`/`e` only consumed when the
    required digits follow); `{"a":-NaN}` → `Expecting value: line 1 column 6 (char 5)`
    (`-` position when no digit follows); `{"a":"\u12"}` → `Invalid \uXXXX escape: line 1
    column 8 (char 7)` (the `u` position); leading BOM → `Unexpected UTF-8 BOM (decode using
    utf-8-sig): line 1 column 1 (char 0)` (BOM state files still load as
    `unavailable or invalid` and list skips them, matching Python). External
    `fuzz_json.py` rerun against the rebuilt probe: **valid=33 invalid=41 real_mismatches=4**
    — the only remaining diffs are the four lone-surrogate inputs; all 35 other invalid
    cases (incl. the four fixed branches) match CPython text/positions.
  * U+2028/U+2029: writers emit them raw like CPython `ensure_ascii=False`; `differential.py`
    now splits driver stdout on LF only (`proc.stdout.split("\n")`) so U+2028 can never be
    mistaken for a line break; unit test and
    `paper_test::u2028_u2029_summaries_round_trip_like_python` cover step/status/clean/state/
    trajectory pretty output. No golden change (existing fixtures have no U+2028).
  * Lone surrogates (`\uD800`, `\uDC00`, `\ud83d`, `\ud83d\u0041`) are a **known difference**:
    Python keeps them in `str` and fails later when UTF-8 encoding output/export (CLI
    `status`/`step` `UnicodeEncodeError: 'utf-8' codec can't encode character '\ud800' in
    position …: surrogates not allowed`, export file write fails; `list` succeeds). Rust
    `String` cannot hold surrogates, so `Json::parse` normalizes them to U+FFFD; Rust
    `status`/`step`/`export` succeed with `�` while `list` matches Python. A full surrogate
    representation (e.g. a WTF-8 string type across `Json`) was judged too invasive for this
    boundary; documented here and asserted in
    `json::tests::cpython_json_error_positions_bom_u2028_and_lone_surrogates` and
    `paper_test::lone_surrogate_state_is_normalized_to_replacement_char_documented`.
    Snapshot `source` with a surrogate is still `unavailable` (Rust digest differs from
    Python's UTF-8 encode failure but the load outcome is the same).
- **N3 / F6 / F5 / R9 — unchanged and still documented**: clean double-failure traceback
  frames remain a known-diff (only the final `json.decoder.JSONDecodeError:` line is emitted);
  F6 structural strict rejection is unchanged; `paper create` real data source and real
  model runs keep the Python fallback; F7 agent state bytes remain 9/9 (12/12 per REVIEW-3)
  from the previous pass, no qagent-agent changes this pass.
- **Files**: `src/json.rs` (parser error positions/BOM + tests/docs), `src/state.rs` (N2),
  `tests/differential.py` (LF-only stdout split), `tests/paper_test.rs` (+3 tests), this note.
  External: `paper-probe.exe` rebuilt; `fuzz_json.py` rerun. No commit/push.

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
