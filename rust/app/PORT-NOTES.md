# `rust/app` — wired commands (`allocation`, `plan`, `review`, `backtest`, `paper`)

Status: wired into the Rust front door on 2026-12-20; golden-tested against the original Python
CLI. The original Python source and the other crates are untouched; no commits/pushes were made.
This file covers the plan-backed wave first and then the `backtest` and `paper` wave.

## What is wired

`rust/app/src/units/mod.rs` dispatches `allocation`, `plan`, `review` through
`units/plan.rs`, `backtest` through `units/backtest.rs`, and `paper` through `units/paper.rs`;
unclaimed argument shapes return `None` and keep the original Python fallback. The existing
`runs`/`memory` commands are unchanged (`units/commands.rs`).

| Command | Rust path |
|---|---|
| `allocation` | `plan_rebalance(portfolio=None, allocation=None, …)` → `qagent_data::get_etf_allocation` (via `Market::etf_allocation`) → `persist_plan` → `render_plan` |
| `plan --cash --position --fee-bps --min-fee` | `_position` mirror → `qagent_planning::validate_portfolio` → `plan_rebalance` → `qagent_data::get_quotes` (via `Market::quotes`, only on rebalance days with a portfolio) → `persist_plan` → `render_plan` |
| `review RUN_ID` | `qagent_planning::review_plan` over `StoreArchive` (`store.get_run` → `result.action_plans[-1]`) and `Market::quotes`; report is rendered in `units/plan.rs` |
| `backtest --symbols … --start … --end …` | `qagent_backtest::run_backtest` over `MarketDataProvider<DataClient>` and a real `Store` `ExperimentStore` adapter (`StoreExperiments`), then `finish_run` + `backtest_report` + `write_report` (`units/backtest.rs`) |
| `paper list` / `status ID` / `export ID [--limit N]` | `qagent_paper::cli::dispatch` → `list_sessions` / `status_session` / `get_trajectory` + atomic export writer; real `Store` ledger and `QAGENT_HOME` (`units/paper.rs`) |
| `paper create --start … --end …` / `paper step ID --action … --summary …` | `qagent_paper::cli::dispatch(_with_ledger)` → `create_session` (real `DataClientProvider` or fixture `DataClient` + `FixedClock`) / `step_session`; creation run rows recorded via `StoreLedger` |

All three go through the original's `_direct_plan` side effects: `store.create_run` (question
`"allocation"` / `"plan"` / `"review <id>"`, kind = command) **before** input validation; failure
marks the run `failed` with `{"error": <Python class name>}` and prints `错误: <clean(detail)>`
to stderr (exit 1); success stores `clean(result)`, writes `reports/<run_id>.md` (Windows CRLF
text bytes) and prints the cleaned report plus `运行: <id> | <status> | <path>`. Status is
`partial` (exit 1) for `data_blocked` / `quotes_blocked` / `needs_input` / `expired` plans and
non-`success` reviews; otherwise `completed` (exit 0).

New/changed files (all under `rust/app`):

- `src/units/plan.rs` — request parsing (mirrors argparse for the claimed shapes), portfolio
  building/`_position`/Python-int subset, review report rendering, `write_report`, error and
  exit-code handling, plus `Out` → `serde_json` conversion and `clean_result`.
- `src/units/market.rs` — the five planning seams over `qagent-data`/`store`:
  `AllocationProvider` (`get_etf_allocation` payload → `Allocation`), `QuoteProvider`
  (`get_quotes` → `QuoteBook`), `SnapshotStore`, `RunArchive`, plus `MarketTime` ↔
  `qagent_data::PyDateTime`; error-class mapping.
- `src/units/fixture.rs` — test/parity-only injection through `QAGENT_APP_FIXTURE` (unset in
  production): fixture JSON → `Scripted`-style `AkSource` (keyed by `AkCall`, deterministic
  under the 4-thread allocation pool), `HttpTransport` (raw GBK quote bytes / transport error),
  `FixedClock`, and `Store::with_hooks` (deterministic run ids + clock). Production builds
  `ReqwestTransport` + `HttpAkSource` + `SystemClock` and `Store::new`. The fixture schema also
  accepts `paper_session_id` (deterministic `paper.uuid4().hex`).
- `src/units/output.rs` — added `clean_value` (`agent.clean`: JSON → redact → JSON).
- `tests/make_plan_fixtures.py` — regenerates fixtures + golden from the **original** CLI
  in-process with `qagent.data._call` / `data.urlopen` / `data._now` / `planning._now` /
  `store.uuid4` / `store._now` patched (no network, no user home).
- `tests/fixtures/plan-commands/*.json`, `review.db` — synthetic market fixtures and an archived
  plan DB; `tests/golden/plan-commands.json` — 38 cases (128,642 bytes).
- `tests/plan_commands.rs` — runs the built `qagent.exe` against each golden case in an isolated
  temp home; compares stdout/stderr bytes (home path templated as `{HOME}`), exit code, report
  file bytes/absence, stored run row (`id/question/kind/status/created_at/updated_at/result`,
  events/experiments empty), run count, snapshot payload hash check, and that
  `RUST_ANYTHING_FALLBACK_LOG` stays empty. No network, no Python.

New files for the `backtest`/`paper` wave (all under `rust/app`):

