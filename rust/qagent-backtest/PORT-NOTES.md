# `src/qagent/backtest.py` → `rust/qagent-backtest` — direct pure-Rust port

Status: **direct port complete for the declared domain, verified by a Python↔Rust
differential and an offline golden test; NOT a rust-anything bridged unit and no unit
`gate` is claimed** (ADR-007). The original Python, `rust/MAP.md` and other agents' crates
were not modified; no commits/pushes were made. No PyO3, no vectorbt, no Python runtime in
the crate. `qagent-core` and `qagent-data` are reused as path dependencies.

## Files

- `Cargo.toml`, `Cargo.lock`, `.gitignore` — standalone crate. Deps: `qagent-core` (path),
  `qagent-data` (path; injectable `MarketData` provider), `jiff 0.2`, `serde_json 1`
  (`preserve_order`, `arbitrary_precision`), `sha2 0.10`.
- `src/lib.rs` — exports and constants (`LIMITATIONS` verbatim, `SNAPSHOT_SOURCE`,
  `SNAPSHOT_ADJUST`, `TEMPLATE`, `TURNOVER_DEFINITION`, `SENSITIVITY_BPS = [5, 0, 10]`,
  `PERIODS`).
- `src/error.rs` — `BacktestError { class, message }` (Python exception class + exact
  `str(exc)`; `Display = "Class: message"`); `From<StrategyError>`/`From<DataError>`.
- `src/number.rs` — `PyNumber::{Int(PyInt), Float(f64)}` preserving `initial_cash`
  int/float identity and arbitrary-precision integers.
- `src/json.rs` — ordered `Json` tree (arbitrary integer digits) and Python-compatible
  writer: CPython float `repr` via `qagent_core::format_python_float`, `ensure_ascii=False`
  escaping, `sort_keys`, compact vs default separators, `allow_nan=False` rejection text
  (`Out of range float values are not JSON compliant: nan|inf|-inf`), SHA-256 helper.
- `src/engine.rs` — the single `vbt.Portfolio.from_orders` configuration used by
  `backtest.py` L25-30, ported from vectorbt 0.28.5 `portfolio/nb.py`:
  long-only target-percent orders at next open with `val_price=-inf` (previous close),
  shared cash, `call_seq="auto"` insertion sort by approximate order value (sells first,
  NaN orders last, ties stable), `update_value=False` (row value frozen), `allow_partial`
  with `max_req_cash = add_nb(cash_limit, -fixed_fees) / (1 + fees)` and
  `fees_paid = cash_limit - max_req_cash`, `add_nb`/`is_close_nb` tolerance helpers
  (rel 1e-9, abs 1e-12), order-record reconstruction of `value()/cash()/assets()` with
  NumPy pairwise summation (`pairwise_sum`), Python 3.12 Neumaier `sum`, `allclose`.
- `src/simulate.rs` — `simulate`, `SimMetrics`/`SimDay`/`SimOrder`/`Side`/`SimDetail` and
  their original insertion-order JSON (`cost` is integer `0` only when there are no orders).
- `src/run.rs` — `run_backtest`, `BacktestRequest`, `BacktestProvider`, `ExperimentStore`,
  `StoreContext`, `MemoryStore`, `split_index`, `StoredExperiment`.
- `src/provider.rs` — `MarketDataProvider<M: qagent_data::MarketData>` adapter.
- `src/bin/backtest-driver.rs` — offline fixture driver (simulate/run/split cases).
- `tests/make_fixtures.py` — generates `tests/fixtures/cases.json` (71 cases, 246,749 bytes).
- `tests/differential.py` — live Python↔Rust differential (real `qagent.backtest` + real
  `Store` in a temp SQLite dir + real vectorbt 0.28.5; patched `get_calendar`/`get_history`,
  injected `datetime.now`; offline). `--write-golden` regenerates the golden.
