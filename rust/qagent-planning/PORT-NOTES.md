# `src/qagent/planning.py` → `rust/qagent-planning` — direct pure-Rust port (ADR-007)

Status: **direct port complete for the declared domain, verified by a Python↔Rust differential and
an offline golden test; NOT a rust-anything bridged unit and no container `gate` is claimed.** The
original Python source, `rust/planning` (the bridge crate) and other agents' crates are untouched;
`MAP.md` is not modified.

## Why a direct port (measured context)

ADR-007: the bridge port of `planning.py` is blocked by `gate` (size 10.1x + 6 literals), and the
failure paths go through `data.py` network calls and `store.py` class methods that the JSON bridge
cannot express. Per ADR-007 this crate ports the unit directly with typed inputs, injected
data/store dependencies and differential tests against the original. The bridge crate was read as
reference for Decimal/ISO/JSON algorithms only; it is not the acceptance standard and none of its
results are reused as evidence.

## Public interface

Domain inputs/outputs are explicit Rust types (`src/model.rs`); the Python-untyped metadata that the
original copies verbatim stays `serde_json::Value`:

| Python | Rust |
|---|---|
| `validate_portfolio(value)` → dict | `validate_portfolio(&Value, now: Option<&MarketTime>) -> Result<Portfolio, PlanningError>` (`Portfolio` = cash `f64`, `Vec<Position { symbol, quantity: i64, available_quantity: i64 }>` sorted, `fee_bps`, `min_fee`, `as_of: String` + parsed `as_of_time`) |
| `parse_portfolio(text)` | `parse_portfolio(&str, now) -> Result<Portfolio, PlanningError>` |
| allocation dict | `Allocation` (`target_weights: Option<TargetWeights>` ordered `symbol -> Number{Int,Float}`, `cash_weight: Value`, `data: Vec<AllocationRow { symbol, rank }>`, `warnings: Vec<String>`, `status`/`action: Option<String>`, 9 pass-through metadata `Value`s, `snapshot_payload: Option<Value>` where `Some(Null)` = present-null `_snapshot`) |
| quotes payload | `QuoteBook { source, fetched_at, data: Vec<Quote { symbol, latest_price: Option<f64>, quote_time: Option<String> }> }` |
| `build_plan(...)` → plan dict | `build_plan(&Allocation, Option<&Portfolio>, Option<&QuoteBook>, Option<&MarketTime>) -> Result<Plan, PlanningError>` |
| `plan_rebalance(...)` | `plan_rebalance(Option<&Portfolio>, Option<&Allocation>, Option<&MarketTime>, &mut dyn MarketData)` |
| `persist_plan(store, plan)` | `persist_plan(&mut dyn SnapshotStore, &mut Plan) -> Result<String, PlanningError>` (plan mutated in place; returns plan id) |
| `render_plan(plan)` | `render_plan(&Plan) -> Result<String, PlanningError>` |
| `review_plan(store, run_id, now)` | `review_plan(&mut dyn RunArchive, &str, Option<&MarketTime>, &mut dyn QuoteProvider) -> Result<Review, PlanningError>` |

`Plan` fields: 9 metadata `Value`s, `generated_at`, `target_weights`, `cash_weight`, `orders`
(`Order { symbol, side: Side::{Sell,Buy}, quantity: i128, reference_price, estimated_fee,
depends_on_sales: Vec<String> }`), `rows` (`PlanRow { symbol, target_weight: Number,
current_quantity, target_quantity, planned_quantity, difference, reference_price }`, where
`target_weight` keeps `0` vs `0.0`), `warnings`, `execution_status`, `reference_prices`
(ordered `Vec<(String, ReferencePrice)>`), `portfolio`, `status: PlanStatus`, `action: PlanAction`,
`reason`, `plan_id`, optional `unmanaged_positions`, `equity`, `cash_before`, `fee_assumptions`
(`fee_bps`, `min_fee`, fixed label), `quote_source`, `quote_fetched_at`,
`cash_after_conditional_sales` (proceeds of generated sells only; never settled cash),
`estimated_cash_after`, `estimated_fees` (`Some(Int(0))` when no orders, else the float
`Neumaier` sum), `valid_until`, `snapshot_payload` (`_snapshot`). `Review` carries `status`
(success/partial/no_reference), `run_id`, `data: Vec<ReviewRow { symbol, reference_price,
latest_price, price_change, quote_time }>`, `note`, and (only for compared results) `plan_id`,
`original_action`, `warnings`, `source`, `fetched_at`.