- `src/units/backtest.rs` — argparse-mirroring parser for the six `backtest` options,
  `StoreExperiments` (`ExperimentStore` over `rust/store`), `agent.clean`-equivalent conversion
  (`backtest::Json` ↔ `serde_json::Value` with Python int/float identity), `backtest_report`
  (summary without `details`, pretty JSON in a ` ```json ` fence) and the run/report/error flow.
- `src/units/paper.rs` — narrow validator for the claimed `paper` shapes (falls back on
  argparse-owned/malformed forms), fixture `StoreLedger` hooks, `CliDeps` (real `DataClientProvider`
  + `SystemClock` for `create`; fixture `DataClient` + `FixedClock` offline), and CRLF translation
  of captured stdout/stderr via `output::write_captured`.
- `tests/make_backtest_fixtures.py` — regenerates `tests/fixtures/backtest-commands/*.json`
  (`overlap.db` included) and `tests/golden/backtest-commands.json` from the original Python CLI
  with `data._call`/`data._now`/`backtest.datetime`/`store.uuid4`/`store._now` patched (offline).
- `tests/backtest_commands.rs` — 2 tests (golden + fixture self-check): 19 cases (4 completed /
  15 failed; 3 validation failures, invalid cash, NaN cash with no experiment row, calendar
  coverage/provider errors, history provider/missing/zero-volume/out-of-range, and an
  `overlap.db` case with `holdout_previously_viewed=true`). Compares stdout/stderr bytes, exit
  code, report file bytes/absence, stored run row, experiment rows (params/result/order/
  timestamps/ids), snapshot ids + hash-verified payloads, run count and empty fallback log.
- `tests/make_paper_fixtures.py` — regenerates `tests/fixtures/paper-commands/` (`_base.json`,
  per-case fixtures, seeded `state-*.json`, `bad-state.json`) and
  `tests/golden/paper-commands.json` from the original Python CLI with `data._call`/`data._now`/
  `paper.datetime`/`paper.uuid`/`store.uuid4`/`store._now` patched (offline).
- `tests/paper_commands.rs` — 2 tests (golden + fixture self-check): 23 cases (14 success /
  9 error) covering `list` (empty/seeded/invalid entries), `status` (active/progress/completed/
  missing/invalid id), `export` (default/limit 1/limit 0/invalid id; file bytes), `step`
  (execute/hold/rejected summary/completed/missing), `create` (default/float cash/bad date/
  calendar error/history error/bad cash). Compares stdout/stderr bytes, exit code, session state
  file bytes, export file bytes, stored run rows, and empty fallback log.

Fixture schema: `{"schema":"qagent/app-plan-fixture@1","now":"<RFC3339 +08:00>","store":
{"clock_base":"<RFC3339 UTC>","clock_step_seconds":1,"run_ids":["…"]},"calendar":["YYYY-MM-DD"],
"history":{"510300":[{"日期","开盘","最高","最低","收盘","成交量"},…],…},"history_errors":
{"510300":"TimeoutError"},"calendar_error":"ConnectionError","quotes":{"hex":"<GBK bytes hex>"}
|{"transport_error":"TimeoutError"},"paper_session_id":"<32 hex>"}`; `"extends":"<sibling file>"`
shallow-merges an object parent (child keys win). `now` is `planning._now` (+08), the data clock
instant (UTC), `backtest.datetime.now` (+08) and `paper._today()` in the golden harness.

## Verification numbers (2026-12-20, Windows x64, cargo 1.99.1)

- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **39 passed, 0 failed, 0 ignored**
  — 31 unit tests (`src/`), 2 `tests/backtest_commands.rs` tests, 2 `tests/paper_commands.rs`
  tests, 2 `tests/plan_commands.rs` tests, 2 `tests/store_commands.rs` tests.
- Plan golden: **38/38 cases** byte-equal to the Python CLI (9 `allocation` + 19 `plan` + 10
  `review`; 16 failed-run cases and 22 success/partial runs).
- Backtest golden: **19/19 cases** byte-equal — stdout, stderr, exit code, report file
  (`reports/<run_id>.md`, Windows CRLF), stored run row, experiment rows (params/result/
  timestamps/ids/order), snapshot hash + payload, run count. 4 completed runs (default,
  lookback 20/top-k 1/daily/float cash, lookback 120/float cash, overlap viewed) and 15 failed
  runs (symbols errors, zero cash, NaN cash with no experiment row, start>end, bad date, short
  evaluation, insufficient warmup, calendar too short/provider error, history provider error/
  missing/zero-volume/out-of-range). Golden 2,150,690 bytes; fixtures 820,965 bytes.
- Paper golden: **23/23 cases** byte-equal — stdout, stderr, exit code, session state bytes
  (create/step), export file bytes (export), stored run rows, run count. 14 success (`list`
  empty/seeded/skips-invalid; `status` active/progress/completed; `export` default/limit 1;
  `step` execute/hold/rejected summary/completed; `create` default/float cash) and 9 error
  (missing/invalid status id, export limit 0/invalid id, step missing, create bad date/calendar
  error/history error/bad cash). Golden 678,189 bytes; fixtures 220,136 bytes.
- `cargo clippy --all-targets -- -D warnings`: clean (0 warnings).
- `cargo fmt -- --check`: clean.
- `app replay` (7 recorded cases, build = `rust\app\target\debug\qagent.exe`): **7/7 passed,
  fallback 14.3% (1/7)** — `paper-list-empty` and `paper-status-missing` are now answered by
  Rust; only `episode-status-missing` still falls back (`episode.py` is not wired in this
  wave). The 7 recorded cases contain no `allocation`/`plan`/`review`/`backtest` case; no
  recorded case was changed to lower the rate.
- No live network probe was run; the production provider construction is exercised only by
  compilation and by the offline fixture path; the real endpoints remain unverified (see
  `qagent-data/PORT-NOTES.md`).

## Not covered / declared limits (do not claim these)

- **No live network**: fixture doubles replace `ReqwestTransport`/`HttpAkSource`/`SystemClock`
  in tests; production endpoint availability/TLS/anti-bot behavior is untested.
- **Argument shapes**: only plain `--cash/--position/--fee-bps/--min-fee` (space or `=` forms,
  repeated options, negative-number values, `--position` with 3 colon parts) are claimed.
  Abbreviated options, `--`, help flags, unknown options, non-UTF-8 args, non-ASCII Python int
  digits/whitespace and non-finite separate-token values (`-inf`) fall back to the original
  argparse/CLI, so their exit-2 usage text stays Python's.
- **Error-class fidelity in rare store failures**: `SnapshotStore`/`RunArchive` map `StoreError`
  into `PlanningError`; `ValueError`/`KeyError`/`TimeoutError`/… map exactly, but a SQLite
  `sqlite3.OperationalError`/`IntegrityError` (e.g. disk error) surfaces as `RuntimeError` in
  stderr/failed-run record, and `json.JSONDecodeError` from a corrupted stored result maps to
  `ValueError` (stderr message matches; failed-run class name differs). Report-file I/O errors
  use Rust's `io::Error` text (class names mapped to `PermissionError`/`FileNotFoundError`/
  `FileExistsError`/`OSError`), not Python's `[Errno N] …` wording.
- **Archive domain**: `action_plans` that is truthy but not a list (non-empty string/dict/int) is
  rejected with a typed `TypeError` instead of Python's `plans[-1]` behavior; an archived
  `action` that is present but not a string maps to `KeyError: 'action'` (typed `ArchivedPlan`).
  Non-string/non-numeric reference prices or malformed `reference_prices` are out of domain.
- **Integer domain**: `Out` → `serde_json::Value`/SQLite cannot hold integers outside `i64`/`u64`
  (saturated 128-bit plan quantities beyond that return `OverflowError: int too large to convert
  to SQLite INTEGER`); the validated plan/quote domain (`<= 10**10` shares, prices `<= 1e10`)
  stays well inside it. Very large `--position` integers saturate before `validate_portfolio`,
  which still rejects them with the original `0 <= 可卖 <= 持仓` message.
- **`_snapshot`/`snapshot_id`**: verified by the stored plan's `snapshot_id` (a SHA-256 of the
  canonical snapshot payload) and `Store::get_snapshot` hash check; the full snapshot payload is
  not embedded in the golden file.
- **Remaining fallback**: `episode`, `ask`/`chat`, `doctor`, `paper run` (agent backend) and the
  rest of the CLI stay on the original Python path; unclaimed shapes of
  `review`/`plan`/`allocation`/`backtest`/`paper` also fall back. No Python fallback was removed.
- **Backtest argument shapes**: claimed forms are `--symbols` (space or `=` single value),
  `--start`/`--end`, `--lookback 20|60|120`, `--top-k 1|2`, `--rebalance daily|weekly`,
  `--initial-cash` in forms Rust `f64` parses (inline `--opt=value` accepts anything, including
  non-finite; separate tokens must be positional or negative numbers). Abbreviated options,
  `--`, help/unknown flags, non-UTF-8 args, underscores/whitespace/non-ASCII argparse int/float
  forms, out-of-choices ints, and options that look like negative values (except exact
  `-\d+(\.\d+)?`) fall back to Python's argparse (exit 2 stays Python's). `--symbols` stops at
  any `-`-prefixed token, leaving those shapes to Python. Go-live provider transport build
  failure (before `run_backtest`) marks the run failed without an experiment row; Python has no
  equivalent construction step.
- **Backtest value domain**: CLI `--initial-cash` is always `float` when provided and the
  default `100000` int; the typed `BacktestRequest` keeps that identity. A result carrying a
  non-finite float fails `clean`/`record_experiment` with Python's `allow_nan=False` message
  (`initial-cash nan` is covered: no experiment row, run failed). Huge integers beyond
  `serde_json`'s `u64`/`i64` are outside the CLI default domain.
- **Paper compatible shapes**: `list`, `status ID`, `export ID [--limit canonical-int]`,
  `create --start S --end E [--initial-cash float] [--source akshare|tencent]`,
  `step ID --action execute|hold --summary TEXT` (options anywhere / `=` forms; exactly the
  expected positionals and required options). `paper run`, `--`, abbreviated/unknown flags,
  non-UTF-8 args, invalid choices, non-canonical ints (`1_0`, overflow), option-like separate
  values (`-x`) and missing/extra arguments fall back to Python argparse. `--source tencent`
  is wired through `DataClientProvider`/`get_tencent_history` in production but is not covered
  offline (the app fixture transport only serves quote bytes/history mock calls).
- **Paper store-open errors**: `paper` runs through `qagent_paper::cli`; its `StoreLedger` maps
  a SQLite open failure to `错误:` via `PaperError::cli_detail`, which can differ from Python's
  `type(exc).__name__` for `sqlite3.*` classes (same class of limit as the plan wave). Normal
  store-backed successful/`ValueError` paths are golden-tested. `paper export` prints the path
  JSON-escaped; the golden harness templates both raw and JSON-escaped `{HOME}` forms.

## Reproduce

```powershell
$cargo = 'F:\环境\rust\cargo\bin\cargo.exe'
& $cargo test    --manifest-path rust\app\Cargo.toml --offline
& $cargo clippy  --manifest-path rust\app\Cargo.toml --offline --all-targets -- -D warnings
& $cargo fmt     --manifest-path rust\app\Cargo.toml -- --check
.venv\Scripts\python.exe rust\app\tests\make_plan_fixtures.py   # regenerate fixtures + golden
.venv\Scripts\python.exe rust\app\tests\make_backtest_fixtures.py
.venv\Scripts\python.exe rust\app\tests\make_paper_fixtures.py
& 'C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe' app replay . --build 'rust\app\target\debug\qagent.exe'
```

---

## Wave 2026-12-22 (late): argparse usage/error compatibility + `--` / error-before-help

### What is wired

- `units/argparse.rs` — a raw-argv prelude called from `main.rs` (`units::dispatch_argparse`)
  **before** clap/help/units. It mirrors the `argparse` structure of `src/qagent/cli.py` (root,
  11 subcommands, nested `paper`/`episode`/`memory`/`runs` actions; required option/positional
  declaration order; `choices`; `nargs="+"` for `--symbols`; flags; `--` marker; negative-number
  tokens) and prints argparse's exact stderr + exit 2 for claimed usage errors:
  `parser.format_usage()` (the usage block already stored in `help_texts.rs`, i.e. the part of
  each generated help screen before the first blank line) followed by
  `qagent [path]: error: <message>`. Error forms: invalid root/nested command or `choices`
  (e.g. `argument --lookback: invalid choice: '30' (choose from 20, 60, 120)`), missing required
  options/positionals in declaration order (`the following arguments are required: ...`),
  missing option values (`expected one argument` / `expected at least one argument`), flag
  options given an inline value (`ignored explicit argument '...'`), invalid int/float values,
  extra positionals/unknown options (`unrecognized arguments: ...` on the **root** parser like
  argparse, including `--` markers for parsers without positionals), and error-before-help shapes
  (`paper nope --help`, `ask --file --help`, `paper create -- --help`, `paper -- --help`).
- `Outcome::Help` prints the same static screen from `help_texts.rs` as `units/help.rs`
  (`write_stdout`, exit 0). `--` handling: a `--` is consumed as the end-of-options marker for
  parsers with positional actions; for parsers without positionals argparse reports it as an
  extra (`allocation -- --help` → `unrecognized arguments: -- --help`); `--help` after `--` is a
  positional (never a help request).
- Deliberately not claimed, still on Python fallback / existing path: long-option abbreviations
  (`--ca`, `--onl`, `--sym`, `--hel`), attached/short help spellings (`-hx`), short-option
  clusters, Python-only numeric spellings (`1_0`, surrounding whitespace, non-ASCII digits),
  tokens whose error needs a non-trivial Python repr, non-UTF-8 argv, and valid `--` positional
  execution forms (`review -- id`, `runs show -- --help`, `ask -- --help`); `main.rs` still
  skips clap dispatch when a help token follows `--` so those keep the original's behavior.

### New app cases (81 → 89, staged recording)

Recorded in a minimal staging repo with `rust-anything app record --inputs … --no-traps`
(original Python `prog="qagent"`, `QAGENT_HOME=rust/qa-seed`); only the 8 new case files were
merged. Hash check: all 351 pre-existing files under `rust/app-cases` are byte-identical; only
`rust-anything.json` (recorded list appended) and `rust-anything.cases.json` (new digests)
changed.

| case | covered behavior |
|---|---|
| `argparse-unknown-command` | `qagent nope` → root invalid choice, exit 2 |
| `argparse-missing-required` | `paper create --start …` → nested missing `--end`, exit 2 |
| `argparse-invalid-choice` | `backtest --lookback 30` → invalid choice with choices list, exit 2 |
| `argparse-unknown-flag` | `paper list --bogus` → root `unrecognized arguments: --bogus`, exit 2 |
| `argparse-missing-option-value` | `ask --file` → `argument --file: expected one argument`, exit 2 |
| `argparse-help-before-missing-value` | `paper create --start --help` → missing value error (help does not print), exit 2 |
| `argparse-invalid-nested-help` | `paper nope --help` → invalid nested action error before help, exit 2 |
| `argparse-double-dash-help` | `paper -- --help` → invalid choice `'--help'` after `--`, exit 2 |

### Verification (2026-12-22 late)

- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **61 passed, 0 failed** — 50 unit
  tests (4 new `units::argparse` tests: root/nested choices, required ordering, option
  values/choices/extras/`--`, help/unmodeled) + 11 integration tests (unchanged).
- `cargo clippy --all-targets --offline -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- Rust replay `app replay . --build rust\app\target\debug\qagent.exe`: **89/89 passed, fallback
  0.0% (0/89)**; Python original replay `app replay .`: **89/89 passed**.
- Offline argparse matrix (142 Python error/help forms probed through `cli.parser().parse_args`
  vs the built `qagent.exe`, stdout/stderr/exit byte-compared): **142/142 equal, 0 mismatches;
  139 claimed by Rust, 3 fallback** — the 3 are the deliberately unmodeled abbreviation forms
  (`plan --ca abc`, `plan --ca`, `backtest --sym x`); `ask -hx` is the one additional
  attached-help fallback outside the matrix. No network/model was touched.

### Remaining fallback / limits

- Abbreviations, attached help (`-hx`), short-option clusters (`-abc`), Python numeric
  spellings accepted by `float`/`int` beyond the Rust subset (`1_0`, whitespace, non-ASCII
  digits) and valid `--` positional execution forms still fall back to Python (or an existing
  Rust path). Any argparse shape the simulator does not model returns `None`.
- Help/usage text is static at the default 80-column width (same boundary as the help wave:
  `COLUMNS` override/TTY width not modeled). Usage errors are derived from the generated help
  screens; a future `cli.py` parser change requires re-running `make_help_texts.py`.
- `qagent` bare (no argv) stays with the existing `chat` rewrite; empty argv is not treated as a
  usage error. Non-UTF-8 argv falls back.

---

## Wave 2026-12-22 (final): abbreviations, attached help, Python numeric spellings, valid `--`

### What is wired

- **Long-option abbreviations** (`units/argparse.rs::resolve_option`): exact match first, then
  unambiguous prefix over the parser's declared long options plus `--help`; several candidates
  raise argparse's exact `ambiguous option: --s could match --start, --source`; option-specific
  errors use the canonical name (`plan --ca abc` → `argument --cash: invalid float value: 'abc'`);
  `--hel`/`--h`/`paper --he` print the same help screen. Valid abbreviation execution forms are
  rewritten to canonical `--name` tokens by `argparse::rewrite` (called from `main.rs` before
  clap; Python fallback still receives the original argv), so `doctor --onl`, `plan --ca 100
  --po … --fe … --mi …`, `paper create --st … --e … --so …`, etc. run in Rust.
- **Attached help / short clusters**: `-hx`, `-hfoo`, `ask -hx` etc. run argparse's help action
  (exit 0); `-h=x` is `argument -h/--help: ignored explicit argument 'x'` (exit 2); unknown
  single-dash tokens/clusters (`-x`, `-xh`) are deferred extras exactly as argparse does.
- **Python numeric spellings** (`units/pynum.rs`): `int()`/`float()` with surrounding whitespace,
  single underscores between digits, mapped Unicode decimal digits (ASCII, full-width, Arabic-
  Indic, Devanagari), `inf`/`infinity`/`nan` spellings and Python's decimal float grammar
  (rejecting `1__0`, `1_`, `1e`, hex, etc.). Used by the argparse prelude and the `plan`
  (`--cash`/`--fee-bps`/`--min-fee`/position ints), `backtest` (`--lookback`/`--top-k`/
  `--initial-cash`), `episode` (`--steps`/`--initial-cash`), `commands`/`paper` parsers;
  `paper::run` normalizes accepted numeric spellings (`1_0`, ` 5 `, `５`) before handing argv to
  `qagent_paper::cli` (whose parser only accepts ASCII/underscore/trimmed forms). Unmapped
  Unicode digit blocks and integers outside `i64` stay on fallback.
- **Valid `--` positional execution** (`main.rs` → `units::dispatch_raw` + parser updates):
  `--` is argparse's end-of-options marker; later tokens are positional literals (never options
  or help). Claimed: `runs show -- --help`, `runs show -- -x`, `memory state/delete/approve/
  reject/export/edit/add -- …` (including `--category` before `--`), `episode status/export/
  assess/run -- …`, `review -- id` / `review -- --help`, and `ask -- --help` / `ask -- -q`
  (question is the literal `--help`/`-q`; runs the normal ask path). `--` still bypasses clap so
  `--help` after it is never treated as a help request; error shapes remain claimed by the
  argparse prelude first. `paper` `--` forms (`paper status -- --help`, `paper export --limit 1
  -- id`, `paper export -- --limit`) remain Python fallback because `qagent_paper::cli` re-parses
  argv and cannot take a `-`-prefixed positional; they still produce identical output through the
  fallback.

### New app cases (89 → 97, staged recording; pre-existing 89 files byte-identical)

Recorded in a clean staging repo via `app record --inputs … --no-traps` (only new files merged;
hash check of 377 pre-existing `rust/app-cases` files: 0 changed; only `rust-anything.json` /
`rust-anything.cases.json` appended):

| case | covered behavior |
|---|---|
| `argparse-abbrev-option-error` | `plan --ca abc` → canonical `--cash` invalid float, exit 2 |
| `argparse-abbrev-missing-required` | `backtest --sym x` → `--symbols` resolves, missing `--start, --end`, exit 2 |
| `argparse-ambiguous-abbrev` | `paper create --s x --e y` → `ambiguous option: --s could match --start, --source`, exit 2 |
| `argparse-attached-help` | `-hx` → root help, exit 0 |
| `argparse-abbrev-help` | `--hel` → root help, exit 0 |
| `argparse-numeric-normalized` | `paper export <missing-32hex> --limit 1_0` → int `1_0` accepted, session unavailable, exit 1 |
| `argparse-runs-show-double-dash` | `runs show -- --help` → id literal `--help`, `运行不存在`, exit 1 |
| `argparse-doctor-abbrev` | `doctor --onl` → `--online` rewrite, doctor report, exit 1 (missing config) |

### Verification (2026-12-22 final)

- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **63 passed, 0 failed** — 52 unit
  tests (new: `units::pynum` 2, expanded `units::argparse` abbreviation/attached/numeric/rewrite
  tests, parser claim tests) + 11 integration tests (unchanged).
- `cargo clippy --offline --all-targets -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- Rust replay `app replay . --build rust\app\target\debug\qagent.exe`: **97/97 passed, fallback
  0.0% (0/97)**; Python original replay `app replay .`: **97/97 passed**. (An intermediate Rust
  replay run failed 3 `episode-run*` effects on `step_id`; root cause was the concurrent
  `qagent-episode` R1 thread-local UUID change interacting with `qagent-agent`'s scoped worker
  thread. The lead fixed `qagent-agent::run_research` to run on the caller thread outside an
  existing Tokio runtime; rebuilding then gave 97/97. This wave did not modify those crates.)
- Remaining-forms probe (38 Python↔Rust cases this wave): **33 byte-equal Rust-claimed**, 2
  Rust-claimed with dynamic fields (network-dependent `plan --cash 1_0`; random run id in
  `ask -- --help`), **3 fallback** (`paper` `--` forms, output identical via Python), 0 semantic
  contradictions. Earlier 142-form error/help matrix remains covered by the 8 argparse app
  cases, unit tests and 97/97 replay.

### Remaining fallback / limits

- `paper` `--` positional forms (see above); unmapped Unicode digit blocks (e.g. mathematical
  bold digits), integers beyond `i64` for argparse int options, non-UTF-8 argv, and error
  values needing a non-trivial Python `repr` (quotes/backslashes/control chars) stay on Python.
- `plan --cash 1_0` and similar accepted numeric forms execute the real data path; only their
  argparse conversion is unit/matrix-tested (network output is not app-cased offline).
- Help/usage remains the static default 80-column screen (`COLUMNS`/TTY width not modelled).
- `--` after a bare root `-- allocation` goes through `dispatch_raw` and runs Rust allocation;
  exotic root-level `--` combinations not listed above fall back.

---

## Wave 2026-12-23: `paper` `--` positional forms + repeatable replay script

### `paper --` (status/export)

- Probe (Python `paper` CLI): `paper status -- --help` → `错误: Invalid paper session ID`
  (exit 1); `paper export -- --limit` → same; `paper export --limit 1 -- ID` → ID `ID` (dash-less
  IDs reach `_path` validation → `Invalid paper session ID`; a valid 32-hex ID → `Paper session
  unavailable or invalid`); `paper export --limit=1 -- ID` same. Trailing `--` after a completed
  positional/options (`paper export ID --limit 1 --`, `paper step … --`, `paper run … --`) is an
  argparse quirk that errors (`unrecognized arguments: --`, exit 2), while `paper status ID --`
  succeeds; those trailing shapes stay on the Python fallback (identical output).
- Wiring in `units/paper.rs`: `validate_status` claims `status -- ID` (any literal ID after
  `--`); `validate_export` claims `[--limit N] [--limit=N] -- ID` and treats tokens after `--`
  as positional literals. `paper::run` detects a `-`-prefixed literal ID after `--` and prints
  `错误: Invalid paper session ID` directly (exit 1) — `qagent_paper::cli` re-parses argv with no
  `--`/`-`-positional support, so the app layer strips the marker and rejects only the
  unrepresentable `-`-prefixed IDs; no `qagent-paper` crate change. Valid dash-less IDs are
  normalized (`--` removed) and dispatched through `qagent_paper::cli` unchanged
  (`paper export --limit 1 -- 000…` → `Paper session unavailable or invalid`).
- `paper step -- …` / `paper run -- …` remain fallback: qagent-paper's lock error wording for a
  missing `paper/` directory differs from Python's `[Errno 2]` text, and the run path has its own
  runner; keeping them on Python preserves byte-identical errors. Multi-ID/extra shapes after
  `--` are already claimed as argparse `unrecognized arguments` by the prelude.
- New app cases (staged recording, 97 → 101): `paper-status-double-dash`,
  `paper-export-double-dash-limit`, `paper-export-double-dash-id`,
  `paper-export-double-dash-invalid`. Hash check: all 401 pre-existing `rust/app-cases` files
  byte-identical; only the two JSON indexes appended.

### Repeatable replay entry point

- `scripts/replay-app-cases.ps1` (PowerShell 7/pwsh): resolves the repo from `$PSScriptRoot`,
  reads `rust/app-cases/rust-anything.json` (recorded count + checks every `.toml` exists),
  auto-locates `rust-anything.exe` (`-RustAnything`, `RUST_ANYTHING_EXE`, `Get-Command`, npm
  global `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe`,
  `%APPDATA%\npm`), auto-locates cargo (`-Cargo`, `F:\环境\rust\cargo\bin\cargo.exe`, PATH),
  builds `rust/app` debug (`cargo build --offline --bin qagent`; `-Online` omits `--offline`,
  `-NoBuild`/`-Build` reuse a binary), runs the Rust replay and prints the report tail. With
  `-Python` it runs the original Python replay first and the Rust replay second so
  `replay-report.md` ends with the Rust fallback rate. Exit code is non-zero if any replay
  fails. The rust-anything tool and recorded cases are not modified.
  Usage: `pwsh -File scripts\replay-app-cases.ps1` / `pwsh -File scripts\replay-app-cases.ps1 -Python`.
  In this wave the 101-case dual run was invoked through that script (see verification below).

### Verification (2026-12-23)

- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **63 passed, 0 failed** — 52 unit
  tests (4 `units::argparse`, 2 `units::pynum`, parser claim tests incl. `paper` `--` status/
  export shapes and trailing-`--` fallbacks) + 11 integration tests (unchanged).
- `cargo clippy --offline --all-targets -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- `pwsh -NoProfile -File scripts\replay-app-cases.ps1 -Python`: **Python 101/101 passed; Rust
  101/101 passed, fallback 0.0% (0/101)**, script exit 0. `rust/app-cases/replay-report.md` ends
  with the Rust result (101/101, fallback 0.0%).
- `paper --` probe (16 Python↔Rust forms): **10 Rust-claimed byte-equal** (`status -- --help`,
  `status -- -`, `status -- 000…`, `export -- --limit`, `export --limit 1 -- 000…`, `-- id`,
  `-- --help`, `-- -`, `--limit=1 -- 000…`, `export -- --limit 000…`), **6 fallback** (trailing
  `--` after positional/options and `step`/`run --`; identical output via Python; the step error
  differs only by the temp home path). All existing 101 cases unchanged by the paper patch.

---

## Wave 2026-12-22: `episode create` / `episode run` wired through the real agent bridge

Status: wired into `rust/app` and covered by two offline app cases. This is the happy-path
integration; the negative paths from `rust/qagent-episode/REVIEW-3.md` (N1 review-not-saved
status, N2/N3 timestamp grammar) are owned by the `qagent-agent`/`qagent-episode` fix wave and
are not claimed here. No commits/pushes by this wave.

### What is wired

- `episode create`: `units/episode.rs` parses the argparse shapes (`--start`, `--end`,
  `--symbols` 1.., `--initial-cash`, `--source akshare|tencent`, `--event`, `--hypothesis`,
  `--source-packet`), mirrors `cli.py` order (open `Store(home)`, resolve/read the source packet
  with the 2 MB bound, `store.create_run("trade research episode creation", "episode_create")`,
  then `qagent_episode::episode::create_episode_with_id` over `DataClientProvider`), appends
  `creation_run_id`, persists `clean(result)` as `completed`, or `{"error", "start", "end",
  "symbols", "source"}` as `failed`, then prints `output(result)` and exits 1 only for
  `partial`/`failed`.
- `episode run ID --steps N [--stream] [--continue-after-partial]`: `run_episode_cli` opens one
  fixture-deterministic / real SQLite `Store`, builds `qagent_integration::EpisodeAgentBridge`
  from `load_default_protocol`, and calls `qagent_episode::run_episode` with `AppRunnerBackend`:
  each backend turn invokes the real `qagent_agent::run_research` over that shared `Store`, with
  `EpisodeBridge`, `model`/`client`/`stream`/`on_progress` passthrough (the runner's callback is
  taken and returned like `qagent-integration`), and the fixture `ScriptedModelClient` only when
  `QAGENT_APP_FIXTURE.model_responses` is non-empty. `client_is_openai` is set for the fixture
  stand-in so `generation.model_run` stays true, matching Python's owned-client flag; production
  (`client=None`) resolves `client_from_env`/`model_config` inside `run_research`.
- `fixture.rs`: `episode_ids` (episode id + `decide_episode` step ids; `qagent-episode` gained
  the minimal `create_episode_with_id` / uuid-sequence fixture seam, random `uuid4` when unset)
  and `episode_sources` (offline evidence archive equivalent to `--source-packet`); data and
  clock reuse `build_client`/`FixedClock(fixture.now)`.
- `scripts/record_original.py`: only when the fixture carries `episode_ids`/`episode_sources`,
  patches `episode.uuid` (sequence), `episode.datetime` (fixture `now`) and
  `episode._source_snapshot` (fixture sources when no `--source-packet`); unset fixtures and the
  old 61 cases are unaffected. `scripts/app_db_reset.py` seeds `../qhome/episodes/<id>.json` from
  the fixture's `episode_seed` (run case).
- `scripts/app_db_dump.py`: for run rows that carry `memory_exports`, normalizes the absolute
  temporary fixture home prefix to `{HOME}` in `memory_exports.json/text` and the wall-clock
  `working_memory.updated_at` to `{TS}`; everything else in the dump stays byte-exact (no JSON
  re-serialization). This is what makes the `episode run` DB effect deterministic across record
  and replay: the fixture paths/step ids are pinned, while `qagent-memory` stamps are wall clock.

### New app cases

- `episode-create-fixture` (`QAGENT_HOME=../qhome`, `--source akshare --start 2026-04-13 --end
  2026-04-17`): 67-session synthetic history/calendar + fixture `episode_sources`, pinned
  `episode_ids`/store clock; DB effect verifies the `episode_create` run row and snapshot id.
- `episode-run-fixture` (`--steps 1`): seeded 5-session episode
  `e2000000000000000000000000000002` (original `create_episode` API), scripted model calls
  `episode_observe`/`episode_search`/`episode_analyze`/`episode_decide` (buy 0.25) then a final
  answer; DB effect verifies the run row/events (pinned run id `run-episode-run-1`, step id
  `e2000...`, 4 tools, audit/generation) and normalized `memory_exports` paths.
- `episode-run-review-text-only` (`--steps 1` on a completed 1-session episode
  `e4000...0004`, seeded via the original API with one wait decision, no review): the scripted
  review turn returns text only and never calls `episode_submit_review`. Output is batch
  `status=partial`, `episode_status=completed`, one `review` run with `status=partial`,
  `errors=["结果与反事实复盘尚未完整保存。"]`, exit 1 — the N1 shared-failures path.
- `episode-run-zero-decision-text-only` (`--steps 1` on the active `e2000...0002` seed): the
  scripted decision turn returns text only and never calls `episode_decide`. Output is batch
  `status=partial`, `episode_status=active`, `generated_steps=0`, `errors=["本轮未执行新决策，
  保留调查和失败，停止自动推进。"]`, decision run `partial`, exit 1.
- `episode-create-invalid-cash` (`--initial-cash 0`): fails before any data/calendar call;
  stdout empty, stderr `错误: initial_cash must be positive and at most 1000000000`, exit 1;
  DB effect shows the `episode_create` run row `failed` with
  `{"error":"ValueError","start","end","symbols":["510300"],"source":"akshare"}`.
- All five cases were recorded in staging with `record_original.py`; only the new files were
  merged into `rust/app-cases` (the pre-existing 63 case files remain byte-identical).

### Verification (2026-12-22)

- `app replay --build rust\app\target\debug\qagent.exe`: **66/66 passed, fallback 0.0%
  (0/66)**. Original Python replay (no `--build`): **66/66 passed**.
- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **53 passed** (42 unit + 11
  integration); clippy clean; fmt clean (numbers from the run in this wave).
- N1 fix from the concurrent `qagent-agent`/`qagent-integration` wave (`EpisodeBridge::render_run`
  now receives `&mut failures`, so episode gaps reach the agent and turn the run `partial`) is
  present in this build's dependency tree: `qagent-integration` tests are **2 passed**
  (`missing_review_submission_propagates_gap_and_marks_partial` plus the full e2e) and the two
  app negative cases (`review-text-only`, `zero-decision-text-only`) match Python byte-for-byte
  (stdout/stderr/exit/DB effect).

### Declared limits / not covered

- Production `episode create` over real AKShare/Tencent (`get_calendar`/`get_history`/
  `get_tencent_history`) and production `episode run` over a real OpenAI-compatible client
  (`client=None` → `client_from_env`) are compile-checked only; no network/live model was used.
  Offline cases cover `--source akshare` over the fixture `DataClient` and the scripted client.
- `--stream` is passed through to `run_research`; only non-streaming scripted responses are in
  the offline fixture/case (streaming remains covered by `qagent-llm`/`qagent-agent` suites).
- `--source-packet` files: existing regular files with valid JSON and ≤2 MB are claimed; an
  unresolvable path, unreadable file or invalid JSON returns `None` before side effects and
  falls back to Python for its exact `FileNotFoundError`/`JSONDecodeError` text; >2 MB is
  rejected in Rust with `来源包超过大小上限` before creating the run row.
- Argparse-owned shapes (missing/extra options, unknown/abbreviated flags, `--`, help,
  non-UTF-8, non-finite `--initial-cash`, invalid `--source` choice) stay on the original CLI.
- `episode run` still has no app case for a model error, a decision rejected because price/
  metric data is unavailable, `--continue-after-partial`, `--stream`, or a *successful* review
  submission; the added review case only covers the unsubmitted-review (N1 partial) path.
- The fixture uuid/datetime/source patches are deterministic test seams, not the real clock/
  network/evidence archive baseline; `load_default_protocol` relies on the repo/debug resource
  layout (release packaging untested, see REVIEW-3 N10).

Reproduce:

```powershell
$cargo = 'F:\环境\rust\cargo\bin\cargo.exe'
& $cargo test    --manifest-path rust\app\Cargo.toml --offline
& $cargo clippy  --manifest-path rust\app\Cargo.toml --offline --all-targets -- -D warnings
& $cargo fmt     --manifest-path rust\app\Cargo.toml -- --check
& 'C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe' app replay . --build 'rust\app\target\debug\qagent.exe'
& 'C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe' app replay .
```

---

## Wave 2026-12-22 (later): `paper run` wired through the real paper-mode agent loop

Status: `paper run ID [--steps N]` is now answered by Rust; `paper list/status/export/create/
step` are unchanged. No commit/push by this wave.

### What is wired

- `units/paper.rs`: `parse` claims only `run ID` plus optional `--steps` with a canonical ASCII
  integer (any option order, `=` form; missing/extra args, unknown/abbreviated flags, `--`,
  non-canonical ints such as `1_0`/`1.5` and negative/overflow forms stay with argparse). The
  handler opens the shared real SQLite `Store` (`fixture::open_store` in fixture mode, with the
  same pinned run-id/clock hooks as the paper-creation cases), then runs
  `qagent_paper::runner::run_session` with `AppPaperBackend`:
  - `status_session` is the real `qagent_paper::status_session(home, id)`;
  - `run_research` calls the real `qagent_agent::run_research` with
    `paper_session_id=Some(session_id)` (paper mode: `paper_observe`/`paper_step` bound to the
    session, `BuiltinDispatcher::paper_default`), the shared store, and either the fixture
    `ScriptedModelClient` (`model_responses`) or no client (production `client_from_env` /
    `model_config` resolved inside `run_research`). `client_is_openai` mirrors the fixture
    stand-in; the CLI passes no `on_progress`/`client`/`model` (same as Python).
  - `run_session` supplies all orchestration: `1..150` validation before I/O, completed
    short-circuit, "did not advance" / "run incomplete" errors, result key order
    (`status`, `session_id`, `requested_steps`, `generated_steps`, `runs`, `errors`,
    `account`), and account snapshot at the end.
- Output is the cleaned pretty JSON (`render_output`) and exit 1 only for result `status`
  `partial`/`failed`; errors use the existing `错误: <clean(paper.cli_detail)>` path (e.g.
  invalid/missing session id, steps out of range).
- `scripts/app_db_reset.py`: fixture `paper_seed` + `paper_session_id` seeds
  `../qhome/paper/<id>.json` before the case (mirrors `episode_seed`). `record_original.py`'s
  existing `paper_session_id`/`model_responses`/store seams are reused unchanged.

### New app case and numbers

- `paper-run-fixture`: `paper run 0a000000000000000000000000000001 --steps 1` on the seeded
  active state from `paper-step-execute.in` (planned 5 sessions, cursor 0); pinned run id
  `run-paper-run-1`; scripted model calls `paper_observe` + `paper_step execute` then gives a
  final answer. Output is the completed run-session report (`generated_steps=1`,
  `runs=[{run_id, status: completed}]`, account after one step), exit 0. The DB dump effect
  verifies the run/event rows, paper state file, `memory/` export and normalized
  `memory_exports`/`updated_at`; no `[..]` noise wildcards (`wild: []`).
- Total cases: **67** (`episode-*`, `paper-*`, old 61 unchanged); the pre-existing 66 case
  files are byte-identical (hash check 0 diffs).
- `app replay --build rust\app\target\debug\qagent.exe`: **67/67 passed, fallback 0.0% (0/67)**;
  original Python replay (no `--build`): **67/67 passed**.
- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **53 passed, 0 failed** (42 unit +
  11 integration; `paper.rs` unit tests cover the new claimed/unclaimed `run` shapes); clippy
  `-D warnings` clean; fmt clean.

### Declared limits / not covered

- Only `--steps 1` on a seeded active session is app-cased. `--steps` >1, `hold`, the
  "agent did not advance" error, "paper step saved but run incomplete" (`partial` exit 1),
  invalid `steps` (0/151), completed-session short-circuit, and invalid/missing session ids
  are covered structurally by `qagent-paper`'s runner tests / `run_session`, not by an app
  case.
- Production `paper run` (`client=None` → `client_from_env`/real OpenAI-compatible gateway) is
  compile-checked only; no network/model was used. Fixture mode injects `ScriptedModelClient`
  and deeper `model_responses`; model events/streaming are not printed by `paper run` in the
  original CLI and are not app-cased.
- `paper run` requires an existing seeded/created session state under `QAGENT_HOME/paper/`; it
  does not create one (same as Python).

---

## Wave 2026-12-22 (follow-up): three more episode/paper app cases (67 → 70)

- `paper-run-steps2-fixture`: `paper run 0a...0001 --steps 2` with the same seeded active paper
  account; four scripted responses = two turns of (`paper_observe` + `paper_step` execute/hold,
  then final text). Pinned run ids `run-paper-run-2a`/`run-paper-run-2b`; output
  `status=completed`, `generated_steps=2`, two completed runs, account after two steps, exit 0.
  Python/Rust stdout/stderr/exit/DB effect/state files byte-equal.
- `episode-run-review-success`: completed `e4000...0004` seed (one wait step, no review);
  scripted review turn calls `episode_outcome` then `episode_submit_review` (one
  `decision_reviews` entry matching the seed step id `e4000...0005`, two counterfactuals), then
  final text. Output `status=completed`, `episode_status=completed`, one `review` run
  completed, `generated_steps=0`, exit 0; `assessment.checks.review_recorded=true`.
- `episode-run-continue-after-partial`: active `e2000...0002` seed; turn 1 calls
  `episode_observe`, an unknown `episode_bogus` tool (recorded failure), `episode_search`,
  `episode_analyze`, `episode_decide` buy 0.25 → run 1 `partial`; `--continue-after-partial`
  proceeds to turn 2 (`episode_observe/search/analyze` + `episode_decide` hold at as_of
  2026-04-13) → run 2 `completed`; batch `status=partial`, `generated_steps=2`,
  `runs=[partial, completed]`, `errors=["决策已执行并保存，但运行含缺口；已推进日不会重做。"]`,
  exit 1. Pinned run ids `run-episode-continue-1/2` and step ids `e5000...0005/0006`.
- `scripts/app_db_reset.py` now seeds the episode state under the state's own `episode_id`
  when present (falling back to `episode_ids[0]`); this lets `episode_ids` carry only the
  `decide_episode` step-uuid sequence while the seeded episode id differs
  (`--continue-after-partial` uses step ids `e5000...` on the `e2000...` seed). Existing
  episode/paper seeds keep the previous effective filename.
- **`episode run --stream` skipped**: `scripts/record_original.py`'s FakeClient only implements
  non-streaming `chat.completions.create`; `agent.streamed_message` consumes a streaming chunk
  iterator (SSE/`stream=True`), and the Rust fixture parser only produces non-streaming
  `ScriptedResponse::Message`. Supporting it would need a new FakeClient streaming seam in the
  recording script plus a `model_responses` stream format in `fixture.rs` (not added here; no
  stable stream fixture without those). Streaming stays covered by `qagent-llm`/`qagent-agent`
  tests, not by an app case.
- Total: **70** cases; pre-existing 67 case files are byte-identical (hash check 0 diffs).
  Rust replay **70/70 passed, fallback 0.0% (0/70)**; Python replay **70/70 passed**;
  `cargo test --manifest-path rust/app/Cargo.toml --offline` **53 passed**; clippy/fmt clean.
- Remaining: `episode run --stream` (above), successful submit_review for a multi-step/completed
  trade lifecycle with fills, `paper run` partial/error/hold-only/step-incomplete paths, and
  real production network/model paths remain uncovered by app cases.

---

## Wave 2026-12-22 (later): `--help`/`-h` and `doctor --online`

### What is wired

- `-h` / `--help` (`units/help.rs` + `units/help_texts.rs`): print the original argparse help
  screen and exit 0 for the root CLI, all 11 top-level subcommands and every nested
  paper/episode/memory/runs action (34 screens). The text is generated from the ORIGINAL
  `argparse` parser by `rust/app/tests/make_help_texts.py` (`format_help()` at the default
  80-column width, one trailing newline removed; `write_stdout` adds the platform newline).
  `help::dispatch` runs before the command parsers and resolves the parser path from the tokens
  before the first `-h`/`--help`:
  - `qagent --help`, `qagent -h`, `qagent --help <cmd>`, `qagent <cmd> --help`, nested
    `qagent paper create --help`, and help after positionals/flags/unknown flags
    (`ask q --help`, `paper create --start x --help`, `paper --bad create --help`,
    `chat --plain --help`, `episode run x --help`, `memory approve x --help`,
    `runs show x --help`) print the same screen as Python; `-h` before a subcommand prints the
    root screen like argparse.
  - Stays on the Python fallback (argparse's own usage errors / non-help behavior):
    `--` before help (`ask -- --help`), a value-taking option immediately missing its value
    (`ask --file --help`, `paper create --start --help`, `--portfolio --bad --help`), invalid
    nested actions (`paper nope --help`, `runs nope --help`), non-help shapes and help tokens
    inside option values/inline forms. `main.rs` rejects dispatch when a `--` precedes a help
    token (clap would otherwise strip `--` and misread `--help` as a flag).
- `doctor --online` (`units/doctor.rs`): claims `--online` (repeated `--online` accepted like
  argparse `store_true`; `--onl`/`--online=1`/extra positionals fall back). After printing the
  configuration report: if any of `LLM_BASE_URL`/`LLM_MODEL`/`LLM_API_KEY` is absent it still
  exits 1 without constructing a client (same as `doctor`); otherwise it calls
  `qagent_llm::client_from_env()` (production) or, only when `QAGENT_APP_FIXTURE` carries
  `model_responses`, a `ScriptedModelClient` (offline), runs
  `qagent_llm::probe_tools` (`capability_probe`, `tool_choice=auto`, `max_tokens=4096`) on a
  current-thread Tokio runtime (`tokio` `rt`+`time` added to the app manifest), closes the
  client, prints `工具调用能力验证成功。` and exits 0. `client_from_env` and probe errors use
  `错误: <clean(model_error_detail)>` (exit 1) with the config report already on stdout.
- `scripts/record_original.py`: when a fixture has `model_responses`, it now also patches
  `cli.client_from_env` (the name `cli.doctor(online=True)` calls directly) with the same
  offline FakeClient; `agent.client_from_env` stays patched for `ask`/`chat`/`episode run`/
  `paper run`. Non-fixture/doctor-offline recordings are unaffected.

### New app cases (70 → 77)

| case | covered behavior |
|---|---|
| `help-root` | `--help` root screen, exit 0 |
| `help-paper-create` | nested `paper create --help`, exit 0 |
| `help-doctor` | `doctor --help`, exit 0 |
| `doctor-online-fixture` | complete env config + fixture `ScriptedModelClient` probe success: config report + `工具调用能力验证成功。`, exit 0 (no network/model) |
| `doctor-online-probe-fail-fixture` | fixture replies with plain text (no `capability_probe`): config report, stderr `错误: 模型未通过工具调用能力检查`, exit 1 |
| `doctor-online-missing-config` | `--online` with missing API key: report only, exit 1, no client/probe |
| `doctor-online-bad-url` | complete env with non-loopback `http://` base URL: report + `client_from_env` error `LLM_BASE_URL 须为…`, exit 1, no network |

All 7 were probed Python↔Rust (stdout/stderr/exit equal) and recorded in staging; only the new
files were merged. The pre-existing 70 case files are byte-identical (hash check 0 diffs); all
new entries have `wild: []`.

### Verification (2026-12-22)

- Rust replay `app replay . --build rust\app\target\debug\qagent.exe`: **77/77 passed, fallback
  0.0% (0/77)**; Python replay `app replay .`: **77/77 passed**.
- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **57 passed, 0 failed** (46 unit +
  11 integration; new unit tests: help path resolution / argparse error shapes / dispatch,
  generated help table reachability, doctor offline+online claim shapes).
- `cargo clippy --all-targets --offline -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- No network and no real model were used. `doctor --online` production path is exercised only
  through `client_from_env` validation errors; the probe itself runs against the fixture
  `ScriptedModelClient`.

### Declared limits / not covered

- Help text is static at argparse's default 80-column layout. If a caller sets `COLUMNS` (or a
  real tty with a different width) Python argparse re-wraps its help while the Rust path prints
  the stored 80-column screen; app cases run with the default width (no `COLUMNS`) and compare
  exactly. `-h`/`--help` inside attached/abbreviated forms, unknown top-level commands, and
  argparse usage-error shapes remain Python fallback.
- `doctor --online` production probe (real loopback/HTTPS gateway, TLS, timeouts, close error
  overriding a probe error) is not app-cased; only config presence, `client_from_env`
  validation error, and scripted probe success/failure are. The fixture injects the client only
  under `QAGENT_APP_FIXTURE`; production still uses `qagent_llm::client_from_env()` unchanged.
- Regenerating `help_texts.rs` requires running `cargo fmt` afterwards for `fmt --check` to
  match the script's unformatted match arms.

---

## Wave 2026-12-22 (night): `chat` without `--plain` (approved TUI deviation) + `episode run --stream`

### `chat` without `--plain` / bare `qagent`

- `units/ask.rs::parse` now claims `chat` with or without `--plain` (and a bare `qagent` with no
  argv, which `cli.main` rewrites to `["chat"]`). `chat --plain` keeps its existing behavior;
  argparse-owned shapes (positionals/unknown flags/missing option values/`--`/non-empty root
  argv such as `qagent --plain`) still fall back to Python.
- **Approved deviation**: Textual `tui.ResearchApp` is not ported (ADR-001). Python selects
  the TUI only when `chat` has no `--plain` and both stdin/stdout are TTYs; in every other case
  it runs the plain line loop. Rust always runs that same plain loop (`/help`, `/portfolio`,
  `/sessions`, `/context`, `/state`, `/memory`, `/approve`, `/reject`, `/thinking`, `/open`,
  `/resume`, `/new`, `/exit`, plus the per-turn `run_research` report/run output and fixtures).
  With piped stdin this is byte-identical to Python's non-TTY branch; on a TTY the same loop
  starts immediately instead of launching the TUI. A future ADR amendment should record this
  as the accepted "TUI removed, plain loop on TTY" behavior.
- New cases (piped stdin, `QAGENT_HOME=../qhome`):
  - `chat-no-plain-help-exit` (`chat`, stdin `/help\n/exit\n`): banner + model line + help, exit 0.
  - `chat-default-empty-help-exit` (bare `qagent`, same stdin): argparse's default `chat` path.
  - `chat-no-plain-ask` (`chat`, stdin `你好\n/exit\n`, fixture `model_responses`):
    one full research turn (`run-chat-noplain-1` got the plain reply "你好，我是离线助手。" and
    reasoning line; an empty session line at `/exit`), report/run line on stdout, memory export
    and DB effect normalized like the other fixture cases.
  Python↔Rust stdout/stderr/exit/DB effect/state-file sets were probed equal before recording;
  all three entries have `wild: []`.

### `episode run --stream` fixture seam and case

- `scripts/record_original.py` `FakeClient.create(stream=True)` now returns a `FakeStream` over
  the fixture item's `stream.chunks` (iterable + `close()`), so Python's real
  `agent.streamed_message` accumulates `delta.content`/`reasoning_content`/`tool_calls` exactly
  as with an OpenAI SSE stream.
- `rust/app/src/units/fixture.rs` parses a new `model_responses` item shape:
  `{"stream": {"events": [{"kind": "stream"|"tokens", "value": ...}, ...], "message":
  {"content", "reasoning_content", "tool_calls"}}}` → `ScriptedResponse::Stream` for
  `ScriptedModelClient::streamed_message` (which emits the events and returns `message`).
  `chunks` and `events`/`message` live in the same fixture item so both sides consume one list.
- New case `episode-run-stream-fixture`: `episode run e2000...0002 --steps 1 --stream` on the
  active seed; three streamed turns (`episode_observe`+`episode_search`+`episode_analyze` with
  tool-call deltas, `episode_decide` buy 0.25, then a two-chunk final text). Pinned run id
  `run-episode-stream-1`, step id `e7000...0007`; output/state/DB effect/text
  (`status=completed`, `generated_steps=1`, one decision run, 4 tools, audit) match Python
  byte-for-byte. The episode CLI does not expose `on_progress`, so stream preview events are
  not printed; the fixture's `events` mirror the terminal preview/tokens sequence, and
  `token_usage` stays empty on both sides (no usage chunk in this case).

### Verification (2026-12-22 night)

- Rust replay `app replay . --build rust\app\target\debug\qagent.exe`: **81/81 passed, fallback
  0.0% (0/81)**; Python replay `app replay .`: **81/81 passed**.
- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **57 passed, 0 failed** (46 unit +
  11 integration; the ask unit test now covers `chat`/bare-`qagent` claims and keeps
  `chat` positional/flag-error shapes on Python); clippy `-D warnings` clean; fmt clean.
- Total cases 81: pre-existing 80 case files are byte-identical (hash check 0 diffs); new
  cases are the 3 chat ones and `episode-run-stream-fixture`, all `wild: []`.

### Declared limits / not covered

- TTY interaction (prompt rendering, Ctrl+C/Ctrl+D, console encoding) is not app-cased; only
  piped stdin is recorded. The TUI itself is still not ported, so TTY `chat` differs from
  Python by design (approved deviation; see above).
- Streaming is app-cased only for one `episode run --steps 1 --stream` turn sequence with full
  tool-call deltas in a single chunk and empty usage. Incremental tool-call argument fragments
  across chunks, multiple usage chunks, cancellation/truncation (`finish_reason` missing),
  stream `ask`/`chat` (non-streaming) and `paper run` (no `--stream` flag) remain covered by
  `qagent-agent`/`qagent-llm` tests rather than app cases.
- `chat` with a TTY still prints the plain banner/prompt rather than the TUI; real production
  model/network paths remain untested (fixture client only).

---

## Wave 2026-12-20: `episode status|export|assess`, `ask`, `chat --plain`, `doctor`

Status: wired into the Rust front door; golden-tested against the original Python CLI. The
original Python source and the other crates are untouched; no commits/pushes were made.

### What is wired

| Command | Rust path |
|---|---|
| `episode status ID` | `units/episode.rs` → `qagent_episode::observe_episode` (plus the original's `Store(home)` open order) |
| `episode export ID` | `qagent_episode::export_episode` → `episode_exports/<id>.json/.md/-assessment.json` |
| `episode assess ID` | `qagent_episode::episode_trajectory` → `qagent_episode::assess_episode(..., None)` |
| `ask QUESTION [--file F]... [--no-thinking] [--portfolio JSON]` | `units/ask.rs` → `qagent_agent::run_research` + `BuiltinDispatcher::live` + `qagent_llm` model config/client; `write_report` writes `reports/<run_id>.md` (Windows CRLF text bytes) and prints the cleaned report, `运行: id \| status \| path`, memory warnings |
| `chat --plain [--file F]... [--no-thinking] [--portfolio JSON]` | same turn path plus the original plain line loop (`/help`, `/portfolio [JSON\|clear]`, `/sessions`, `/context`, `/state`, `/memory`, `/approve`, `/reject`, `/thinking on\|off`, `/open`, `/resume`, `/new`, `/exit`) over the real `Store` and `QAGENT_HOME` |
| `doctor` | `units/doctor.rs` → `qagent_llm::model_config(SystemConfigSource)`; prints the cleaned JSON report (`python`, `configuration_present`, `configuration_source`, `model`); exit 1 when any of `LLM_BASE_URL`/`LLM_MODEL`/`LLM_API_KEY` is absent; never constructs a client or prints a key |

Error text follows `cli.main`: `错误: <clean(detail)>` on stderr with exit 1 (`detail` = message
for `ValueError`/`FileNotFoundError`/JSON/Unicode-decode subclasses, otherwise the class
basename); `chat --plain` returns 0 at `/exit`/EOF regardless of individual turn status, `ask`
returns 1 unless the run is `completed`; episode commands return 1 for `partial`/`failed`
results or errors and 0 for `active`/`completed`/assess/export.

New/changed files under `rust/app`:

- `src/units/episode.rs`, `src/units/doctor.rs`, `src/units/ask.rs` (new); `src/units/mod.rs`
  dispatch; `src/units/home.rs` (`resolve_strict` for `--file`); `src/units/fixture.rs`
  (`model_responses`); `src/units/output.rs` (`render_pretty`); `src/units/plan.rs`
  (`text_file_bytes`/`io_error` shared); `Cargo.toml`/`Cargo.lock` add `qagent-agent`,
  `qagent-episode`, `qagent-llm`.
- `tests/make_episode_fixtures.py` — creates `state-active.json` (67-session synthetic history,
  pinned clock/uuid, empty sources, explicit opportunity) and `state-completed.json` (one
  original `decide_episode` wait step) with the ORIGINAL `qagent.episode` API; runs the original
  `qagent.cli.main` for 15 cases and records stdout/stderr/exit code/export files.
  Fixtures: `tests/fixtures/episode-commands/`; golden: `tests/golden/episode-commands.json`.
- `tests/episode_commands.rs` — 1 test: 15 cases (5 status / 5 export / 5 assess; invalid ID,
  valid-format missing, active, completed, tampered state), comparing stdout/stderr bytes, exit
  code, `episode_exports/*` bytes, read-only state files unchanged, and empty fallback log.
- `tests/make_agent_fixtures.py` — builds `QAGENT_APP_FIXTURE` documents with
  `model_responses` (raw non-streaming bodies), pinned store ids/timestamps, a seeded
  `seed.db` (old run + two pending memories), config/evidence files, and runs the ORIGINAL CLI
  for 20 cases. `qagent.agent.client_from_env` is patched to one shared offline FakeClient per
  CLI invocation (queue consumed across chat turns); empty `model_responses` keeps the real
  missing-config path. `qagent.store.uuid4`/`_now` are patched. Doctor cases use real
  `model_config()` with controlled `LLM_*`/`QAGENT_CONFIG`. Fixtures:
  `tests/fixtures/agent-commands/`; golden: `tests/golden/agent-commands.json`.
- `tests/agent_commands.rs` — 1 test: 20 cases (8 ask / 5 chat / 7 doctor: plain reply,
  structured report with `--no-thinking`, model `ValueError`, missing model config, explicit
  portfolio, authorized `--file`, invalid portfolio, empty question, full plain-chat command
  loop, chat model error, seeded `/open`/`/resume`/`/approve`/`/reject`, `/open` missing,
  invalid initial `--portfolio`, doctor missing/env/config/partial/invalid/non-object/no-key).
  Compares stdout/stderr bytes, exit code, `reports/*.md` bytes, `memory/*.{json,md}` bytes,
  full stored run rows, and empty fallback log.

### Verification numbers (2026-12-20, Windows x64, cargo 1.99.1)

- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **50 passed, 0 failed, 0 ignored**
  — 40 unit tests (`src/`), 10 integration tests (`agent_commands` 1, `backtest_commands` 2,
  `episode_commands` 1, `paper_commands` 2, `plan_commands` 2, `store_commands` 2).
- Episode golden: **15/15** byte-equal — 9 error cases (invalid ID, valid-format missing, bad
  state × `status`/`export`/`assess`) and 6 success cases (active + completed ×
  `status`/`export`/`assess`); golden 64,807 bytes; state fixtures `state-active.json` 4,113 B,
  `state-completed.json` 7,765 B, `bad-state.json` 65 B.
- Agent golden: **20/20** byte-equal after normalizing temp-home paths (`{HOME}`), wall-clock
  memory timestamps (`{TS}`), and the prompt character count in `[请求 N] 消息 … 字符`
  (`{CHARS}`, because it includes the absolute `--file` path / temp-home length). 8 ask, 5 chat,
  7 doctor; 20 cases, 158,375 bytes, seed DB 69,632 bytes.
- `cargo clippy --manifest-path rust/app/Cargo.toml --offline --all-targets -- -D warnings`:
  clean (0 warnings).
- `cargo fmt --manifest-path rust/app/Cargo.toml -- --check`: clean.
- `app replay` (7 recorded cases, build `rust\app\target\debug\qagent.exe`): **7/7 passed,
  fallback 0.0% (0/7)** — `episode-status-missing` is now answered by Rust (`错误: Invalid
  episode ID`, exit 1); no recorded case was changed. Previously 7/7 with 14.3% (1/7) fallback.
- No live model, network, or Python was used by the Rust tests. `doctor --online` is not
  claimed.

### Remaining fallback (verified shapes, fallback log line written and original runs)

- `episode create` / `episode run` (market-data creation and the agent/episode bridge);
  malformed/abbreviated episode shapes and `--`.
- `chat` without `--plain` (interactive TUI or piped default plain loop) and bare `qagent`;
  `chat --plain` with extra positionals/unknown/abbreviated flags.
- `doctor --online`; `doctor` with arguments/abbreviations.
- `ask`/`chat --plain`/`episode` argparse-owned shapes: missing/extra positionals, unknown or
  abbreviated options, `--`, help flags, non-UTF-8 args.
- `ask`/`chat --plain` with an unresolvable `--file` (missing path, unresolvable `~user`,
  `RuntimeError` home): `resolve_strict` returns `None` **before** any output so the original
  raises its own locale-specific `FileNotFoundError`/`RuntimeError` text. Existing regular
  files are canonicalized and claimed.
- All other unclaimed commands (`memory add/edit/...`, `paper run`, etc.) unchanged.

### Declared limits / boundaries (do not claim these)

- **`doctor.python`**: the original reports `sys.version.split()[0]`; the pure-Rust CLI has no
  interpreter and reports the verified compatibility target `"3.12.10"` (`PYTHON_COMPAT_VERSION`
  in `units/doctor.rs`). Golden generated with Python 3.12.10 asserts that literal.
- **Normalization in agent golden**: temp-home paths, wall-clock memory timestamps
  (`memory.updated_at`, memory export timestamps, memory approval `updated_at`) and the
  prompt character count are normalized. Report content, run status/usage/context/report text,
  stored run row structure, memory export structure, and all non-timestamp CLI bytes are still
  compared exactly.
- **Model transport**: offline Rust runs inject `qagent_agent::testing::ScriptedModelClient`
  through `QAGENT_APP_FIXTURE.model_responses` (production builds no fixture → `run_research`
  resolves `qagent_llm::client_from_env`). No production HTTP/SSE path is exercised by the app
  tests (qagent-llm's own loopback tests cover transport/SSE). Streaming is not claimed:
  `ask`/`chat --plain` are non-streaming; `paper run`/`episode run` remain fallback.
- **Tools**: the app passes a live `BuiltinDispatcher::live(DataClient)` (fixture data client
  when `QAGENT_APP_FIXTURE` is set, production `ReqwestTransport`/`HttpAkSource`);
  `qagent-agent`'s tool loop/dispatch is covered by its own differential, not by these app
  goldens (the scripted replies here make no tool calls). The live provider adapters remain
  compile-checked only.
- **Client close**: Python's `run_research` closes an internally owned client and appends
  `模型连接关闭失败；研究结果已保留。` if `close()` raises; `qagent-agent`'s Rust loop does not
  call `close()` (documented in `qagent-agent/PORT-NOTES.md`). The golden FakeClient `close()`
  is a no-op, so no warning appears on either side; a raising `close()` is not covered.
- **Chat input**: Rust reads stdin as UTF-8 lines and `trim()`s them (Python `input().strip()`);
  invalid UTF-8 / Ctrl+C console behavior, TUI mode, and console encoding are not covered.
  `KeyboardInterrupt` on a read error maps to `已取消。` / 130.
- **File/report I/O errors**: same class-name mapping boundary as the plan wave
  (`PermissionError`/`FileNotFoundError`/`OSError` mapped from Rust `io::Error`; Python's
  `[Errno N] …` wording is not reproduced for non-`ValueError`/`FileNotFoundError` details).
- **`--portfolio` without `as_of`**: both implementations fill the current market time via
  their own clocks; goldens use explicit `as_of` so output is deterministic.
- **Seeded chat DB**: `seed.db` is generated by the original `Store` API with pinned
  ids/timestamps; `/approve`/`/reject` timestamps are normalized.

Reproduce:

```powershell
$cargo = 'F:\环境\rust\cargo\bin\cargo.exe'
& $cargo test    --manifest-path rust\app\Cargo.toml --offline
& $cargo clippy  --manifest-path rust\app\Cargo.toml --offline --all-targets -- -D warnings
& $cargo fmt     --manifest-path rust\app\Cargo.toml -- --check
.venv\Scripts\python.exe rust\app\tests\make_episode_fixtures.py   # regenerate episode fixture/golden
.venv\Scripts\python.exe rust\app\tests\make_agent_fixtures.py    # regenerate agent fixture/golden
& 'C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe' app replay . --build 'rust\app\target\debug\qagent.exe'
```

---

## Wave 2026-12-20: `memory add/edit/delete/approve/reject/export` + memory golden + 4 app cases

Status: wired into the Rust front door; golden-tested against the original Python CLI. The
original Python source and the other crates are untouched; no commits/pushes were made.

### What is wired

`rust/app/src/units/commands.rs` (via `units::dispatch`) now handles the full `memory`
family in addition to `runs list/show` and the existing `memory list/pending/state`:

| Command | Rust path |
|---|---|
| `memory add TEXT [--category CHOICE]` | argparse-shaped parser → `agent.clean`-equivalent `clean_text` on `TEXT` → `store.memory_add(text, "user", false, category)` |
| `memory edit ID TEXT` | `clean_text(TEXT)` → `store.memory_edit(id, text)` |
| `memory delete ID` | `store.memory_delete(id)` (`{"id", "deleted"}`; missing ID is not an error) |
| `memory approve ID` / `memory reject ID` | `store.memory_approve` / `store.memory_reject` (idempotent for the target status; other terminal states raise `仅待确认记忆可以批准或拒绝`) |
| `memory export ID` | `qagent_memory::export_memory(&mut store, &id)` through the real `Store` (`ExportStore` adapter) → `ExportPaths::to_value()` (`{"json", "text"}`); writes `<home>/memory/<id>.json` and `.md` atomically |
| `memory list` / `memory pending` / `memory state ID` | unchanged (`store.memory_list("approved"/"pending")`, `memory_state`) |
| `runs list` / `runs show ID` | unchanged |

Errors follow `cli.main`: `错误: <clean(detail)>` on stderr, exit 1 (`ValueError`/
`FileNotFoundError` print `str(exc)`, other classes the class basename — e.g. export over a
string `result` prints `错误: AttributeError`, `Export` I/O failure prints `错误: OSError`).
`memory add/edit` redact `TEXT` with the same `LLM_API_KEY` / `FEISHU_APP_SECRET` / `sk-`
rules as `agent.clean`; `memory export` redacts the snapshot through `qagent-memory`'s
`Redaction::from_process` (literal keys in fixed order, then `sk-[A-Za-z0-9_-]{12,}`).
Output goes through the existing `render_output` (serialize → redact → parse → pretty JSON),
so redaction applies again to printed rows/export paths like Python's `output()`.

`Store` opening in `commands::execute` now goes through `fixture::open_store(home,
fixture::load_from_env()?)`: production (variable unset) is exactly `Store::new`; with
`QAGENT_APP_FIXTURE` set (golden tests only) `store.run_ids` supplies deterministic memory ids
and `store.clock_base`/`clock_step_seconds` the timestamps, mirroring the Python generator's
`qagent.store.uuid4` / `qagent.store._now` patches and `Store::with_hooks`.

Argument shapes claimed for the new mutations: exact `--category VALUE` /
`--category=VALUE` (before or after `TEXT`, last one wins), canonical positionals (a lone `-`
is a positional to argparse; `parse_memory_add` mirrors that), nothing after `--`, and
`add`/`edit`/`delete`/`approve`/`reject`/`export` with exactly the expected positionals.
Everything else returns `None` before touching the store so the original argparse still owns
its exit-2 usage text: abbreviations (`--cat`), unknown options, invalid choices, missing or
extra positionals, `--`, help flags, negative-number-like tokens (`-1`), `-x` and non-UTF-8
argv. Manual probes against the built binary confirmed each of those writes a
`RUST_ANYTHING_FALLBACK_LOG` line and preserves Python's exit code/output; none were added to
the cargo tests (which stay Python-free).

New/changed files (all under `rust/app` and `rust/app-cases`):

- `Cargo.toml` / `Cargo.lock` — add the `qagent-memory` path dependency (already present in
  the lock as a `qagent-agent` dependency; default `store-adapter` feature enabled).
- `src/units/commands.rs` — parser/`Request` variants, `execute` arms, `memory` fixture store
  open, unit tests for parse rejection and add/approve/reject/edit/delete/export against a
  temp store.
- `tests/make_memory_fixtures.py` — builds `tests/fixtures/memory-commands/research.db`
  (7 memories: 3 approved incl. secrets/special chars, 3 pending, 1 rejected; 11 runs: 2 valid
  snapshots with/without secrets, legacy/null/null-memory/empty-string/string-result/
  bad-snapshot/bad-summary/empty-list/empty-object) with the original `Store` + `qagent.memory`
  API under pinned ids/clock, then runs the original CLI in-process for each case with the
  same `store.uuid4`/`store._now` patches and records per-step outputs, memory rows, run rows
  and exported files.
- `tests/fixtures/memory-commands/research.db` (77,824 bytes, gitignored like the other
  `*.db` fixtures; regenerate with the script) and `tests/golden/memory-commands.json`
  (328,554 bytes, 51 cases, 66 steps).
- `tests/memory_commands.rs` — 1 test: for every golden case, runs the built `qagent.exe` in
  an isolated temp home, **one process per step**, with a per-step `QAGENT_APP_FIXTURE` built
  from the recorded store snapshot (so ids/timestamps continue across steps exactly like the
  Python generator). Compares raw stdout/stderr bytes (temp home templated `{HOME}`), exit
  code, `memories` rows for all three statuses, `runs` rows (memory commands must not create or
  change runs), every `memory/*` export file byte-for-byte, and that the fallback log stays
  empty. No network, no model, no Python.
- `rust/app-cases/` — 4 new deterministic cases appended without touching the original 7
  files (verified byte-identical): `memory-pending-empty`, `memory-approve-missing`,
  `memory-delete-missing`, `memory-export-invalid-id`; `rust-anything.json` and
  `rust-anything.cases.json` updated (new digests come from `app record --inputs`; old
  files were restored from a backup rather than re-recorded). All four avoid unstable
  SQLite/timestamp output: approve-missing rolls back with no row change, delete-missing
  submits a no-op DELETE (verified `research.db` SHA-256 unchanged), export-invalid-id
  rejects the ID before any run lookup, pending-empty only reads the seed DB.

### Verification numbers (2026-12-20, Windows x64, cargo 1.99.1)

- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **53 passed, 0 failed, 0
  ignored** — 42 unit tests (`src/`), 11 integration tests (`memory_commands` 1,
  `agent_commands` 1, `backtest_commands` 2, `episode_commands` 1, `paper_commands` 2,
  `plan_commands` 2, `store_commands` 2). Memory golden: **51/51 cases, 66 steps, 0
  mismatches**; 36 seeded-fixture cases / 15 empty-home cases; 40 exit-0 steps / 26 exit-1
  steps; 4 export cases with 8 exported file contents compared; golden 328,554 bytes,
  fixture 77,824 bytes. Golden and fixture regeneration is byte-deterministic (two runs:
  golden sha256 `024075bf…e1746`, fixture `97d5409b…89c6a0`).
- Coverage in the memory golden: `add` (default/category before-after-equals/last-wins/lone
  dash/multi-add + list ordering), redaction with both/one/no env secrets for `add`, `edit`
  and `export` (literal keys redacted only when the env var is set; `sk-` token always
  redacted; stored rows and export `.json`/`.md` checked), text validation (`""`, whitespace,
  12,001 chars → `文本须为 1–12000 字符`), `edit` existing/missing/redaction/empty, `delete`
  existing/missing/lone-dash, `approve`/`reject` pending → approved/rejected, idempotent
  approve/reject, wrong-state errors (`仅待确认记忆可以批准或拒绝`), missing IDs
  (`记忆不存在`), `export` valid with unicode/newline/backslash/emoji, `export` errors
  (invalid ID incl. empty/unicode/101 chars, 100-char missing run, missing run, legacy/null
  result, null memory, empty-string/invalid snapshot, bool `compacted_turns` summary,
  empty-list/empty-object result, string result → `AttributeError`), and the full
  add → pending → approve/reject → list → pending → export flow in one 7-step case.
- `cargo clippy --manifest-path rust/app/Cargo.toml --offline --all-targets -- -D warnings`:
  clean (exit 0; no `qagent` warnings).
- `cargo fmt --manifest-path rust/app/Cargo.toml -- --check`: clean (exit 0).
- `app replay` (build `rust\app\target\debug\qagent.exe`): **11/11 passed, fallback 0.0%
  (0/11)** — the original 7 cases unchanged plus the 4 new memory cases; replay against the
  original Python also passes 11/11. The original 7 `.toml/.stdout/.stderr` files and
  `files/rust/qa-seed/research.db` are byte-identical to before this wave.
- No live network, model or user home is used: all tests pass a temp `QAGENT_HOME`;
  `memory export` and `add/edit` redaction use controlled env values only in subprocesses.

### Remaining fallback (verified shapes, fallback log line written and original runs)

- `memory` argparse-owned/abbreviated shapes: `--cat`, unknown options, invalid choices,
  missing/extra positionals, `--`, `-`-prefixed tokens other than a lone `-` (e.g. `-1`,
  `-x`), `--help`/`-h`, non-UTF-8 argv, bare `memory`.
- Existing fallback list from earlier waves is unchanged: TUI `chat`, `doctor --online`,
  `episode create/run`, `paper run`, unclaimed shapes of the wired commands, and all
  unclaimed commands. `memory export`/`delete`/etc. have no other unclaimed command branch.

### Declared limits / boundaries (do not claim these)

- **Deterministic ids/timestamps**: the golden comparison pins `uuid4`/clock through
  `QAGENT_APP_FIXTURE` (Rust) and `qagent.store.uuid4`/`qagent.store._now` (Python). Production
  uses real `uuid4().hex` and `datetime.now(timezone.utc)` unchanged; the two produce the same
  formats, verified by the fixed-clock golden. `QAGENT_APP_FIXTURE` is test-only; with it set
  and malformed, store-backed commands report the fixture error (production never reads it).
- **Store/SQLite errors**: `memory export` maps `MemoryError` fields directly; `AttributeError`
  and `ValueError` texts match the original, and a real filesystem failure prints `错误:
  OSError` (Python class basename) rather than Python's `[Errno N]` detail. SQLite
  `sqlite3.*` class names remain the earlier wave's boundary.
- **Redaction edge cases**: secrets are replaced as literal substrings of the serialized JSON
  like `agent.clean`; a secret containing JSON-escapable characters or corrupting JSON syntax
  is outside the tested domain (`clean` JSON-decode errors would carry serde_json's message).
  Tests cover ASCII keys (`LLM_API_KEY`, `FEISHU_APP_SECRET`), the `sk-` token, mixed
  literal/token strings and both env-set and env-unset behavior.
- **`--category` text shapes**: only the six argparse choices are claimed; invalid choices,
  abbreviations and option-like values fall back to Python's exit-2 usage. `memory add` does
  not claim negative-number-like text (`-1`) even though argparse accepts it; it falls back.
- **Fixture DB is gitignored** (`*.db` at repo root, same as `store-commands/research.db` and
  `agent-commands/seed.db`); a fresh checkout needs
  `.venv\Scripts\python.exe rust\app\tests\make_memory_fixtures.py` before `cargo test`.

Reproduce:

```powershell
$cargo = 'F:\环境\rust\cargo\bin\cargo.exe'
.venv\Scripts\python.exe rust\app\tests\make_memory_fixtures.py     # regenerate memory fixture + golden
& $cargo test    --manifest-path rust\app\Cargo.toml --offline
& $cargo clippy  --manifest-path rust\app\Cargo.toml --offline --all-targets -- -D warnings
& $cargo fmt     --manifest-path rust\app\Cargo.toml -- --check
& 'C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe' app replay . --build 'rust\app\target\debug\qagent.exe'
```

## Install-state packaging (pure-Rust `qagent` CLI, 2026-12-23)

`scripts/package-rust.ps1` builds `rust/app` release (`cargo build --release --offline --bin qagent`),
stages `dist/rust/qagent/{qagent.exe,resources/qagent/OPPORTUNITY_FRAMEWORK.md,resources/qagent/
knowledge/{expert_protocol.json,historical_cases.json,episode_pilot_sources.json}}`, writes
`MANIFEST.txt` (sha256/bytes/path) and verifies a copy relocated outside the repository tree from an
unrelated cwd with `QAGENT_*/LLM_*` cleared (fallback log 0 bytes). See `rust/PACKAGING.md` for the
full manifest, commands and limitations. Asset rationale: `ExpertPaths` consumes framework + protocol +
historical cases from `resources/qagent/`; `qagent-episode::load_default_protocol` and
`load_default_sources` share `resource_path` and read `expert_protocol.json` /
`episode_pilot_sources.json` from the same exe-side `resources/qagent/knowledge/` directory.

Recorded installed-state run: `qagent.exe --help` (exit 0), `doctor` offline with env config (exit 0,
all three configuration flags true, key redacted), `ask` with the `ask-plain-reply` fixture (exit 0,
completed + report written), `episode run` with `episode-run-fixture.in` seeded into temp
`QAGENT_HOME/episodes/` (exit 0, `status=completed`, `generated_steps=1`, protocol loaded from packaged
resources); deleting packaged `expert_protocol.json` makes the same episode run exit 1 with an
`expert_protocol` error and no source-tree fallback. Package: 7 files, ~17.9 MB; `qagent.exe` 17,563,648
bytes (sha256 `e5ac7b19…`), assets recorded in `dist/rust/qagent/MANIFEST.txt`.
Not verified in the installed package this round: `chat/paper/backtest/allocation/plan/review/memory/
runs/episode create|status|export|assess`, `doctor --online`, real network/model; Python fallback is
absent from the package, so only native ported shapes work there. `agent-driver` install layout is
covered separately by `qagent-agent`'s `tests/package_layout_test.rs`.

### Extended install-state verification (2026-12-23 续)

`scripts/package-rust.ps1` now also replays 10 self-contained `rust/app-cases` fixtures from the
relocated package copy (outside repo, unrelated cwd, `QAGENT_APP_FIXTURE` enabled in release,
`QAGENT_CONFIG` missing, fallback log 0 bytes): `alloc-rebalance-fixture` (allocation),
`plan-rebalance-fixture` (plan), `backtest-default-fixture` (backtest),
`paper-create-default-fixture` (paper create), `paper-run-fixture` (paper run; seed copied to temp
`QAGENT_HOME/paper/`), `paper-list-seeded` (paper list; `.in/rust/qa-seed`), `episode-create-fixture`
(episode create), `episode-status-active`, `episode-export-active`, `episode-assess-active` (seeded
`.in/rust/qa-seed`). All 10 exit 0, stderr empty, semantic assertions pass, fallback 0; VERIFY.txt =
31 PASS / 0 FAIL / ALL PASS. Not replayed install-state: `review-success-fixture`, `memory-*-seeded-fixture`,
`runs-*-seeded-fixture` (their `.in` has no seed DB/archived run; app-cases replay provisioned
`QAGENT_HOME` externally; covered by in-repo app tests instead), `paper status/step/export`, `chat`,
other `episode run` model/stream shapes, argparse/error shapes, `doctor --online`, real network/model.
Full details and commands in `rust/PACKAGING.md`; qagent-agent 185/185 differential and 48 tests
remain unchanged (no agent code/test edits).

### R3-1 follow-up: default episode sources + ask --file + episode failure paths (2026-12-23)

`scripts/package-rust.ps1` now replays 14 app-cases install-state scenarios (10 prior + 4 new), all from
a relocated package outside the repo with fallback log 0 bytes:

- `ask-file-fixture` (`ask 看看材料 --file evidence.md`): exit 0, stdout has `已读取授权材料（合成）。`
  and `运行: run-chat-file | completed`, `QAGENT_HOME/reports/run-chat-file.md` written, stderr empty.
- `episode-create-default-sources` (no `episode_sources` in fixture → `SourcesInput::DefaultArchive`):
  exit 0, JSON `episode_id=e100…0001`, `status=active`, `as_of=2026-04-10`, snapshot
  `d76867cfc59b9df34cd5c45bf21d3e8a71b2bec7bf122fdfec48a8e7d7d9d002`, episode state written — this is
  REVIEW-5 R3-1: the packaged `resources/qagent/knowledge/episode_pilot_sources.json` is really read by
  `load_default_sources()` and reproduces the recorded snapshot.
- `episode-run-forged-reference` and `episode-run-early-outcome` (seeded `episode-seed.json` → temp
  `QAGENT_HOME/episodes/`): both exit 1 as recorded, stderr empty, stdout JSON `status=partial`,
  `generated_steps=1`, `episode_status=active`, `runs[0].status=partial`/`phase=decision`, errors include
  `决策已执行并保存，但运行含缺口；已推进日不会重做。`; no fallback.

`VERIFY.txt` is now **39 PASS / 0 FAIL / RESULT: ALL PASS** (old 31 PASS retained; +4 command checks and
+4 fallback checks). Final package: 7 files, 17,925,523 bytes; `qagent.exe` 17,574,400 bytes
(sha256 `abf0b26727fca6c57051c441764402c0c9a82dcefc8f033b257cfd58b232d83f`); assets unchanged
(`OPPORTUNITY_FRAMEWORK.md` `6949f272…`, `expert_protocol.json` `4d303b45…`, `historical_cases.json`
`ad68d7a7…`, `episode_pilot_sources.json` `107b6a03…`); `VERIFY.txt` 4,598 bytes, `MANIFEST.txt` 668.
`episode_pilot_sources.json` is no longer only “present/JSON-valid”: its runtime `DefaultArchive` path is
proven by the default-sources create snapshot. Still not replayed install-state: review/memory/runs seeded
cases (missing seed DB in `.in`), paper status/step/export, chat, other episode-run model/stream shapes,
argparse/error shapes, `doctor --online`, real network/model.

### R3-1 续：read_material / ask --file 三形态（2026-12-23）

`scripts/package-rust.ps1` 现重放 17 条 app-cases 安装态场景（前 14 + 3 条新 `ask --file`），
VERIFY.txt = **45 PASS / 0 FAIL / ALL PASS**：`ask-file-read-material`（`--file evidence.md`，fixture
tool call `{WORKDIR}/evidence.md`）exit 0、stderr 空、stdout 含 `[调用工具] read_material` /
`已通过 read_material 读取授权文件 [S1]：合成授权材料，仅用于离线验证。` / `运行: run-ask-read-material | completed`、
报告生成；`ask-file-unauthorized`（fixture 读未授权的 `{WORKDIR}/secret.md`）exit 1、stderr 空、stdout 含
`未授权文件不在 --file 列表中，本次未读取该材料。` 与 `read_material: Local file was not explicitly authorized with --file`、
`运行: run-ask-unauthorized | partial`；`ask-file-unsupported-type`（`--file data.csv`）exit 1、stderr 空、stdout 含
`该文件类型不受支持，本次未读取。` 与 `read_material: Only authorized TXT, Markdown and PDF files are supported`、
`运行: run-ask-unsupported | partial`；三者 fallback 日志均 0 字节。
`{WORKDIR}` 由 app fixture 加载层替换为进程 cwd（release 中已可用）；本次发现旧的 05:14 release 二进制
（提交 `076f21b` 之前）缺少该替换导致 read-material 误报未授权，**完整 `pwsh -File scripts\package-rust.ps1`
重建后全部通过**；`-SkipBuild` 仅应在 release 已按当前源码构建时使用。最终包：7 文件 **18,069,520 字节**；
`qagent.exe` 17,717,760 字节（sha256 `ac9c076ceb6603000cdee29be7eda790ffecb8a1acbcb9e69e310ac97fbea594`）；
资产哈希不变；MANIFEST staged 2026-12-23 05:14:37；VERIFY 5,235 字节。仍不纳入：review/memory/runs
seeded（缺 seed DB）、paper status/step/export、chat、其它 episode-run 模型/流式形态、argparse/error、
`doctor --online`、真实网络/模型。

## Wave 2026-12-24: offline remote-material fixture seam (`materials` block, C10)

`QAGENT_APP_FIXTURE` fixtures may now carry an optional top-level `materials` object. Absent
or `null` keeps the previous behaviour byte-for-byte (production never loads a fixture; the
`QAGENT_APP_FIXTURE` env var is only read when set). With the block, `ask`/`chat`
`read_material` runs the **real** `qagent-materials` `_fetch`/`_parse` code against a
loopback fixture server, for both the Rust app and the original Python CLI.

### Schema

```json
"materials": {
  "port": 38471,
  "responses": {
    "http://materials.fixture.test:38471/gzip.txt": {
      "status": 200,
      "headers": {"Content-Type": "text/plain", "Content-Encoding": "gzip"},
      "body": "compressed transfer is refused before decoding"
    },
    "http://materials.fixture.test:38471/too-large-stream.txt": {
      "headers": {"Content-Type": "text/plain"},
      "body_repeat": {"text": "x", "count": 10485761},
      "chunked": true,
      "chunk_size": 65536
    }
  }
}
```

- `port` (required, 1..65535): loopback listener port (`127.0.0.1:<port>`). Every fixture URL
  must be `http://<host>:<port>/<path>[?query]`; the host is a fake name (e.g.
  `materials.fixture.test`) and never resolved. `responses` is keyed by that full URL (route
  = path+query; duplicate paths and non-`http`/wrong-port/credentialed/fragment URLs are
  rejected at fixture load). The port is part of the URL, so it appears in `source`, sources
  and tool-call arguments and must stay fixed for deterministic recordings.