- `tests/golden/expected.jsonl` — 71 lines, **1,123,259 bytes**, literal Python output.
- `tests/golden.rs` — runs `backtest-driver` on the fixtures and compares byte-for-byte,
  plus coverage assertions (no Python needed).
- `tests/backtest_test.rs` — 14 direct API tests: the 6 `tests/test_backtest.py` scenarios
  plus hash paths, split/sensitivity, truncation, NaN targets, no-order cost typing, failed
  experiments (before/after snapshot), store validation and `qagent-data` adapter wiring.

## Public interface

| Python | Rust |
|---|---|
| `simulate(close, opening, targets, initial_cash, fee)` | `simulate(&SymbolFrame close, &SymbolFrame opening, &SymbolFrame targets, &PyNumber initial_cash, f64 fee) -> Result<(SimMetrics, SimDetail), BacktestError>` |
| `run_backtest(symbols, start, end, lookback=60, top_k=2, rebalance="weekly", initial_cash=100000, store=None, run_id=None)` | `run_backtest(&dyn BacktestProvider, &BacktestRequest, Option<StoreContext<'_>>) -> Result<Json, BacktestError>` |
| `backtest._validate_frame` / `strategy.validate_frame` | reused from `qagent-core` |
| `backtest.rotation_targets` / `strategy.rotation_targets` | reused from `qagent-core` |
| `data.get_calendar` / `get_history` | `BacktestProvider::get_calendar` / `get_history` (raw `CalendarInput` / `History { frame: FrameInput, attrs }`); production via `MarketDataProvider<DataClient>` |
| `store.save_snapshot` / `record_experiment` | `ExperimentStore` trait; `MemoryStore` double mirrors `store.py` |
| snapshot payload / `snapshot_id` hashing | `Json::canonical_dumps(compact)` + `sha256_hex`; store path compact, no-store path default separators |
| `split = int(len(evaluation) * .7)` | `split_index(len)` = `(len as f64 * 0.7) as usize` |
| `run_backtest` result / failure record | `Json` object in original insertion order (no store) or sorted-key round-trip with `holdout_previously_viewed` (store); failures recorded before being re-raised |

`BacktestRequest`: `symbols: Vec<String>`, `start`/`end: String` (kept verbatim in
`parameters`; parsed with `qagent_data::time::parse_py_date`), `lookback: i64`,
`top_k: i64`, `rebalance: String`, `initial_cash: PyNumber`; `new()` gives the original
defaults (`60/2/"weekly"/100000 int`), with `with_lookback`, `with_top_k`,
`with_rebalance`, `with_initial_cash`.

`BacktestProvider`: `market_today() -> Date` (UTC+8 market date; `run_backtest` computes
`yesterday = today - 1 day`), `get_calendar() -> Result<CalendarInput, BacktestError>`,
`get_history(symbol, start, end, adjust) -> Result<History, BacktestError>`.
`MarketDataProvider::new(market)` wraps any `qagent_data::MarketData` (e.g. `DataClient`);
it derives `market_today` from `now_utc().to_offset(+08:00)`, maps calendar/history/errors,
and rebuilds the original `get_history` attrs order (`source`, `fetched_at`, `adjust`,
`symbol`, optional `limitation`).

`ExperimentStore`: `save_snapshot(&Json) -> Result<String, _>` and
`record_experiment(run_id, params, snapshot_id, result) -> Result<Json, _>`. `MemoryStore`
implements the `store.py` rules used by `run_backtest`: compact canonical SHA-256 snapshot
(insert-or-ignore), `_json` `allow_nan=False` validation of `params`/`result`, status
`completed`/`failed`, completed experiments require a non-empty snapshot id and
`holdout_start <= holdout_end`, overlap check over earlier completed experiments
(`status='completed' AND holdout_start<=end AND holdout_end>=start`), sorted-key JSON
round-trip, and `holdout_previously_viewed` written into both the stored result and the
returned `["result"]`. `run_id` is required when a store is supplied (`StoreContext`).