Output: `Plan::to_out() -> Out`, `Out::to_python_json()` = exact CPython compact `json.dumps` bytes
(insertion order, `int`/`float` distinction, CPython float `repr`, `ensure_ascii=False` escaping,
arbitrary-size integers); `Out::to_canonical_json()` = the same with sorted keys (`plan_id`
payload). `Plan`/`Portfolio`/`Review`/`Out` also implement `serde::Serialize`.

Errors: `PlanningError { kind: ErrorKind, message }` with `Display` = `TypeName: message`
(`ValueError: 非法目标权重`, `KeyError: 'target_weights'`, `ArithmeticError: 计划违反现金或只做多约束`,
`OverflowError: int too large to convert to float`, ...). `ErrorKind` covers ValueError, TypeError,
KeyError, AttributeError, ArithmeticError, OverflowError, TimeoutError, RuntimeError; unknown
classes parse back as ValueError (as in the recorded text convention). `PlanningError::text()` is
what the differential compares.

Semantics kept from the original (each has differential coverage unless listed below):
`Decimal(str(value))` default context (28 significant digits, half-even, signed zero,
`quantize(0.01, ROUND_CEILING)` fees, `int()` truncation towards zero, `float(Decimal)`);
`LOT = 100`; minimum commission; binary search for cash/reserve-limited buys; odd-lot full sale
exception (`amount == current`), sellable-quantity floor to lots; sell fee > value skipped;
`depends_on_sales` carries generated sells only; `cash_after_conditional_sales`; reserve factor
`max(0, 1 - sum(weights.values()))` with Python 3.12 Neumaier `sum`; buy order by
`(rank, symbol)` (rank default 100, last duplicate wins); `fee_assumptions` floats; `estimated_fees`
int 0 vs float sum; `valid_until = min(quote+5m, now+5m, now@15:00)` keeping the winning candidate's
original UTC offset and first-on-tie; quote rules (finite `0 < price <= 1e10`, timezone-aware
`quote_time`, current market date & age < 300 s for plans, age ≥ -60 s, no future > 60 s; review
uses `recent=False`), canonical `quote_time` isoformat; stale/future `as_of` (`date` differs or
`> now+60s` → `needs_input`), 15:00 close expiry even without a portfolio, `data_blocked` /
`quotes_blocked` / `needs_input` / `expired` / `allocation_ready` / `plan_ready`, warnings order,
`sellability`, `fee`, `cash reserve`, `rank` constraint texts and the final warning; `plan_id` =
SHA-256 of sorted-key compact JSON without `plan_id`/`_snapshot` (attached `_snapshot` after
identity, popped by persist); persist sets `snapshot_id` and reseals (idempotent), pops `_snapshot`
before calling the store; `render_plan` f-string formats (`{:.1%}` = `x*100` then `:.1f` with
half-even, `:.3f`, `:.2f`, `:+d`, `:g` 6 significant digits, Python `str()` for metadata,
`or '未知'`/`or '未提供'` truthiness); review price-only formula
`float(latest/reference - 1)` in 28-digit decimal, `reference_prices` sorted key order,
"not later than original" rule, no-reference short-circuit and its note, missing-archive
`ValueError("该运行没有已留档的行动方案")`.

Dependency injection (`src/deps.rs`): `AllocationProvider::etf_allocation(now)` (= `data.get_etf_allocation`),
`QuoteProvider::quotes(symbols)` (= `data.get_quotes`), `MarketData: AllocationProvider + QuoteProvider`
for `plan_rebalance`, `SnapshotStore::save_snapshot(payload) -> id` (= `store.save_snapshot`),
`RunArchive::action_plans(run_id) -> Vec<ArchivedPlan>` (= the `store.get_run(run_id)` view that
`review_plan` reads; `ArchivedPlan { plan_id, action, reference_prices }`, `ArchivedPlan::from_plan`
and `ArchivedPlan::from_value`). Wiring rules mirrored: `plan_rebalance` fetches the allocation only
when not supplied, fetches quotes only with a portfolio + success + `rebalance` action (never on
wait days, data-blocked allocations or without a portfolio), catches only `ValueError`/`TimeoutError`
from quotes and turns them into `quotes_blocked` (the payload's `warnings` are never read, exactly
as in the original — the provider message does not leak into the plan), other quote/allocation
errors propagate; `review_plan` propagates all quote errors; the store's `save_snapshot` error
propagates after `_snapshot` was already popped. No network or store code is copied; the plan crate
has no runtime dependency on `rust/store`, `data.py` or any socket/HTTP crate. Wiring into the CLI
means implementing these five traits against the `data` and `store` crates.