- The committed `ask-material-remote-*` fixtures use port **38471**, so recording/replaying
  them (or running `tests/material_fixture.rs`) needs 38471 free on loopback; both listeners
  retry `AddrInUse` for up to 2 s (Windows `TIME_WAIT`) and then fail loudly.
- Response fields: `status` (100..599, default 200); `reason` (optional ASCII phrase);
  `headers` (name→ASCII-value object; `Transfer-Encoding`/`Connection` are owned by the
  server); exactly one of `body` (UTF-8 text), `body_hex` (hex bytes), `body_repeat`
  (`{text, count}`; byte size capped at 64 MiB) or none; `chunked` (sends
  `Transfer-Encoding: chunked`, split by `chunk_size`, default 65536); `omit_content_length`
  (no framing header; body ends at connection close); `chunk_delay_ms` (sleep between body
  writes); `delay_ms` (sleep before the response head). `headers.Content-Length` is passed
  through when present; server adds `Content-Length` automatically otherwise. Unknown fields
  are errors.
- Unknown request paths get a server-generated `404`, so a fixture-mode URL missing from
  `responses` fails with the real `Document unavailable: HTTP 404`.
- Fixture mode is offline-only: the Rust reader uses
  `Materials::with_options(Options { policy: IpPolicy::allow_loopback_for_tests(),
  resolver: FixtureResolver, .. })` where `FixtureResolver` maps every hostname to
  `127.0.0.1:<materials.port>`; the original's fake worker patches `materials._addresses` to
  the same loopback mapping (no `getaddrinfo`). `https://`, a URL on another port, and any IP
  literal other than `127.0.0.1` fail as `Document unavailable: network error` on both sides
  without contacting an endpoint; embedded credentials and malformed locations still produce
  the real `Only public HTTP(S) URLs without credentials are allowed` /
  `Invalid material location` errors. `http://127.0.0.1:<port>/...` works on both sides.