## Python semantics preserved (all verified byte-for-byte in the differential)

- Validation order and messages of `run_backtest`: symbols → momentum parameters →
  rebalance/initial cash (`rebalance` checked first; huge int → `OverflowError: int too large
  to convert to float`; NaN/inf/`<= 0` → `Invalid rebalance or initial cash`) →
  `date.fromisoformat(start)`, then `end` → `start must not exceed end` →
  `last = min(end, yesterday)` (`parameters.end` unchanged) → calendar inline check (any
  invalid shape or missing coverage/next session → the same
  `Trading calendar does not cover requested range and next session`) → `< 4` evaluation
  sessions → `position < lookback + 1` warmup → sorted symbols' raw history →
  `validate_frame(expected)` → snapshot → `rotation_targets`.
- `expected = calendar[position - lookback - 1 ..= position(evaluation[-1])]`; provider
  calls use `expected[0]`/`expected[-1]` ISO dates and `adjust="hfq"`, in sorted-symbol order.
- Snapshot payload: `source="AKShare/fund_etf_hist_em"`, `adjust="hfq"`,
  `metadata={symbol: dict(frame.attrs)}`, the **full** calendar, and per-symbol
  `dates`/`columns=["Open","High","Low","Close","Volume"]`/`values` from the validated frame.
- Two snapshot hashes: store path = SHA-256 of compact sorted-key `allow_nan=False` JSON
  (`store._json`); no-store path = SHA-256 of default-separator sorted-key JSON. Same
  payload: `307fd3...` with a store vs `2b6c3d...` without; the unicode-attrs payload gives
  `b73be3...`; the failure-after-snapshot payload gives `be22c5...`.
- 70/30 split (`full`, `development`, `holdout`), 5/0/10 bp loop, strategy then equal_weight
  allocation order, 5 bp detailed output only, equal_weight target `1.0 / len(symbols)` on
  row 1 and NaN elsewhere, strategy weights row 0 forced to NaN, `weights`/`prices`/`opens`
  sliced to `[previous_session, *days]`.
- Summary/detail insertion orders: period `start,end,strategy,equal_weight,
  cost_sensitivity_bps,return_difference,cash`; sensitivity `5,0,10`; pair
  `strategy,equal_weight,return_difference`; metrics `initial_cash,final_equity,
  total_return,annualized_return,max_drawdown,turnover,turnover_definition,cost,order_count,
  partial_days`; day `date,equity,net_value,cash,holdings,target_weights,target_quantities,
  actual_open_weights,partial_or_unfilled`; order `date,symbol,side,quantity,price,fees`;
  result `status,parameters,snapshot_id,holdout_start,holdout_end,summary,details,
  limitations,holdout_previously_viewed`.
- `initial_cash` int/float identity (`100000` vs `100000.0`) in `parameters`, summary,
  `cash` placeholder; `cost` JSON int `0` when no orders (Python `sum(())`) vs float
  otherwise; `cost` in the cash placeholder always `0.0`.