## Files

- `Cargo.toml`, `Cargo.lock` — `serde 1.0.230`, `serde_json 1.0.157` (`preserve_order`),
  `sha2 0.10.9`; no PyO3, no network. Offline build verified.
- `src/lib.rs` — crate docs / re-exports.
- `src/model.rs` — typed inputs/outputs, JSON constructors, `Out` conversions, `Plan::seal`,
  `ArchivedPlan`, review types.
- `src/plan.rs` — `_prices`, `_fee`, `build_plan`, `plan_rebalance`, `persist_plan`.
- `src/validate.rs` — `validate_portfolio`, `parse_portfolio`, `_number` with `$num`/`$int` tags.
- `src/render.rs` — `render_plan` and Python format helpers.
- `src/review.rs` — `review_plan`.
- `src/deps.rs` — injected traits.
- `src/decimal.rs` — 28-significant-digit decimal (exact add/mul/div, half-even rounding, signed
  zero, ceiling quantize, truncation, float conversion).
- `src/time.rs` — timezone-aware ISO parse/format (fixed market UTC+08:00, offsets with seconds,
  truncation to microseconds, canonical isoformat).
- `src/number.rs` — `Number`, CPython float `repr` / `:g`, Neumaier `sum`, Python `str`/`repr`/
  truthiness/`type name`, six-digit symbol check; `src/out.rs` — `Out` tree, CPython-compatible
  compact/canonical JSON writer, SHA-256; `src/pyjson.rs` — `json.loads` subset for `parse_portfolio`
  (NaN/Infinity, big ints, `1e400`, duplicate keys); `src/error.rs` — `PlanningError`.
- `src/bin/planning-driver.rs` — scenario driver used by the differential and golden tests (not a
  CLI; fixture providers, no network).
- `tests/fixtures/scenarios.json` — 137 cases (generated/maintained by `differential.py
  --write-fixtures`); `tests/golden/scenarios.expected.json` — Python-generated compact output,
  SHA-256 `b8fb8cbbd15891c796130a522c77be1b7b6a0dd9158f5397e93d23b8322e7a25` (114,261 bytes).
- `tests/planning_test.rs` — 21 Rust tests at the typed API (the 15 `tests/test_planning.py`
  scenarios plus weights/cash/lot/fee/signed-zero/int-float/Neumaier/offset/future-guard/DI/render
  boundaries); `tests/golden.rs` — offline byte-golden test (runs `planning-driver`, no Python
  needed); `tests/differential.py` — live Python↔Rust byte comparison and call-log comparison.

## Verification numbers (2026-12-20, Windows x64, Rust 1.99.1, Python 3.12.10)

- `cargo test --offline` (manifest `rust/qagent-planning/Cargo.toml`): **43 passed, 0 failed** —
  21 library unit tests, 1 golden test, 21 `planning_test.rs` tests; none ignored.
- `cargo clippy --offline --all-targets -- -D warnings`: clean; `cargo fmt -- --check`: clean.
- `tests/differential.py` (original `qagent.planning` from `src/`, `data` patched by fixtures,
  in-memory archive/store; Rust `planning-driver`):
  - **137 cases** (`ok` 86, `error` 51), **34 provider/store calls compared**, **137/137
    byte-exact**; full output text identical (`golden-exact: True`), mismatches 0;
  - covers every `tests/test_planning.py` test at the JSON/byte level (no-portfolio stability,
    integer buys/fees/cash/expiry from quote time, sales-before-conditional-buys, sellability
    blocking, odd-lot full sale + min commission, unmanaged positions, wait day with no fetch,
    close expiry, data-blocked pool, stale/future/null/empty quotes, stale portfolio, validation
    errors, expensive fees, snapshot stored once + idempotent persist, price-only review, review
    after close with timestamped prices), plus numeric/timezone boundaries (weight range/sum/type
    errors, int/float `0` vs `0`/`1` vs `1.0`, NaN/Inf weights/prices/cash, `-0.0` cash and
    signed-zero outputs, 300 s / 60 s quote boundaries, ± offsets and cross-day market dates,
    quote offset kept in `valid_until`, fee ceiling rounding, zero fee/rate float sum, exact
    budget vs one cent short, rank ordering, 10-buy Neumaier fee sum, odd-lot partial-sale floor,
    sell fee > value, portfolio as_of +60 s/+61 s, both `ValueError`/`TimeoutError` quote failures
    and fatal quote/allocation errors, `render_plan` for every action, `persist` null/missing
    snapshot and store error, `review` partial/no-reference/no-plans/missing-run/quote-error/last
    plan).
