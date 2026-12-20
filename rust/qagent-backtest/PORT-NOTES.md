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
- `tests/make_fixtures.py` — generates `tests/fixtures/cases.json` (121 cases, 537,013 bytes).
- `tests/differential.py` — live Python↔Rust differential (real `qagent.backtest` + real
  `Store` in a temp SQLite dir + real vectorbt 0.28.5; patched `get_calendar`/`get_history`,
  injected `datetime.now`; offline). `--write-golden` regenerates the golden.
- `tests/golden/expected.jsonl` — 121 lines, **2,293,835 bytes**, literal Python output.
- `tests/golden.rs` — runs `backtest-driver` on the fixtures and compares byte-for-byte,
  plus coverage assertions (no Python needed).
- `tests/backtest_test.rs` — 20 direct API tests: the 6 `tests/test_backtest.py` scenarios
  plus hash paths, split/sensitivity, truncation, NaN targets, no-order cost typing, failed
  experiments (before/after snapshot), store validation, `qagent-data` adapter wiring and
  the F1–F8 review regressions (min_size, fillna/skipna, ≥8-column grouped sums, int 0/1
  InitCashMode, infinite cash, NaN max_drawdown, zero-mean turnover text, ISO week dates).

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

## Independent review fixes F1–F8 (second round, 2026-12-20)

`REVIEW.md` (independent audit of the first 71-case cut) found real gaps. F1–F8 are fixed and
covered by new oracle cases and/or unit tests; F9 remains a documented boundary.

- **F1 `min_size=1e-8` (P0)**: `from_orders` does not pass `min_size`, so
  `vbt.settings.portfolio['min_size'] = 1e-8` shares is active. `buy_nb`/`sell_nb` now reject
  fills with `is_less_nb(size, 1e-8)` after partial-fill sizing (`engine::MIN_SIZE`), not
  `is_less_nb(size, 0)`. Cases: `sim_min_size_buy_9_9e_9` (0 orders, final 100),
  `sim_min_size_boundary_9_9e9` (1e-8 fills), `sim_min_size_just_below_9_900001e9` (within
  tolerance, fills), `sim_min_size_sell_5e_9` (tiny sell rejected), `sim_tiny_cash_1e_9`,
  `run_min_size_prev_close_1e13_{nostore,store}` (first-evaluation target is 5e-9 shares;
  python and Rust both end with 0 orders / final 100000).
