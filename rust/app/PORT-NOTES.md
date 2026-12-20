# `rust/app` — plan-backed commands (`allocation`, `plan`, `review`)

Status: wired into the Rust front door on 2026-12-20; golden-tested against the original Python
CLI. The original Python source and the other crates are untouched; no commits/pushes were made.

## What is wired

`rust/app/src/units/mod.rs` dispatches `allocation`, `plan`, `review` through
`units/plan.rs`; unclaimed argument shapes return `None` and keep the original Python fallback.
The existing `runs`/`memory` commands are unchanged (`units/commands.rs`).

| Command | Rust path |
|---|---|
| `allocation` | `plan_rebalance(portfolio=None, allocation=None, …)` → `qagent_data::get_etf_allocation` (via `Market::etf_allocation`) → `persist_plan` → `render_plan` |
| `plan --cash --position --fee-bps --min-fee` | `_position` mirror → `qagent_planning::validate_portfolio` → `plan_rebalance` → `qagent_data::get_quotes` (via `Market::quotes`, only on rebalance days with a portfolio) → `persist_plan` → `render_plan` |
| `review RUN_ID` | `qagent_planning::review_plan` over `StoreArchive` (`store.get_run` → `result.action_plans[-1]`) and `Market::quotes`; report is rendered in `units/plan.rs` |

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
  `ReqwestTransport` + `HttpAkSource` + `SystemClock` and `Store::new`.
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

Fixture schema: `{"schema":"qagent/app-plan-fixture@1","now":"<RFC3339 +08:00>","store":
{"clock_base":"<RFC3339 UTC>","clock_step_seconds":1,"run_ids":["…"]},"calendar":["YYYY-MM-DD"],
"history":{"510300":[{"日期","开盘","最高","最低","收盘","成交量"},…],…},"history_errors":
{"510300":"TimeoutError"},"calendar_error":"ConnectionError","quotes":{"hex":"<GBK bytes hex>"}
|{"transport_error":"TimeoutError"}}`; `"extends":"<sibling file>"` shallow-merges an object
parent (child keys win). `now` is both `planning._now` (+08) and the data clock instant (UTC).

## Verification numbers (2026-12-20, Windows x64, cargo 1.99.1)

- `cargo test --manifest-path rust/app/Cargo.toml --offline`: **29 passed, 0 failed, 0 ignored**
  — 25 unit tests (`src/`), 2 `tests/plan_commands.rs` tests, 2 `tests/store_commands.rs` tests.
- Golden: **38/38 cases** byte-equal to the Python CLI: stdout, stderr, exit code, report file,
  stored run result, timestamps and snapshot hash. Case mix: 9 `allocation` + 19 `plan` + 10
  `review` = 38; 16 failed-run cases (10 `plan` input errors + 6 `review` errors) and 22
  success/partial runs (including `expired`, `data_blocked`, `quotes_blocked`,
  `partial` review and `no_reference`).
- `cargo clippy --all-targets -- -D warnings`: clean (0 warnings).
- `cargo fmt -- --check`: clean.
- `app replay` (7 recorded cases, build = `rust\app\target\debug\qagent.exe`): **7/7 passed,
  fallback 42.9% (3/7)** — unchanged: the three fallbacks are `paper-list-empty`,
  `paper-status-missing`, `episode-status-missing` (`paper.py`/`episode.py` are not ported yet),
  and the 7 recorded cases contain no `allocation`/`plan`/`review` case. No recorded case was
  changed to lower the rate.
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
- **Remaining fallback**: `paper`, `episode`, `backtest`, `ask`/`chat`, `doctor` and the rest of
  the CLI stay on the original Python path; `review`/`plan`/`allocation` unclaimed shapes also
  fall back. No Python fallback was removed.

## Reproduce

```powershell
$cargo = 'F:\环境\rust\cargo\bin\cargo.exe'
& $cargo test    --manifest-path rust\app\Cargo.toml --offline
& $cargo clippy  --manifest-path rust\app\Cargo.toml --offline --all-targets -- -D warnings
& $cargo fmt     --manifest-path rust\app\Cargo.toml -- --check
.venv\Scripts\python.exe rust\app\tests\make_plan_fixtures.py   # regenerate fixtures + golden
& 'C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe' app replay . --build 'rust\app\target\debug\qagent.exe'
```