### Wiring

- Rust: `Fixture::from_value` parses `materials` via `material_fixture::parse_material_spec`;
  `ask::build_dispatcher` starts `material_fixture::MaterialFixtureReader` (loopback server +
  `Materials` instance) and sets it on `BuiltinDispatcher::with_material_reader`
  (`qagent-agent::dispatch::MaterialReader`, default `None` → production
  `qagent_materials::read_material`). `qagent-materials` gained
  `Materials::read_material_blocking` (fresh current-thread runtime, or a scoped OS thread
  inside an existing runtime) so the sync dispatcher can call the configured instance. The
  loopback server is a small raw `TcpListener` (one request per connection,
  `Connection: close`, bind retry up to 2 s for Windows `TIME_WAIT`), owned by the reader
  and stopped on drop.
- Python original: all fixture helpers live in `rust/app/tests/material_fixture_recorder.py`
  (`_material_*` validation, `_parse_material_fixture`, `_MaterialFixture`/`_MaterialServer`,
  `_FAKE_MATERIAL_WORKER`, `run_material_worker`); the recorder only adds
  `ROOT/rust/app/tests` to `sys.path`, imports the helper, and calls
  `start_material_fixture(fixture)` / `stop_material_fixture(handle)` (registry callback)
  plus `run_material_worker(...)` from its existing subprocess patch. Keeping the helpers
  under `tests/` (not `scripts/`) means `rust-anything obligations` does not count this
  recorder test harness as production error paths: the ledger stays at **744**, and
  `scripts/record_original.py` keeps its original **10** obligations (+2 env entries).
  With a `materials` block, the matching `socketserver` loopback server starts in the
  recorder process and the `qagent.materials` subprocess is replaced by `.venv` Python `-c
  _FAKE_MATERIAL_WORKER`, which patches only `materials._addresses` (URL validation
  preserved) and then executes the same `_fetch` / `_parse` / JSON-or-error stdout body as
  `materials.py`'s `__main__`. The parent still calls `subprocess.run(...,
  capture_output=True, timeout=TIMEOUT, check=False)`, so worker failure/timeout/JSON
  semantics are unchanged. Without a `materials` block the existing worker
  (venv+`PYTHONPATH`) path is unchanged and the helper is never imported.

### Fixtures (`rust/app/tests/fixtures/materials/`)

Each fixture is a self-contained app fixture (`run_ids = ["run-<case>"]`, scripted
`model_responses`: `read_material` tool call + final answer, plus only the routes that case
needs) and can be copied straight into a case's `.in/app-fixture.json`. `args` is
`["ask", "看看材料"]` unless noted; `env`/`QAGENT_HOME` are the usual fixture-case
convention (`QAGENT_APP_FIXTURE=app-fixture.json`, `QAGENT_CONFIG=rust/missing-config.json`,
`QAGENT_HOME=../qhome`).

| C10 obligation (`error:src/qagent/materials.py#…`) | fixture / recommended case | args | exit | `read_material` error |
|---|---|---|---|---|
| `_fetch:raise ValueError("Compressed transfer unsupported; …")` | `ask-material-remote-gzip` | `ask 看看材料` | 1 | `Compressed transfer unsupported; request an uncompressed document` |
| `_fetch:raise ValueError("Document exceeds 10 MB limit")` | `ask-material-remote-size-header` | `ask 看看材料` | 1 | `Document exceeds 10 MB limit` (Content-Length header check) |
| `_fetch:raise ValueError("Document exceeds 10 MB limit")~2` | `ask-material-remote-size-stream` | `ask 看看材料` | 1 | `Document exceeds 10 MB limit` (chunked stream counted over 10 MiB; hits the `~2` raise) |
| `_fetch:raise ValueError("Missing redirect target or too many redirects")` | `ask-material-remote-redirect-missing` (302 without Location) or `ask-material-remote-redirect-chain` (4th redirect refused) | `ask 看看材料` | 1 | `Missing redirect target or too many redirects` |
| `_fetch:raise ValueError(f"Document unavailable: HTTP {response.status}")` | `ask-material-remote-http-404` | `ask 看看材料` | 1 | `Document unavailable: HTTP 404` |
| `_parse:raise ValueError("Document exceeds 10 MB limit")` | `ask-material-local-size-limit` (no `materials` block) | `ask 看看材料 --file huge.txt` | 1 | `Document exceeds 10 MB limit` (from `_parse`; `.in/huge.txt` must be 10,485,761 bytes — `_fetch` caps remote bodies at 10 MiB, so the app-level path is the authorized local file) |
| `_parse:raise ValueError("Extracted PDF exceeds text limit")` | `ask-material-remote-pdf-text-limit` | `ask 看看材料` | 1 | `Extracted PDF exceeds text limit` (21-page Flate PDF, 1,050,000 extracted chars, 7,706-byte body hex) |
| `_parse:raise ValueError("No readable HTML paragraphs; …")` | `ask-material-remote-html-no-paragraphs` | `ask 看看材料` | 1 | `No readable HTML paragraphs; page may require login or JavaScript` |
| `_parse:raise ValueError("Unsupported document type; use HTML, TXT, …")` | `ask-material-remote-unsupported` | `ask 看看材料` | 1 | `Unsupported document type; use HTML, TXT, Markdown or text PDF` |
| success (extra) | `ask-material-remote-text-ok` | `ask 看看材料` | 0 | `completed`; sources S1/S2 `external_material`, title `note.txt`, url `http://materials.fixture.test:38471/note.txt` |
| success (extra) | `ask-material-remote-html-ok` | `ask 看看材料` | 0 | `completed`; title `Fixture Page`, sources S1–S3 `external_material`, url `…/page.html` |