- **F2 `fillna_close=True` + pandas skipna (P1)**: reported `value()/asset_value()` now
  values positions on the `ffill().bfill()` close (per column) while sizing still uses raw
  close; `opening_value = cash + (holdings * opening).sum()` replaces NaN products with 0.0
  before NumPy pairwise sum (pandas `sum(skipna=True)`); `actual_open_weights` still
  propagates per-cell NaN (`0 * NaN`), and `target_quantities` still uses raw close.
  Cases: `sim_nan_close_held_2rows` (equity 99.9505, turnover 0.9904902926948839),
  `sim_nan_close_mid_other_cols` (other column's target quantity 0.0),
  `sim_nan_close_final_held`, `sim_nan_opening_2rows` (`a: NaN, b: 0.0`, partial true).
- **F3 ≥8-column grouped reductions (P1)**: inside `@njit`, numba 0.61.2's
  `np.sum(a[:, from:to], axis=1)` in `sum_grouped_nb` is a sequential left-to-right float
  sum (initial `-0.0`), not NumPy pairwise. `cash_flow_grouped` and `asset_value_grouped`
  now use `engine::sequential_sum`; the outer pandas/NumPy reductions
  (`(holdings*opening).sum()`, `values[1:].mean()`) still use `pairwise_sum`. Cases:
  `sim_8col_hold_2rows` (final 1009.4952523738131), `sim_21col_equal_weight`,
  `run_symbols_8_{nostore,store}`, `run_symbols_9`, `run_symbols_10`, `run_symbols_16`,
  `run_symbols_20` (all equal-weight orders fill; 8..20 symbol equal-weight reductions
  byte-identical to Python).
- **F4 `int` `initial_cash` 0/1 `InitCashMode` + infinite cash (P1)**: `simulate` now keeps
  the `PyNumber` int/float identity. Python `int` 0 (Auto) / 1 (AutoAlign) selects
  `init_cash=inf` for simulation; any positive target on an evaluated row reaches
  `buy_nb` with infinite size and infinite cash → `ValueError: Attempt to go in long
  direction infinitely`, while a completed auto-mode run has no fills and `get_init_cash()`
  reports 1.0 for the cash/equity series (the original int 0/1 is still used for
  `net_value`/`total_return`). `buy_nb` also has the `isinf(size) && isinf(cash_limit)`
  guard for `float('inf')` cash. `run_backtest(initial_cash=1)` therefore fails with the
  same message (and with a store records a failed experiment carrying the saved
  `snapshot_id`). Cases: `sim_cash_int1_{target,nan}`, `sim_cash_int0_{target,no_orders,
  negative_target,reverse_weights}`, `sim_cash_float0_{nan_target,target}`,
  `sim_cash_float1_target` (ordinary 1.0 path), `sim_cash_inf_{target,nan,
  negative_target}`, `run_cash_int1_{nostore,store_failed}`.
- **F5 CPython float `repr` tie (P1)**: `qagent_core::format_python_float` now takes the
  shortest round-trip digits from `serde_json` (zmij, CPython-compatible round-half-even
  tie) and keeps the old CPython layout rules; Rust's `{:e}` broke ties the other way
  (`971153242725972.25` → `...3` instead of CPython's `...2`). Fuzz check: 180,000 f64
  values (30k uniform 1e14–1e16, 30k uniform 1e-4..1e4, 30k log-uniform 1e-6..1e6, 30k random
  64-bit patterns, 60k targeted `.5/.25/.75` ties) vs CPython `repr`: **0 mismatches**.
  Cases: `sim_float_tie_cash_{16digits,17digits}` (initial/final/cash print
  `971153242725972.2`), `run_attrs_float_tie_{nostore,store}` (attrs
  `x=971153242725972.2, y=971153242725972.25`; no-store snapshot
  `2a3271cb17952882193cb0bd56520649fb187173a9f8b39d0b135a339478f908`, store snapshot
  `100845199303c64f480f727b62c97eb87c67a13971b7340bde49a76af3ad7a8f`, both equal to
  Python). Regression: `qagent-core` 41 tests pass; `qagent-data` lib/data/golden tests and
  `qagent-episode`/`qagent-paper` golden tests pass (see Verification).
- **F6 NaN `max_drawdown` (P2)**: drawdown now mirrors
  `(1 - values / np.maximum.accumulate(values)).max()` with NumPy NaN propagation for both
  `maximum.accumulate` and `.max()` (`numpy_maximum`), instead of ignoring NaN comparisons.
  Cases: `sim_overflow_maxdd` (final inf, `max_drawdown` NaN, `annualized_return` None,
  turnover 0.0), `sim_overflow_mid_then_recover` (NaN even after the equity recovers).
- **F7 zero-mean turnover error text (P2)**: `turnover = sum(...) / float(values[1:].mean())`
  with mean 0.0 always raises `ZeroDivisionError: float division by zero` (Python 3.12
  message for `int 0 / 0.0` and `float / 0.0`); the old `"division by zero"` branch is
  removed. Cases: `sim_cash_float0_nan_target`, `sim_cash_float0_target`; direct test
  `max_drawdown_propagates_nan_and_zero_mean_turnover_uses_float_message`.
- **F8 ISO week date parsing (P2, in `qagent-data/src/time.rs`)**: `parse_py_date` now
  accepts week-only `YYYY-Www` and `YYYYWww` (default Monday), restricts weekdays to
  1..=7 (8/9 are invalid), drops the wrong "week date must stay in the named year" check
  (e.g. `2020-W01-1` = 2019-12-30 is valid), computes ISO weeks from day numbers so
  `9999-W52-5` works and `9999-W52-6/7` raise `ValueError: year 10000 is out of range`,
  and rejects non-existent week 53 / year 0000 as invalid isoformat. Cases:
  `run_weekonly_2024-W01`, `run_weekonly_2024W01` (same snapshot id as `2024-01-01`,
  `parameters.start` keeps the week string), `run_weekonly_2020-W53_coverage`,
  `run_weekday{8,9,0}_*`, `run_week9999_{W52_5_start_gt_end,W52_6,W52_7,W53_1}`,
  `run_week0000_W01_1_invalid`; unit tests in `qagent-data/src/time.rs`.

**Remaining (F9 and friends)**: `KeyError` `str(exc)` quoting (Python `"'x'"` vs raw
message), Python dynamic argument types (non-list symbols, `bool`/`float` lookback,
`bool` initial cash, non-str rebalance, >i64 ints), non-DataFrame history
(`dict(frame.attrs)` AttributeError), `run_id=None`/unknown-run SQLite errors, real
`rust/store` `record_experiment` failures after a completed run, `BaseException` handling,
and long-panel (1250 sessions) × 8–20 symbol combinations.

## Differential coverage (121 cases: 38 simulate, 1 split, 82 run; 83 run executions)

- simulate: the two original simulate scenarios; zero fee vs 0.0005 equal-weight
  full/partial fills; partial-NaN target row; row-0 non-NaN target; open≠close gap;
  no orders (int-zero cost); all-NaN target row; single-row ZeroDivisionError;
  sell-before-buy gap switch; plus the F1–F7 cases above (min_size buy/sell/boundary/tiny
  cash, NaN close/opening, 8/21 columns, int 0/1/inf/float 0/1 cash modes, float tie
  formatting, overflow drawdown, zero-mean turnover). (31 ok, 7 errors.)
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
- run additions for F1–F8: 8/9/10/16/20-symbol daily panels (8-symbol store + no-store);
  min_size previous-close 1e13 (store + no-store); int initial_cash 1 (store failed +
  no-store); float-tie attrs (store + no-store); ISO week start forms, week-only 2020-W53
  coverage, weekday 8/9/0, year-9999 overflow, year-0000; plus the warmup-failure case now
  genuinely reaches `Trading calendar has insufficient warmup` (calendar extends past the
  range) and records the failed experiment.
- Totals: 30 completed run executions, 53 error run executions (82 cases, one repeated);
  15 experiment rows (8 completed, 7 failed, 1 viewed=true); 9 stored snapshots; 192
  provider calls checked (calendar + history args); 60 output lines carry an error.
- Golden byte-exact: 121/121 lines; 0 mismatches; 0 stale.

## Verification numbers (2026-12-20, Windows x64, Rust 1.99.1, Python 3.12.10, pandas 2.3.3, numpy 2.2.6, vectorbt 0.28.5)

- `cargo test --offline`: **31 passed, 0 failed, 0 ignored** — 9 lib unit tests
  (`src/engine.rs`, `src/json.rs`), 20 integration tests (`tests/backtest_test.rs`), 2 golden
  tests (`tests/golden.rs`); 0 tests in the driver binary.
- `cargo clippy --offline --all-targets -- -D warnings`: clean (0 warnings).
- `cargo fmt --check`: clean.
- `tests/differential.py`: **121 cases, 0 mismatches, 0 golden_stale; 121/121 lines
  byte-exact; golden 2,293,835 bytes** (real vectorbt + real `Store`, offline).
- Original `pytest tests/test_backtest.py -q`: **6 passed, 3 subtests passed** (unchanged
  Python); the six scenarios are mirrored in `tests/backtest_test.rs` / the fixtures.
- Fixtures: 121 synthetic cases, 537,013 bytes; no network and no real quotes.
- Cross-crate regression after the `qagent-core` float-formatter fix:
  `qagent-core` **41 passed** (30 lib + 2 golden + 9 integration); `qagent-data`
  **10 lib + 20 data_test + 1 golden passed**; `qagent-episode` golden **1 passed**;
  `qagent-paper` golden **1 passed**; `qagent-backtest` differential **121/121**. In the
  currently concurrent `qagent-data` tree two `http_adapter_test` tests fail on unrelated
  transport edits (`fast_news` timeout 300s vs 30s, calendar endpoint; not touched by this
  port). The `qagent-data` `Cargo.toml`/`transport.rs` reqwest-feature mismatch during the
  window was fixed by the data agent; this crate has no direct `reqwest` dependency.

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
  slippage, fixed fees, `max_size`, size granularity, `lock_cash`, `reject_prob`,
  `update_value=True`, `ffill_val_price=False`, multiple groups/cash-sharing variants,
  non-DatetimeIndex/duplicate column labels, pandas label alignment/broadcast for
  mismatched shapes, and vectorbt's error texts for non-finite/zero prices. The default
  `min_size=1e-8`, `fillna_close=True`, `InitCashMode` int 0/1, infinite-cash guard, NaN
  `max_drawdown`, `float division by zero` turnover text and numba's sequential grouped sum
  *are* ported and covered (F1–F7). Typed guards: matrices must share rows and column order;
  an empty matrix returns `ValueError` (Python raises an internal numba `TypingError`);
  single-row input matches Python's `ZeroDivisionError`. Non-positive price/`val_price`
  checks are implemented from `execute_order_nb` but direct invalid-input scenarios were
  not differential-tested.
- **`simulate` arithmetic ordering beyond the covered cases**: exact byte parity is shown for
  the 38 synthetic cases (2–3 rows, 2/8/21 columns) and for the 30 completed `run_backtest`
  executions (2–20 symbols, up to ~165 rows of history with 20–120 lookback and 4–20
  evaluation sessions), including NumPy pairwise sums, numba sequential grouped sums and
  Neumaier sums. Longer panels (near the 1250-session cap) with 8–20 symbols were not
  differential-tested; the 1250-session cap was only exercised in the split-index case and
  earlier 2-symbol notes. The helpers are unit-tested against NumPy-derived samples.
- **Date parsing**: `date.fromisoformat` is delegated to `qagent_data::time::parse_py_date`
  (extended/basic/week-only/weekday dates); the compact `20240101` form, week-only forms,
  weekday 8/9 rejection, week-1-in-previous-year, year-9999 overflow and the tested invalid
  strings/`day is out of range` errors match Python, but Python 3.12's full acceptance set
  (other odd ISO forms) and every error text were not exhaustively probed.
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
  are not separately covered. `KeyError` messages keep the raw `str(exc)` mismatch
  (`'x'` vs `x`; F9) because `BacktestError` stores only class+message; production
  `data.py` only raises `ValueError`/`TimeoutError`, so the gap is limited to custom
  providers. `initial_cash=true`/non-str rebalance/etc. belong to the typed-argument
  boundary above and must be rejected in the CLI/agent adapter.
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