- No `known-diffs`/`known-failures` files exist in this crate; nothing was relaxed to pass.

## Reproduce

```powershell
$dir = 'rust\qagent-planning'
F:\环境\rust\cargo\bin\cargo.exe test    --offline --manifest-path "$dir\Cargo.toml"
F:\环境\rust\cargo\bin\cargo.exe clippy  --offline --manifest-path "$dir\Cargo.toml" --all-targets -- -D warnings
F:\环境\rust\cargo\bin\cargo.exe fmt     --manifest-path "$dir\Cargo.toml" -- --check
.venv\Scripts\python.exe rust\qagent-planning\tests\differential.py
.venv\Scripts\python.exe rust\qagent-planning\tests\differential.py --write-fixtures
.venv\Scripts\python.exe rust\qagent-planning\tests\differential.py --write-golden
```

`differential.py` needs `rust/qagent-planning/target/debug/planning-driver.exe` (built by the
cargo commands; `--rust-bin` overrides).

## Not covered / declared limits (do not claim these)

- **Not a rust-anything unit**: no `bridge`/`record`/`diff`/`gate`; the 447 recorded bridge
  exploration cases (arbitrary duck-typed Python objects, e.g. `build_plan(0, ...)` or hand-built
  render dicts) are not replayed wholesale. `MAP.md` is not updated (per task).
- **Lazy portfolio validation / error timing**: the typed API requires an already-validated
  `Portfolio`; `build_plan`/`plan_rebalance` validate it at construction (the driver validates before
  dispatch), whereas Python validates only after the allocation status/due/expiry checks. Passing an
  invalid portfolio together with a non-success, non-rebalance or expired allocation therefore
  returns the plan in Python but raises the earlier `validate_portfolio` error in Rust. All
  validation error texts themselves are exact and covered.
- **Allocation input domain**: `Allocation::from_value` accepts the JSON schema produced by
  `data.get_etf_allocation`/the tests. Non-dict top-level → `AttributeError: '<type>' object has no
  attribute 'get'` and non-mapping `target_weights` → `AttributeError: ... 'items'` are matched,
  but a malformed `target_weights`/`data`/`warnings` is rejected/decoded at construction time
  (Python may defer it until after status/expiry, and `warnings` may hold non-strings which Python
  only fails on at render). Huge weight ints beyond `f64` (`math.isfinite` `OverflowError`) map to
  `非法目标权重`; `data` rank must be numeric; non-string warning entries are outside the typed
  domain; metadata types are pass-through JSON values (so odd types are preserved, not
  validated).
- **Hand-built plans / `render_plan`**: `render_plan` takes a typed `Plan`; arbitrary hand-written
  dict plans (recorded exploration inputs with missing `action`/`reason`/`status`/rows fields) are
  not representable, so only `cash_weight` format errors and missing
  `estimated_fees`/`fee_assumptions`/`valid_until` are reproduced with Python texts. `PlanAction`/
  `PlanStatus` are enums (only the four/six real values); the original's `labels.get(action,
  action)` fallback for an arbitrary action string is unreachable. `Position` keys are emitted in
  `symbol, quantity, available_quantity` order (Python `dict(row)` preserves input order):
  structural/canonical comparison and `plan_id` are unaffected, and compact bytes match when rows
  use that standard order (all fixtures do).
- **Unbounded Python ints vs `i128`**: share quantities/targets use `i128` with saturation at the
  bounds; Python ints are unbounded. In the declared price/equity domain (prices down to ~1e-18
  with treasury-sized equity) results are exact; absurd prices (e.g. `1e-300`) saturate instead of
  producing astronomically large quantities. `Out` prints `i128` digits exactly; `serde_json`
  serialization of quantities beyond `i64`/`u64` depends on `serde_json`'s 128-bit support and was
  not tested.
- **Quote input domain**: `latest_price` is `Option<f64>`; a Python int price too large for a float
  (which makes `_prices` raise an uncaught `OverflowError` from `math.isfinite`) is reported as a
  missing quote instead. Non-string `source`/`fetched_at`/`quote_source` (copied verbatim by
  Python, `or '未提供'` in render) are not represented. `QuoteBook` data rows with non-string
  symbols are skipped exactly like lookup misses; duplicate symbols last-wins/first-position.
- **ISO parser**: covers realistic `datetime.fromisoformat` forms (extended/basic dates,
  `T`/space/single-char separator, extended/basic times, hour/minute/second fractions with `.`/`,`
  truncated to 6 digits, optional blanks before offset, `Z`, `±HH[:MM[:SS]]`/`±HHMM[SS]`,
  strict `|offset| < 24h`). Obscure CPython quirk inputs (e.g. `20260921100000+0800`, which Python
  3.12 parses as 00:00, or digits directly after a basic date) are rejected rather than matched;
  naive strings are rejected with the original's fixed `as_of`/quote error texts. `parse_iso`
  itself returns `None` for naive input; `review_plan` distinguishes naive archived `quote_time`
  (`TypeError: can't compare offset-naive and offset-aware datetimes`) and malformed text
  (`ValueError: Invalid isoformat string: '...'`; CPython's message for some malformed dates, e.g.
  `month must be in 1..12`, is not matched).