- Simulation arithmetic: row 0 is prior-close valuation only and can never fill (row-0
  non-NaN target covered); next-open execution; `call_seq="auto"` approximate order value
  `size * value_now - position * prev_close`; stable insertion sort with NaN-last; sells
  before buys; shared cash; partial fills when `target * value + fees > cash` (equal-weight
  benchmark's last buy is partial with non-zero fees; gap test partial fill); `target *
  equity[i-1] / close[i-1]` quantities; `allclose(atol=1e-8, rtol=1e-8)` partial flag with
  partial-NaN target rows (NaN kept in emitted dicts, `partial_or_unfilled=True`);
  `Portfolio.value()` equity = record-reconstructed grouped cash + grouped close*assets
  (pairwise sums), internal running cash separate for sizing; `max_drawdown` over all rows;
  `annualized_return = expm1(log(last/initial)*252/(rows-1))` (`None` at `>= 700`; one-row
  input → `ZeroDivisionError: float division by zero`); turnover = Neumaier `sum(quantity*
  price)` / NumPy pairwise mean of `values[1:]`; cost = Neumaier `sum(fees)`.
- Store behavior: results with a store come back as the sorted-key JSON round-trip
  (`details,...` first key) with `holdout_previously_viewed`; repeat same holdout → first
  `false`, second `true`, experiments recorded in both; failed attempts recorded with
  `{"status":"failed","error":str(exc),"parameters":params,"snapshot_id":snapshot_id}`,
  `snapshot_id` `None` before the snapshot step (validation/data/calendar/warmup/provider
  failures) and `Some` after it (momentum overflow); a failure while recording the failed
  experiment propagates that store error (NaN `initial_cash` + store → `_json(params)`
  `ValueError: Out of range float values are not JSON compliant: nan`, no experiment row).

## Differential coverage (71 cases: 11 simulate, 1 split, 59 run; 60 run executions)

- simulate: the two original simulate scenarios; zero fee vs 0.0005 equal-weight
  full/partial fills; partial-NaN target row; row-0 non-NaN target; open≠close gap;
  no orders (int-zero cost); all-NaN target row; single-row ZeroDivisionError;
  sell-before-buy gap switch. (10 ok, 1 error.)
- split: `n` = 4..20 plus 50, 70, 100, 101, 500, 1000, 1250 (Python `int(n*0.7)`).
- run: public run without store / with store + repeat holdout / float cash (both paths);
  unicode + extra-key attrs; short week + negative momentum; lookbacks 20/60/120 with
  equal-score code tie-break and `top_k=1` fixed slots; 70/30 split boundaries
  `eval=4,5,7,10,20`; `end` truncated by `yesterday`; end == yesterday (no next session);
  calendar starting after `start`; <4 sessions; warmup failure recorded with a store; seven
  invalid calendar shapes (not DatetimeIndex, empty, duplicate, non-monotonic, non-midnight,
  tz-aware, NaT); parameter validation (symbol count/format/duplicate/too many, lookback,
  top_k, rebalance, cash 0/-5/0.0/NaN/Inf/NaN+store/`10**400`, start>end, bad start format,
  bad start day, rebalance error beating a broken calendar); compact ISO dates `20240101`
  retained verbatim; history provider error; missing first/middle session; zero volume;
  zero High; true illegal OHLC; NaN price; missing Volume column; duplicate dates;
  non-DatetimeIndex history; permuted + extra columns (validated frame canonicalizes, same
  snapshot hash); failure after snapshot (momentum overflow to inf, snapshot saved, failed
  experiment carries `snapshot_id`).
- Totals: 18 completed run executions, 42 error run executions (59 cases, one repeated);
  11 experiment rows (5 completed, 6 failed, 1 viewed=true); 5 stored snapshots; 90 provider
  calls checked (calendar + history args); 43 output lines carry an error.
- Golden byte-exact: 71/71 lines; 0 mismatches; 0 stale.

## Verification numbers (2026-12-20, Windows x64, Rust 1.99.1, Python 3.12.10, pandas 2.3.3, numpy 2.2.6, vectorbt 0.28.5)

- `cargo test --offline`: **25 passed, 0 failed, 0 ignored** — 9 lib unit tests
  (`src/engine.rs`, `src/json.rs`), 14 integration tests (`tests/backtest_test.rs`), 2 golden
  tests (`tests/golden.rs`); 0 tests in the driver binary.
- `cargo clippy --offline --all-targets -- -D warnings`: clean (0 warnings).
- `cargo fmt --check`: clean.
- `tests/differential.py`: **71 cases, 0 mismatches, 0 golden_stale; 71/71 lines
  byte-exact; golden 1,123,259 bytes** (real vectorbt + real `Store`, offline).
- Original `pytest tests/test_backtest.py -q`: **6 passed, 3 subtests passed** (unchanged
  Python); the six scenarios are mirrored in `tests/backtest_test.rs` / the fixtures.
- Fixtures: 71 synthetic cases, 246,749 bytes; no network and no real quotes.

Reproduce from the repo root:

```powershell
$cargo = 'F:\环境\rust\cargo\bin\cargo.exe'
$env:PATH = "F:\环境\rust\cargo\bin;$env:PATH"
& $cargo test --offline --manifest-path rust\qagent-backtest\Cargo.toml
& $cargo clippy --offline --all-targets --manifest-path rust\qagent-backtest\Cargo.toml -- -D warnings
& $cargo fmt --check --manifest-path rust\qagent-backtest\Cargo.toml
& $cargo build --offline --manifest-path rust\qagent-backtest\Cargo.toml --bin backtest-driver
.venv\Scripts\python.exe rust\qagent-backtest\tests\make_fixtures.py
.venv\Scripts\python.exe rust\qagent-backtest\tests\differential.py
.venv\Scripts\python.exe rust\qagent-backtest\tests\differential.py --write-golden
.venv\Scripts\python.exe -m pytest tests\test_backtest.py -q   # with PYTHONPATH=src
```

`differential.py` needs `rust\qagent-backtest\target\debug\backtest-driver.exe` (built by
`cargo build --bin backtest-driver`; `--rust-bin` overrides it). `tests/golden.rs` needs no
Python. `make_fixtures.py` / `differential.py` / `test_backtest.py` are offline.

## Not covered / deliberate boundaries (do not claim these)

- **No wiring / no gate / no MAP**: `rust/app` (CLI `backtest` command and the
  `run_backtest` agent tool), `src/qagent/cli.py`, `agent.py`, `paper.py`, `planning.py`,
  `rust/store`, `rust/MAP.md` are untouched; `qagent-backtest` is not wired into the app. No
  rust-anything gate is claimed.
- **Typed argument boundary**: `symbols: Vec<String>`, `lookback/top_k: i64`,
  `rebalance: String`, `initial_cash: PyNumber`. Python's dynamic rejections of non-list
  symbols, non-string codes, `bool`/`float` lookback or top_k, `bool`/`str` initial_cash and
  non-str rebalance are not representable and not differential-tested. The value-range
  checks, `10**400` overflow and NaN/Inf cash errors are covered.
- **`simulate` domain is the single `from_orders` call in `backtest.py`.** Not ported:
  short direction, other `size_type`s (Amount/Value/Percent/TargetAmount/TargetValue),
  slippage, fixed fees, min/max size, size granularity, `lock_cash`, `reject_prob`,
  `update_value=True`, `ffill_val_price=False`, multiple groups/cash-sharing variants,
  non-DatetimeIndex/duplicate column labels, pandas label alignment/broadcast for
  mismatched shapes, and vectorbt's error texts for non-finite/zero prices. Typed guards:
  matrices must share rows and column order; an empty matrix returns `ValueError` (Python
  raises an internal numba `TypingError`); single-row input matches Python's
  `ZeroDivisionError`. Non-positive price/`val_price` checks are implemented from
  `execute_order_nb` but direct invalid-input scenarios were not differential-tested.
- **`simulate` arithmetic ordering beyond the covered cases**: exact byte parity is shown for
  the 11 synthetic cases (2–4 rows, 2 symbols) and for the 18 completed `run_backtest`
  executions (2 symbols, up to ~165 rows of history with 20–120 lookback and 4–20
  evaluation sessions), including NumPy pairwise sums and Neumaier sums. Longer panels
  (up to the 1250-session cap) and 10-symbol panels were not differential-tested; the
  helpers are unit-tested against NumPy-derived samples.
- **Date parsing**: `date.fromisoformat` is delegated to `qagent_data::time::parse_py_date`
  (extended/basic/week dates); the compact `20240101` form and the tested invalid
  strings/`day is out of range` errors match Python, but Python 3.12's full acceptance set
  and every error text were not exhaustively probed.
- **Calendar/history injectable forms**: `CalendarInput` raw entries (NaT, zoned, time,
  duplicates, non-monotonic, not-DatetimeIndex) and raw history frames (`FrameInput`/
  `RawIndex`) are covered through the driver's fixture decoding. A non-DataFrame history
  (`FrameInput::NotDataFrame`) and Python's `dict(frame.attrs)` `AttributeError` path are not
  exercised; `metadata` is `History.attrs`. `History.attrs` values are JSON-shaped
  (`Json`; non-finite floats only via `"NaN"` fixture tags, rejected by `allow_nan=False`).
- **Store**: `MemoryStore` mirrors only the `save_snapshot`/`record_experiment` behavior
  `run_backtest` uses; `run_id` is required with a store (Python's `run_id=None` sqlite
  error path is not modelled), run existence/foreign keys, UUID experiment ids,
  `created_at` values and SQLite transactions are not. No cross-check against pre-existing
  Python SQLite snapshot rows: hash parity is verified on the synthetic payloads above
  (both separator rules), not by recomputing old DB records. `rust/store` is not a
  dependency; an `ExperimentStore` impl there is the wiring step.
- **Failure edges**: failure-after-snapshot is covered via non-finite momentum
  (`ValueError`); arbitrary store exceptions, `record_experiment` failing after a completed
  run, `TimeoutError` provider errors, `KeyboardInterrupt`/`BaseException` (not caught by
  Python's `except Exception`) and `date.fromisoformat` raising before `params` construction
  are not separately covered.
- **`qagent-planning`**: not a dependency; the Neumaier sum is implemented locally (the
  plan crate uses the same algorithm for Python 3.12 `sum`)
- **No real data / no alpha claims**: all fixtures are synthetic; no AKShare/Tencent
  endpoint, live calendar, real ETF history, or network request was used, and no return or
  alpha claim is made. The `run_public` numbers are fixture arithmetic only.

## Wiring plan for data / planning / app

1. **Data**: `DataClient::get_calendar()` + `get_history(symbol, start, end, "hfq")` already
   satisfy `qagent_data::MarketData`; construct `MarketDataProvider::new(client)` and call
   `run_backtest(&provider, &BacktestRequest { ... }, Some(StoreContext { store, run_id }))`.
   `market_today` uses the client's injected clock (`SystemClock` production, `FixedClock`
   tests). `BacktestError::from(DataError)` preserves the data layer's class/message;
   `data_blocked` is not a backtest concept — provider errors propagate (and are recorded as
   failed experiments with a store).
2. **CLI / agent**: `cli.py` `backtest` and `agent.py` `run_backtest` map their parameters to
   `BacktestRequest` (CLI `--initial-cash` float → `PyNumber::Float`; default int `100000` →
   `PyNumber::int(100000)`; agent JSON numbers keep int vs float through `Json`/`PyNumber`).
   Output `result.to_json()` in `compact_output` (insertion order) when no store and the
   stored sorted-key result when a store is used; keep snapshot/experiment ids in sync.
3. **Store**: implement `ExperimentStore for rust_store::Store` with `save_snapshot` =
   compact sorted-key SHA-256 and `record_experiment` = the `MemoryStore` rules (status,
   snapshot/interval validation, overlap query, sorted JSON round-trip, viewed flag); replace
   `MemoryStore` in app wiring. Do not change `rust/store`'s existing semantics.
4. **Planning**: not on the `run_backtest` path; if a later pipeline persists/reviews
   backtest snapshots/plans together, reuse the same `Json` canonical writer
   (`canonical_compact` == `store._json`) and keep plan ids separate.
5. **Tests**: keep `tests/differential.py` as the Python oracle; add real-data / larger-panel
   (10 symbols, 1250 sessions) golden only with an opt-in fixture, not in default offline runs.