`Too many redirects` (`materials.py:95`) remains dead code (not C10). `chat --plain` uses the
same dispatcher; `看看材料\n` on stdin works with these fixtures too (chat exits 0 even when
the run is `partial`). Timeout wording is not covered: `delay_ms`/`chunk_delay_ms` exist for
slow/chunked shapes, but the original worker's own `_fetch` deadline surfaces
`Material download timed out` while the Rust app maps the total deadline to `TimeoutError`;
do not record an app timeout case from these fixtures without checking that difference.

### Verification (2026-12-24)

- `rust/app/tests/material_fixture.rs` runs the 9 C10 error fixtures (8 remote + local
  10 MiB+1) and both success fixtures through the built `qagent.exe`; asserts exit code,
  empty stderr/fallback log, `- read_material: <error>` stdout line, `运行: … | partial` /
  `completed`, report bytes, stored run status and sources (`S1` url/title/source_type/tool).
- Temporary E2E probe (`%TEMP%\c10-probe`, not committed) ran `record_original.py` and the
  debug `qagent.exe` in the same working directory/`QAGENT_HOME`: all 12 fixtures matched
  byte-for-byte on stdout, stderr, exit code, `app_db_dump.py` effects, report and memory
  files after masking `fetched_at` (and memory `updated_at`), including the tool-event
  `result.error`; 11 edge cases (unknown path, wrong port, https, credentials, loopback
  literal, private/public/IPv6 literals, chat success/404) also matched. Existing
  `ask-material-empty-md`, `ask-material-large-md`, `ask-news`, `ask-file-read-material`
  still pass `rust-anything app replay --case`.
- Tests: app **75 unit + 13 integration**, qagent-agent **48 unit** (+ existing integration),
  qagent-materials **12 unit + 1 golden + 6 http_local**; `cargo clippy --all-targets --
  -D warnings` and `cargo fmt --check` clean for the three crates; `python -m py_compile
  scripts/record_original.py` OK.
- Recorder helpers were later moved out of `scripts/` into
  `rust/app/tests/material_fixture_recorder.py` (record_original only keeps an import and
  three call sites). Re-checked: `rust-anything obligations . --json` → **744** obligations,
  `scripts/record_original.py` back to its original 10 error/export entries (+2 env), zero
  entries under `rust/app/tests/`; the E2E probe still matches **12/12** and edge **11/11**;
  targeted `rust-anything app replay . --case …` is **1/1** for
  `ask-material-remote-gzip`, `ask-material-remote-html-ok`, `ask-material-remote-text-ok`,
  `ask-material-local-size-limit`, `ask-material-empty-md` and `ask-news` in both the Python
  original and the Rust build (`replay-report.md` restored afterwards).