- **JSON parser for `parse_portfolio`**: accepts Python quirks listed above; `bytes`/`bytearray`
  input is not accepted (`&str`; the driver reproduces the original `TypeError` for non-str text),
  lone `\u` surrogates become U+FFFD, CPython `JSONDecodeError` messages are replaced by
  planning's fixed message (as in the original); extreme nesting is not bounded like CPython's
  recursion limit.
- **`Decimal` implementation**: in-crate 28-significant-digit decimal rather than `rust_decimal`
  (not in the offline crate cache; its 28-digit *fractional* scale and division rounding are not
  Python's 28 *significant* digits). Verified against CPython through the 137 differential cases
  plus unit samples; no randomized fuzz run. Subnormal/large-exponent arithmetic beyond the
  scenario domain was not fuzzed.
- **Clock defaults**: `now=None` reads `SystemTime` in +08:00; differential scenarios that would
  use `_now()` pass/count the pinned scenario clock instead (Python `_now` patched to the same
  instant), so the wall-clock read itself is not asserted to the microsecond. `now` must be
  timezone-aware (naive inputs are not accepted; Python's `.astimezone` on a naive datetime would
  use the machine's local zone).
- **`ArithmeticError: 计划违反现金或只做多约束`**: the closing invariant check is implemented and
  returns that exact error, but (as in Python) valid inputs cannot reach it; no differential case
  triggers it.
- **Canonical-JSON non-finite error**: `Out::to_canonical_json` returns `ValueError: Out of range
  float values are not JSON compliant` (without CPython 3.12's `: nan` suffix); only reachable via
  tagged non-finite pass-through metadata, not through the typed domain.
- **Store/data integration**: only the traits exist here. A `data` crate must implement
  `AllocationProvider`/`QuoteProvider` (returning `PlanningError::TimeoutError`/`ValueError` for
  recoverable quote failures); a `store` crate must implement `SnapshotStore::save_snapshot`
  (returning the sha256 hex id) and `RunArchive::action_plans` (reading
  `run["result"]["action_plans"]`, mapping each plan through `ArchivedPlan`). Converting a live
  `Store`/run record to `ArchivedPlan`, store snapshot hashing and the real network providers are
  not exercised in this crate; the driver/test fixtures emulate them (canonical sha256, in-memory
  archives) so the planning logic's call pattern and error handling are covered. `review_plan`
  thus reports a missing run only as the adapter's error; "运行不存在" is the store's text, not
  this crate's.
- **Mutation semantics**: Python mutates the caller's allocation dict/plan dict in `persist_plan`
  and `build_plan` returns shared metadata references; the Rust API takes `&Allocation` (immutable)
  and `&mut Plan` for persist. The observable single-call results/bytes are matched; object
  identity/aliasing is not.
- **`render_plan`/`review` formatting for NaN/Inf**: not reachable from validated inputs; Python
  format outputs `nan`/`inf` while Rust's fixed formatting would print `NaN`/`inf`; only a concern
  for out-of-domain hand-built values.

Next step (lead/user): wire `rust/qagent-planning` into the CLI/review/plan commands once the
`data` provider and `store` adapter crates expose the five traits, and decide whether the 447
recorded bridge exploration cases need any extra compatibility layer (they are outside the typed
domain above).
