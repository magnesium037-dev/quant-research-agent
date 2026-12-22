# `episode_runtime.py` + `episode.py` + `episode_runner.py` → `rust/qagent-episode` — direct port (ADR-007)

Status: **direct pure-Rust port complete for the declared domain, verified by a Python↔Rust
differential/golden and offline tests. NOT a rust-anything bridged unit and no unit `gate` is
claimed. NOT wired into `rust/app`; `rust/MAP.md` untouched (lead integrates); no commits/pushes.**
No PyO3 and no Python runtime in the crate; original Python and other crates untouched.

## 复审（REVIEW.md）修复 — 2026-12-20 22:15

已按 `REVIEW.md` 的 F1–F10 修复并重验；下方“Verification numbers”为**初次交付**数字，
文末“复审后数字”为当前数字。

- **F1**：`review_projection` 110,000 上限改为 Python 字符数（`text.chars().count()`），
  中文长决策（48k 汉字 / 145k 字节）成功，>110k 字符仍拒。
- **F2**：`src/time.rs` 改为自实现的 Python `datetime.fromisoformat` 子集（5 种原差异
  形态：`...z` 拒、`... +08:00` 收、`dateZ`/`date+offset` 拒；`+08`/`+0800`/
  `+08:00:00`、逗号小数、>6 位小数截断、basic/week date、空格分隔、`Z` 仅大写、naive
  拒）。24 形态探针对照 + `source_timestamp_forms` / `assess_timestamp_forms` 差分。
- **F3**：删除 Rust 独有 `QAGENT_EPISODE_SOURCES`；默认资料包与协议文件固定按
  `resource_path` 查找（源码树 → 可执行文件旁 `resources/qagent/knowledge`、
  `resources/knowledge`、`knowledge` 及父级 `resources`）。`default_archive_env_ignore`
  差分（两语言都在该变量存在时运行）。
- **F4**：export 失败路径改为 Python `OSError` 子类与原文：`create_dir_all`/原子写
  `std::io::Error` 映射 `FileExistsError`/`PermissionError`/`FileNotFoundError`/`OSError`，
  `[WinError N]`/`[Errno N]` + repr 风格路径（Windows 反斜杠转义）、`os.replace` 双路径；
  `export_blocked` 差分（`episode_exports` 为普通文件）一致。
- **F5**：`trajectory::position` 对 list 未命中、dict 行缺 `quantity` 返回 `(Some(0.0), None)`；
  缺 symbol 的 list 持仓 `final_position_flat` 为 True；`trajectory_list_positions` 差分。
- **F6**：`render_episode` 缺 `opportunity` 输出 `{}`；`render_missing_opportunity` 差分。
- **F7**：`review_projection` 引用来源无 `content` 且 `facts` 假时默认 `""`；
  `projection_missing_content` 差分。
- **F8**：新增 `py_strip`（Python `str.isspace()` 集合：Unicode 空白 + U+001C..U+001F），
  用于 `validate_decision` 文本/`opportunity` 事件与假设；`control_whitespace` 差分。
- **F9**：新增 `episode::casefold`（常用折叠：`ß/ẞ→ss`、`ς→σ`、`µ→μ`、`ſ→s`、Latin
  连字，普通字符走小写）；`search_casefold` 差分（`Straße`/`STRASSE`/`ss`）。完整
  Unicode CaseFolding 表仍未内嵌（known-limit）。
- **F10**：
  1. Runner 透传：`RunOptions` 增 `model: Option<String>`、`client: Option<ClientSlot>`
     （`Arc<dyn Any + Send + Sync>` 不透明客户端槽，backend 下转）；`RunRequest<'a>`
     增 `model`、`client`、`on_progress: Option<ProgressCallback<'a>>` 并转发到每次
     `run_research`（含 review 轮）；runner 仍在 `episode_decision` 调用同一回调。
     单测断言 `model/client/on_progress` 透传与事件顺序；差分 `runner_partial`
     断言 model 与 `tokens`/`episode_decision` 事件。
     **兼容性**：`RunOptions`/`RunRequest` 新增字段（`RunOptions` 有 `Default`；
     `RunRequest<'a>` 新增生命周期参数），直接构造 `RunRequest` 或穷举 `RunOptions`
     字面量的外部代码需加 `<'_>`/`..Default::default()`；app 当前只用
     `status/export/trajectory/assess`，未受影响。`RunReply`/`run_episode`/`export_episode`
     签名未变。
  2. `DataClientProvider::clock` 现通过 `EpisodeDataProvider::clock()` 供
     `create_episode` 在未显式传 `options.clock` 时默认使用（`_today()`/`created_at` 与
     provider 同源）；`FixtureProvider` 默认 `None`。
  3. 资源路径：移除环境变量，固定多候选 `resource_path`（开发树 + 安装态可执行文件旁）；
     新增 `load_default_protocol()`；打包要求把 `episode_pilot_sources.json` 与
     `expert_protocol.json` 放到 `resources/qagent/knowledge/`（或 `knowledge/`）随二进制。
  4. `load_protocol` 对齐 `expert._read_json(..., 32_000)`：缺文件 `FileNotFoundError`
     Python 原文、>32k `研究资料超过大小上限`、非 UTF-8/无效 JSON `研究资料不是有效
     UTF-8 JSON`、非 dict 或 `schema_version` 非 int 1 `研究资料版本无效`；
     `load_protocol_forms` 差分 + 单测。`make_context` 将 `home` 解析为绝对路径写入
     context。`bridge::record_tool_value` 的 `call_id` 改为 `&serde_json::Value`
     （与 `agent.EpisodeBridge` 一致，字符串化存账）。
  5. 仍未接线范围不变：app 只接 `status/export/assess`；`create/run`、真实
     `agent.run_research` 循环、`EpisodeBridge` 真实运行、`DataClientProvider` 真实取数
     未在此轮验证；`bridge::*` 仍未在真实 agent 循环中运行。

## Files

- `Cargo.toml`, `Cargo.lock`, `.gitignore` — standalone workspace. Deps: `qagent-core`
  (calendar/frame/rank-momentum/PyValue), `qagent-data` (`DataClient`/`Clock`/`PyDateTime`/
  date helpers), `qagent-paper` (`Dec` 28-digit Decimal, `Json` tree, canonical JSON writers,
  `persist::{atomic_replace, resolve_path, io_error}`), `jiff 0.2`, `serde`/`serde_json`
  (bridge), `sha2`, `uuid`, `regex`. Windows/Linux byte-lock FFI is raw (`LockFileEx`/`flock`).
- `src/episode.rs` — `episode.py`: snapshot creation with 66-session warmup and 1..1250
  execution sessions, frozen evidence availability (15:00 +08:00 close cutoff, date-only =
  end of day), opportunity freeze, account/portfolio views, 12 program metrics with
  canonical `metric_refs`, episode-level decision ledger validation, sell-before-buy next-open
  matching (`quantize(1e-12, ROUND_DOWN)`, 5bp fee, prior-close sizing, cash/position
  invariants), `_mark` drawdown, position anchors from persisted steps, sample-origin
  provenance, counterfactuals (`cash`, `buy_hold_50pct`, `delayed_3_sessions_50pct`,
  `fixed_momentum_60_2_weekly` via `qagent-core::rank_momentum`), review immutability,
  atomic audit binding, trajectory export.
- `src/runtime.rs` — `episode_runtime.py`: six tool schemas (exact property/required order and
  Chinese descriptions), prompts, per-run context, bounded tool dispatch + guards, review
  projection (cited-source archive dedup + facts/content rule, 110 000-char bound), tool audit
  recording, finalize, run report rendering.
- `src/runner.rs` — `episode_runner.py`: `run_episode` over an injected `RunnerBackend`
  (`agent.run_research` adapter), own-run attribution, partial/continue/stream rules, review
  trigger, assessment; `export_episode` (`episode_exports` trajectory/report/assessment,
  redacted, atomic); `ProgressCallback`.
- `src/trajectory.rs` — **temporary embedded direct subset of `trajectory.py`** (see below):
  `validate_decision`, `assess_episode`, `render_episode`, `clean`, `encoded`.
- `src/bridge.rs` — `serde_json::Value` adapter matching `qagent-agent`'s `EpisodeBridge`
  hook (`episode_tools_value`, `make_context_value`, `review_mode`, `initial_messages_value`,
  `dispatch_episode_value`, `record_tool_value`, `finalize_context_value`,
  `render_run_value`). Internal state stays on `qagent_paper::Json`; conversion happens at the
  boundary. `qagent-agent` should enable `serde_json` features `preserve_order` +
  `arbitrary_precision` so field order and int-vs-float tokens survive the bridge.
- `src/provider.rs` — `EpisodeDataProvider` (`get_calendar` + `get_history(source,...)`),
  `DataClientProvider` (production: `DataClient::get_history` / `get_tencent_history`, explicit
  source, no fallback), `FixtureProvider` + call log. `HistorySource::{Akshare,Tencent}`.
- `src/persist.rs` — `home/episodes/<id>.json` symlink/escape guards, 5 s non-blocking
  byte lock (`TimeoutError("Episode is busy")`), atomic canonical save, 50 MB bound,
  `_load` (version/episode id/snapshot SHA-256/int cursor/steps/attempt cap) → fixed
  `"Episode unavailable or invalid"`.
- `src/time.rs` — `_timestamp`/`_when`: date-only end-of-day +08:00, aware ISO required,
  naive rejected; 15:00 cutoff; ISO week year/week for weekly momentum; date text equality.
- `src/json_ext.rs` — Python JSON helpers over `Json`: both default-separator writers
  (`json.dumps` with `, ` / `: ` for the size bounds, `study_method_sha256`,
  `encoded`/`initial_messages`), Python truthiness/equality (`bool == 1`, order-insensitive
  objects), `str/repr`, in-place key set/merge.
- `tests/make_fixtures.py`, `tests/fixtures/scenarios.json` (35 cases, 259 ops),
  `tests/differential.py`, `tests/golden/scenarios.expected.jsonl` (259 lines, **4,939,951
  bytes**), `tests/golden.rs`, `tests/episode_test.rs`.
- `src/bin/episode-driver.rs` — offline differential/golden driver (synthetic frames; scripted
  agent loop for runtime/runner scenarios; no network). Its scripted loop mimics the agent
  wrapper (error payload shape, `record_tool`, `finalize_context`), **not** the real agent
  loop/schema validation.

## Public interface (wiring)

- Episode core (`episode`): `create_episode(home, start, end, &CreateOptions)`,
  `observe_episode`, `set_episode_opportunity`, `analyze_episode(home, id, symbol, lookback)`,
  `search_episode_evidence(home, id, query, limit)`, `decide_episode(home, id, decision,
  &DecideOptions{expected_as_of,audit_context})`, `attach_episode_audit`,
  `review_episode`, `save_episode_review(home,id,review,audit_context)`,
  `episode_trajectory`, `read_state`, `read_state_text`, `episode_as_of`.
  `CreateOptions`: symbols (None → `["510300"]`), initial_cash (Json default `100000`),
  histories (`HashMap<String,HistoryInput>`), calendar (`Vec<Date>`), history_source,
  sources (`SourcesInput::DefaultArchive | Value(Json)`), opportunity, provider, clock.
  Test hook: injectable `Clock` (`FixedClock`) fixes `created_at`/`_today`; ids stay random.
- Runtime (`runtime`): `episode_tools()`, `make_context(home, id, protocol)`,
  `initial_messages(context, question)`, `dispatch_episode(context: &mut Json, name,
  arguments)`, `record_tool`, `finalize_context`, `render_run(Option<&Json>, answer,
  &mut failures)`, `review_projection`, `load_protocol`; `PROTOCOL_ID`, `PROMPT_VERSION`,
  `QUESTION`, `REVIEW_QUESTION`.
  **Difference from Python:** `make_context` takes the study protocol JSON explicitly
  (`load_protocol(knowledge/expert_protocol.json)`) instead of importing `expert.py`; the
  selected method keys and its `study_method_sha256` (default-separator sorted JSON SHA-256)
  match the original.
- Runner (`runner`): `run_episode(home, id, &RunOptions, &dyn RunnerBackend,
  Option<ProgressCallback>)`, `export_episode(home, id)`; `RunnerBackend::run_research(
  &RunRequest{home,episode_id,question,stream}) -> EpisodeResult<RunReply{run_id,status,
  episode_steps}>`. `RunOptions{steps,include_review,continue_after_partial,stream}`.
  The app adapter maps `agent.run_research` to `RunRequest`/`RunReply`; `on_progress` is
  called by the runner for `episode_decision` (the agent's own intermediate events stay in
  the agent).
- Bridge (`bridge`): `serde_json::Value` wrappers listed above; app/agent wiring calls these
  from its `EpisodeBridge` implementation. `make_context_value` also sets `run_id`, `model`,
  `model_run` (the agent hook sets the same fields after `make_context`).
- Data: implement `EpisodeDataProvider`; `DataClientProvider::new(Arc<DataClient>,
  Arc<dyn Clock>)` is the production path. `create_episode` returns a clear
  `"Episode data provider is not configured; inject histories for offline use"` error if
  neither histories nor a provider is supplied (typed replacement for an implicit network
  call).

## Reused from dependencies (not copied)

`qagent_paper::{Json, Dec, decimal::PREC, persist::{atomic_replace, resolve_path, io_error}}`;
`qagent_core::{validate_calendar, validate_frame, TradingCalendar, CalendarInput, RawDateFrame,
RawIndex, FrameInput, DailyFrame, rank_momentum, MomentumSeries, PyValue}`;
`qagent_data::{DataClient, HistoryFrame, Clock, FixedClock, SystemClock, PyDateTime,
parse_py_date, format_date, date_to_days, days_to_date}`. The Python `_decimal`, `_digest`,
`_save` helpers are replaced by these crates; only episode-specific logic lives here.

## Python semantics kept (differential-verified)

- `create_episode`: symbol/date/cash/history-source validation, `date.fromisoformat` text
  equality, six-year bound + today exclusion (+08:00), calendar coverage/warmup/1250 sessions,
  injected-history exact symbol coverage, hfq-only frames, `validate_frame` (sliced window),
  metadata source 200 / fetched_at 80 truncation, synthetic detection only for injected
  histories, snapshot key set + SHA-256, initial account strings, episode/step UUID hex,
  created_at UTC isoformat, atomic save under lock, observation from the in-memory state.
- `_source_snapshot`: archive load/size (2 MB), `{"sources":...}` unwrap, `source_id` vs `id`
  fallback and append position, unique IDs/titles/150-char bound, timestamp validation,
  facts→content join (`"\n".join(str(statement))`), content 50 000 bound, final 2 MB default-dump
  bound. `DefaultArchive` uses fixed `resource_path("episode_pilot_sources.json")`
  (`<manifest>/../../src/qagent/knowledge/...`, cwd `src/qagent/knowledge/...`, then packaged
  `resources[/qagent]/knowledge/...` / `knowledge/...` next to the executable; no environment
  override — see the REVIEW fix section).
- Arithmetic: `Decimal(str(value))` (bool/non-finite rejected), exact 28-digit context for
  `_execute`/`_mark`/`_account_view`/`_metrics`/baselines; Python exponent-preserving
  account strings (`0E-12` etc.); sell-before-buy; `min(delta, cash/price/(1+FEE))`;
  quantize ROUND_DOWN 1e-12; sequential Decimal sums; Python 3.12 Neumaier float sum for
  the 20-day mean/variance (`volatility_20d_annualized` — discovered by differential);
  float rendering via CPython repr.
- Metrics key order/names/units; 66-session warmup makes lookback 60..120 produce 66 bars at
  cursor 0; `metric_refs` order symbols→names then portfolio; `observe` exposes only
  portfolio refs; `_metric_values` records all symbol + portfolio refs with units
  `hfq_price_units`/`ratio`/`research_cash`.
- Availability: sources filtered by `available_at <= day 15:00 +08:00`, date-only = end of
  day, timezone-aware required; query token search over default-separator
  `json.dumps(row)` casefolded; sort by `(available_at, source_id)` descending; limit 1..10,
  query ≤500; date-only source appears from the next day; `as_of` vs "future" evidence.
- Decisions: `_validate_decision` (30 000 default-dump bytes, action/symbol, reasoning 1..3000
  stripped, hypothesis ≤1000 including empty, 3..6 alternatives with 1..1500 reasons,
  risk_plan/management objects, optional max_loss_pct 0..100 via Decimal, uncertainties ≤20,
  evidence≤10/metric≤20 current + unique, hold/wait target null, buy/increase/reduce/sell
  position & current-weight Decimal semantics, target 0..0.6, float target). `episode_runtime`
  additionally runs `trajectory.validate_decision` first (exact key set, normalized text,
  alternatives distinct, risk string→list, management status, etc.) and requires 2 cited
  sources for the first buy and a metric ref for every trade.
- `decide_episode`: attempt cap 2500 before stale; stale attempt audit and saved state before
  `"Stale episode observation; no action executed or later prices returned"`; completed
  error; audit context bounds/`tool_log` pop/type error after execution; row key order,
  `audit_attached = bool(tool_log)`; in-memory return order; `cursor += 1` + attempt row;
  concurrent writers serialize via in-process gate + OS byte lock (one advances, one stale).
- Audit binding: 100-row bound, idempotent identical retry, immutable different log, digest.
- Anchors: derived only from persisted executed steps; cleared when after-qty 0; entry
  requires before 0 + buy + symbol + positive buy fill; returned in declared symbol order
  for currently held symbols; bounded ≤5; recent-step view excludes tools.
- Baselines: same `_execute`/`_mark`; delay 3; fixed momentum 60/2 weekly trades on ISO week
  change using `days[index-1]` vs `days[index-61]` close, `rank_momentum(...,2)` weights
  (.495), no backfilled entry; no automatic liquidation; excess return added last.
- Review/save: completed-only, deep-copied public review, immutable equality (order-insensitive
  object equality, `True == 1` number semantics), public_review appended to review result,
  trajectory opportunity merge overrides `symbols/initial_as_of/price_basis/initial_cash`
  in place; review projection fields, facts/content rule, `daily` removal, 110 000 default-dump
  bound.
- `episode_runtime`: tool schemas/prompts (byte-equal through `rt_tools.raw` and message
  content), context fields, `_ids` update, metrics context records (`unit` always
  `program_value`), repeated decide returns first step copy, outcome/review guards,
  `outcome_seen` set only after successful projection, review stored as save result,
  `record_tool` status/order, finalize attaches the same log to each step, `render_run`
  decision filtering/gaps/review gap/answer/failures.
- Runner: steps validated before any I/O, own run-id attribution, one-counted-but-gap stops
  unless `continue_after_partial`, decision phase stops on completed observation, one review
  run when completed and no truthy review, exact error texts, `runs` phases, result order,
  assessment at the end; export clean + pretty JSON + report + assessment (trailing `\n`,
  `.memory-` atomic temp), `paths`/assessment.
- temporary `trajectory` subset: `validate_decision` (all branch texts/normalization),
  `assess_episode` (14 checks, time isolation, tool/source/metric binding, fill timing/entry/
  exit, managed position, final flat, declined/open/closed/incomplete classification,
  `complete`/`countable`/gaps dedup/domain review), `render_episode` (Chinese report, JSON
  pretty blocks, origin labels, gaps), `clean` (env keys + `sk-…` redaction, allow_nan false).

## Verification numbers (2026-12-20, Windows x64, Rust 1.99.1, Python 3.12.10)

- `cargo test --offline` (manifest `rust/qagent-episode/Cargo.toml`): **10 passed, 0 failed,
  0 ignored** — 4 lib unit tests (`json_ext` 2, `time` 2), 5 `tests/episode_test.rs`, 1
  `tests/golden.rs`; the golden test replays 259 lines in ~8 s.
- `cargo clippy --offline --all-targets -- -D warnings`: **clean (0 warnings)**.
- `cargo fmt -- --check`: **clean (exit 0)**.
- `tests/differential.py` (offline; original `qagent.episode` / `episode_runtime` /
  `episode_runner` / `trajectory` / `agent.clean`, `.venv`, Pandas, temp homes; Rust
  `episode-driver`): **35 scenarios / 259 ops; 259/259 byte-exact (canonical JSON + state
  text + report text + schema raw strings); mismatches: 0; 135 scenario assertions passed;
  golden 4,939,951 bytes; golden fresh (stale 0, matches True)**. Random 32-hex episode/step
  ids are normalized to `<ID>` with hex-run boundaries (64-hex snapshot/audit/review hashes are
  compared literally); homes normalized to `<HOME>`. No known-diffs/relaxed comparisons.
- Original Python tests unchanged: `unittest tests.test_episode tests.test_episode_runtime
  tests.test_episode_runner` → **31 passed**; `tests.test_episode_integration` → **7 passed**
  (4.3 s). No network used; no real model called.
- Scenario coverage: complete buy/increase/hold/reduce/sell/wait lifecycle + review + export;
  source availability/date precision/future evidence; future-bar invariance; prior-close
  sizing/cash conservation; gap partial fill; action semantics/weight cap; current+known refs;
  stale/restart; concurrent writers; premature/immutable review; four baselines incl. weekly
  Monday momentum; multi-symbol shared cash; missing days + explicit universe coverage; provider
  failure/success (akshare & tencent, calendar provider); audit idempotence/immutability;
  safe IDs/tampered snapshot; sample-origin provenance; metric/portfolio refs; opportunity
  freeze; anchor window/reentry/five-symbol bounds + injected metadata; default archive;
  runtime tool schemas/messages both phases; runtime lifecycle (6 rounds + review via
  dispatch/record/finalize/render); runtime guards (early outcome, missing research, forged
  ref, double decide, review guard); oversize outcome projection lock; runner partial/foreign/
  budget/finished-review/full lifecycle+review; export.

Reproduce from the repository root:

```powershell
cd rust\qagent-episode
F:\环境\rust\cargo\bin\cargo.exe test --offline
F:\环境\rust\cargo\bin\cargo.exe clippy --offline --all-targets -- -D warnings
F:\环境\rust\cargo\bin\cargo.exe fmt -- --check
cd ..\..
$env:PYTHONPATH = 'src'
.venv\Scripts\python.exe rust\qagent-episode\tests\make_fixtures.py          # regenerate scenario fixture
.venv\Scripts\python.exe rust\qagent-episode\tests\differential.py           # compare + golden freshness
.venv\Scripts\python.exe rust\qagent-episode\tests\differential.py --write-golden
```

`differential.py` needs `rust\qagent-episode\target\debug\episode-driver.exe` (built by
`cargo test`/`cargo build --bin episode-driver`); `--rust-bin` overrides. The golden test
needs no Python.

## Not covered / declared limits (do not claim these)

- **Embedded trajectory subset**: `trajectory::{validate_decision, assess_episode,
  render_episode, clean, encoded}` are a temporary direct implementation inside this crate
  because `rust/trajectory` is still a PyO3 bridge crate (blocked/unwired) and the planned
  `qagent-trajectory` direct crate does not exist. `assess_episode`/`render_episode` cover the
  episode trajectory domain used by runner/export/runtime; other `trajectory.py` entry points
  (e.g. standalone memory/action-plan reporting) are not re-exported. **Extraction plan:** move
  `src/trajectory.rs` (plus its tests/golden slices) into a new `rust/qagent-trajectory` crate,
  re-export or depend on it from `qagent-episode`, then delete the embedded module; the bridge
  wrappers and episode tests stay unchanged.
- **Agent loop**: `run_research` itself, tool-schema validation, SSE/OpenAI streaming, the
  memory loop, tool caching (`cached=True` only supported as a `record_tool` flag), and error
  wrapping are in `qagent-agent`. The Rust driver's scripted loop mirrors the wrapper
  semantics for runtime/runner scenarios but is not the real agent. Tool results returned to
  the model include `add_sources` citations / `model_tool_payload` truncation in the real
  agent; those are agent-side and not compared here.
- **CLI/app wiring**: no `qagent episode` commands in this crate, no MAP registration, no app
  replay. `DataClientProvider` compiles but is only construction-tested; the offline
  differential uses `FixtureProvider`/injected histories. No live AKShare/Tencent probe.
- **Provider errors outside the per-symbol create loop**: `get_calendar` errors propagate
  (production adapter) and are not in the differential; per-symbol history errors are
  collapsed to the generic `"{symbol}: episode hfq history unavailable, incomplete, or invalid;
  no episode created"` (tested). An invalid `history_source` is validated in the driver
  (`"history_source must be tencent or akshare"`), since the typed Rust API takes the enum.
- **Typed boundary**: Python duck-typed inputs not representable in Rust are declared
  boundaries rather than modeled: non-dict decisions (`"Decision must be an object"` is used
  for non-object tool arguments at the runtime boundary; Python `dict(non-dict)` could raise
  TypeError/KeyError), non-`str` symbols/IDs/query/limit types, non-int `steps`/`lookback` in
  direct API calls (the driver decodes non-int steps/limits to the original error texts),
  bool/NaN/Infinity JSON tokens (the `Json` parser rejects NaN/Infinity; created states never
  contain them), pandas non-midnight/timezone/non-`DatetimeIndex` history rows (typed
  `HistoryInput::dates`/`CalendarInput`), DataFrame extra columns/order (typed frames use
  canonical OHLCV), non-string metadata attrs (`str(attrs[...])` coercion not modeled).
  `create_episode` without histories/provider returns a wiring error instead of performing a
  network call.
- **Malformed-but-rehashed state**: `_load` validates version/episode/digest/cursor/steps/
  attempts; a crafted file with a recomputed digest but broken account/snapshot shapes returns
  `"Episode unavailable or invalid"` where Python might raise later `KeyError`/`TypeError`
  (same invalid outcome for normal tampering, tested).
- **Casefold**: `episode::casefold` now folds `ß/ẞ→ss`, final sigma, micro sign, long s and
  Latin ligatures after lowercasing; the full Unicode CaseFolding table is still not embedded
  (remaining special folds are a known limit).
- **Timestamp parser**: now an in-crate Python `datetime.fromisoformat` subset covering the
  24-form probe (`+08`/`+0800`/`+08:00:00`, comma fractions, >6-digit truncation, basic and
  ISO-week dates, `T`/space, blanks before offsets, uppercase `Z` only, `±HH`..`±HH:MM:SS`),
  with naive strings rejected; obscure forms (offset fractional seconds, unusual separators)
  remain outside the subset. The default-archive timestamps (`...Z`, dates) are covered.
- **Failed atomic replace**: `os.replace` failure (simulated in `test_episode.py`) is not in
  the differential (no portable way to inject rename failure through the CLI); `atomic_replace`
  cleans its temp file on failure and the prior state is untouched by construction. State
  integrity is covered by tamper + restart tests.
- **Lock timeout / cross-process**: two-thread serialization is covered; the 5 s
  `"Episode is busy"` timeout path and a second OS process are not exercised; Unix `flock` is
  compiled only on Unix.
- **Decimal extremes**: verified through all scenarios/assertions; not fuzzed. `Dec::to_f64`
  saturates to ±inf where Python `float(Decimal)` would raise `OverflowError`; only reachable
  via absurd crafted prices/weights outside the synthetic domain.
- **`_metric_values` portfolio refs**: kept Python behavior exactly (portfolio metric values
  are recorded in steps but `assess_episode`'s tool-result binding only finds them when a
  tool result exposes the full ref map/short metrics; the integration-style runtime lifecycle
  cites symbol refs and passes, while direct portfolio-only refs may be reported as unbound —
  same as Python).
- **`clean` redaction**: covers env `LLM_API_KEY`/`FEISHU_APP_SECRET` and `sk-…` (≥12 chars);
  escaping interactions when a secret contains JSON-escaped characters are approximated by
  dump→replace→parse like the original.
- **`episode_tools` definition**: the crate builds the exact `{"type":"function","function":
  {...}}` objects itself instead of receiving `agent.definition`; output matches the Python
  replay's schema byte-for-byte through `rt_tools.raw`.

Next step (lead): wire `qagent-agent`'s `EpisodeBridge` to `bridge::*` (with `preserve_order`
+ `arbitrary_precision` serde_json), adapt `agent.run_research` to `RunnerBackend` and
`DataClientProvider` in the app, register this unit in `rust/MAP.md` with the numbers above,
and extract `src/trajectory.rs` when a direct `qagent-trajectory` crate lands.

## 复审后数字（2026-12-20 22:18）与剩余项

- `cargo test --offline`：**12 passed, 0 failed, 0 ignored** — lib 5（含新增 24 形态
  `python_fromisoformat_forms_match_probe`）、`tests/episode_test.rs` 6（新增
  `reviewer_boundaries_and_protocol_validation`，并在 runner 测试断言
  `model/client/on_progress` 透传与事件）、`tests/golden.rs` 1（306 行离线回放，
  ~9.8 s）。
- `cargo clippy --offline --all-targets -- -D warnings`：**clean**；`cargo fmt -- --check`：
  **clean**。
- `tests/differential.py`：**46 场景 / 306 ops；306/306 一致，0 mismatch；166 条场景
  断言通过；golden 306 行，5,148,477 bytes，stale 0，matches True**。新增/更新：
  `review_projection_utf8`、`source_timestamp_forms`、`assess_timestamp_forms`、
  `trajectory_list_positions`、`render_missing_opportunity`、`projection_missing_content`、
  `control_whitespace`、`search_casefold`、`export_blocked`、`default_archive_env_ignore`、
  `load_protocol_forms`、`runner_partial`（model + events）。差分进程设置了
  `QAGENT_EPISODE_SOURCES=<envonly>` 以证明两语言都忽略它。
- 原 Python 测试未改、未重跑（上轮基线 31+7 通过；本轮仅改 Rust/差分/fixture/golden）。
- **剩余/未覆盖**：

  - F9 仍非完整 Unicode casefold（无完整 CaseFolding 表）：`ß/ẞ`、`ς`、`µ`、`ſ`、Latin
    连字之外的特殊折叠（如某些亚美尼亚/格鲁吉亚/切罗基字符、CJK 兼容）未覆盖；`search`
    的普通大小写与测试的 `Straße` 已覆盖。属已知限制，差分的 `search_casefold` 只覆盖
    上述映射。
  - F4：`episode_exports` 为普通文件 → `FileExistsError` 已差分/单测；只读目录 →
    `PermissionError`、`os.replace` 失败双路径文案未在差分覆盖（仅代码路径实现，未注入
    失败）；Unix 文案用 `[Errno N]` 分支未在 Windows 实跑。
  - F2：24 形态探针已覆盖；极端 `fromisoformat` 形态（ordinal 日期、offset 小数秒、
    多字节分隔符等）未穷举；`_when` 非字符串/长度 >80 行为保持（>80 返回 None/拒绝）。
  - F10：`bridge::*` 与 `EpisodeBridge` 仍未在真实 `qagent-agent` 循环运行（只由
    `qagent-agent` 的 `preserve_order`+`arbitrary_precision` 配置与类型签名核对）；
    `RunOptions.client` 是不透明 `Arc<dyn Any>`，`qagent-agent` 适配器需下转
    `Arc<dyn ModelClient>` 或改用自身持有；`app` 仍未接 `create/run`；`DataClientProvider`
    真实取数/日历错误未验证；安装态资源路径只实现候选搜索，未构建安装包验证。
  - 既有“未覆盖”清单中的其余项仍有效：锁超时/跨进程、`os.replace` 状态注入、50MB/2MB/32KB
    磁盘满边界、malformed-rehashed 状态的 panic 面（本轮未改 `_load`/`baseline` 的
    `index-1`/`index-61` 越界风险；仅正常状态路径有测试）、超大整数 `py_eq`、真实模型/
    SSE/工具缓存、未跑全量原 Python 测试。

## REVIEW-2（G1–G7/G10）修复 — 2026-12-21 21:15

- **G1**：`parse_when` 不再套用 `parse_stamp` 的 80 字符上限；80 字符限制只在
  `evidence_timestamp`。`assess_timestamp_edges` 覆盖 86 字符长小数秒。
- **G2**：时间戳解析补齐：`Z`/`z` 不能作日期时间分隔符；时间与偏移/`Z` 间只允许单个
  空格或制表符；basic ISO 周日期 `2024W011`；`HH` 仅小时；空小数 `10:00:00.`；
  偏移 `.5` 小数秒与 `:FF` 第 4 段；偏移分量按总秒归一（`+08:60`→`+09:00`）；
  4 段偏移；`z+08:00`（小写 z 在时区前忽略）；`T10:00:00 Z`（单个空格）等。
  `timestamp_grammar_edges` 覆盖 6 拒 + 10 收形态，`assess_timestamp_edges` 覆盖
  6 拒 + 10 收 + 2 长形态；`parse_time_part`/`parse_offset_micros` 直接计算微秒，
  偏移可带小数。
- **G3**：新增 `runtime::record_tool_json`（`call_id: &Json` 原样保存）；`record_tool(&str)`
  保持旧签名（字符串）。`bridge::record_tool_value` 不再字符串化非字符串 `call_id`
  （`None/0/false/5/5.0/[]/{}` 原值与类型保留）；`assess_tool_call_ids` 差分验证
  `_successful` 真值语义（`None/0/false/""` 失败，`5/5.0/[...] / {...}/"call-1"` 成功），
  `bridge_record_call_id` 差分验证 9 种 `call_id` 原值；新增单测。
  **兼容性**：`record_tool` 签名不变；新增 `record_tool_json` 导出。
- **G4**：
  - `ProgressCallback<'a>` 改为与 `qagent-agent` 同型
    `&'a mut (dyn FnMut(&str, serde_json::Value) + Send)`；`RunRequest.on_progress` 同型；
    `RunnerBackend::run_research(&self, request: &mut RunRequest<'_>)`（可变引用以便后端
    调用同一回调）；runner 在 `episode_decision` 用 `Value` 回调；后端事件（`tokens`）与
    runner 事件顺序由差分断言。新增单测验证 `+ Send` 类型与回调调用。
    **兼容性**：`RunnerBackend` 实现签名由 `&RunRequest` 改为 `&mut RunRequest<'_>`；
    `RunRequest` 不再 `Clone`（含 `&mut` 回调）；`RunRequest<'a>` 保持生命周期参数。
    app 目前未实现 `RunnerBackend`（只接 status/export/assess），未受影响。
  - `ClientSlot` 保持 `Arc<dyn Any + Send + Sync>`，新增 `ClientHolder<T: ?Sized>`、
    `client_slot(Arc<T>)`、`downcast_client::<T>(&slot)`，可构造 `Arc<dyn ModelClient>`
    槽并下转；单测用本地 `dyn DummyModel` 验证。
  - `run_episode` 入口用 `resolve_path(home)` 解析一次；`RunRequest.home`、存储读取、
    `RunRequest.home` 差分与单测断言（传入带 `.` 的 home）。
- **G5**：`search` 分词改为按 `py_isspace` 切分（U+001C..U+001F 作分隔符）；
  `search_split_whitespace` 差分（8 种 query）。
- **G6**：新增 `src/casefold_table.rs`（由 CPython 3.12.10 `str.casefold()` 对全部
  Unicode 标量生成的 1,530 条映射；普通字符不折叠）与 `episode::casefold` 查表；
  `search_casefold_residual` 差分覆盖 `ϐ→β`、`ŉ→ʼn`、`ΐ→ΐ` 及正向查询。
  **不再保留“344 码点已知限制”**（针对 Python 3.12.10）；表由 CPython 生成，未在 Rust
  侧逐码点重跑 1.1M 断言。
- **G7**：`python_os_error` 使用 Python `repr()` 规则渲染路径（含 `'` 选双引号、转义
  控制字符）；新增 `python_errno_error` 用于 open/写/读错误（`[Errno 13] Permission
  denied`、`[Errno 2] No such file or directory`，Windows 5→13 映射）；`load_protocol`
  目录路径、`export_q'uote` 差分覆盖；`mkdir`/`os.replace` 仍走 `[WinError N]`。
  `os.replace` 目标为目录的临时文件名差异仍固有。
- **G10**：`resource_path` 先查可执行文件旁 `resources/qagent/knowledge`、
  `resources/knowledge`、`knowledge`、父级 `resources/...`，并返回解析后的绝对路径；
  `cfg(debug_assertions)` 才追加源码树/cwd 候选（release 不再读取源码树/cwd）。
  `load_default_protocol` 缺资源时报 `FileNotFoundError`（errno 2 原文）；新增单测断言
  `resource_path` 无 `..` 且默认协议 schema 1。`make_context` 继续写绝对 home；相对路径
  直调时与 Python 保留相对 `store.home` 的差异仍在（cli/Store 路径一致）。
- **未修/剩余**：G8（list 持仓行缺非字符串 symbol 且非零）未改；G9（非对象
  `program_result`/畸形 steps 的 typed boundary）未改；G4 真实 `qagent-agent` +
  `EpisodeBridge`/假模型端到端仍未跑（仅类型/单测/差分 ScriptedBackend）；安装态打包
  资源候选未实测；`os.replace` 状态文件失败注入、malformed-state panic 面、50MB 边界、
  `py_eq` 大整数等既有未覆盖项不变；111 形态时间戳只复测了新增 18 形态，其余形态未逐项
  重跑。

### REVIEW-2 后数字

- `cargo test --offline`：**13 passed, 0 failed, 1 ignored**（5 lib + 7 `episode_test`
  + 1 golden；1 ignored 为 doc-test）— goldens 397 行 ~7.2 s。
- `cargo clippy --offline --all-targets -- -D warnings`：clean；`fmt -- --check`：clean。
- `tests/differential.py`：**54 场景 / 397 ops，397/397 一致，0 mismatch，236 条断言
  通过；golden 397 行，5,229,044 bytes，stale 0，matches True**。新增
  `assess_timestamp_edges`、`timestamp_grammar_edges`、`search_split_whitespace`、
  `search_casefold_residual`、`export_q'uote`、`load_protocol_directory`、
  `bridge_record_call_id`、`assess_tool_call_ids`；`runner_partial` 记录 `home`/`model`/
  `events`。

## G8/G9 后补修复 + 真实 agent 端到端（2026-12-21 22:57）

- **G8**：`trajectory::position` 的 list 行查找把缺失 `symbol` 视为 `None`；`assess_episode`
  的 `final_position_flat` 额外按原始值检查列表持仓行缺/非字符串 `symbol` 且非零数量的
  情况；差分 `trajectory_list_positions_unsymbolized`（`{"positions":[{"quantity":5}]}`
  → `final_position_flat=false`）。
- **G9**：`review_projection` 对非对象 `program_result` 返回
  `AttributeError: '<list|int|str> object has no attribute 'items'`（Python `.items()`
  原文）；差分 `projection_non_object_program`（`[]`/`5`/`"x"`）。畸形 `steps`（非 list）
  仍未逐一模拟 Python 迭代异常（typed boundary）。
- **真实 e2e**：新增独立 `rust/qagent-integration`（path 依赖 `qagent-agent` 与
  `qagent-episode`）实现 `EpisodeAgentBridge`（`qagent_agent::EpisodeBridge`）与
  `AgentRunnerBackend`（`qagent_episode::RunnerBackend` 调真实
  `qagent_agent::run_research` + `ScriptedModelClient`）。`tests/e2e.rs` 真跑通完整
  episode：observe/search/analyze 工具调用 → 6 日 buy/increase/hold/reduce/sell/wait →
  episode_outcome/episode_submit_review → 评估 `closed_trade_episode`（0 gaps、非
  countable、pending_human）→ export 文件。详见 `rust/qagent-integration/PORT-NOTES.md`。
  未改动 `qagent-agent`/`qagent-llm`/`app`。
- **数字（当前）**：`qagent-episode` `cargo test --offline` **13 passed, 0 failed, 1
  ignored**（5 lib + 7 episode_test + 1 golden）；`clippy -D warnings`/`fmt --check`
  clean；差分 **56 场景 / 401 ops，401/401 一致，0 mismatch，240 断言**；golden
  **5,230,638 bytes**，stale 0、matches True。`qagent-integration`：**1 passed**（e2e
  ~3.4 s），clippy/fmt clean。

## REVIEW-3（N1/N2/N3）修复 — 2026-12-22 02:10

- **N1**：`qagent_agent::EpisodeBridge::render_run` 的 `failures` 改为 `&mut Vec<String>`
  （仅改 `rust/qagent-agent/src/loop_.rs` 的 trait、调用点与两个测试 Fake 实现；未动
  app/Python/其他 crate）。episode `render_run` 追加的“未形成已执行决策/未保存完整结果与
  反事实复盘”缺口现回传 agent 的共享 failures，agent 在 render 后按 Python 语义把
  `completed` 降为 `partial`。`EpisodeAgentBridge::render_run` 直接透传同一 `&mut` 列表。
  新增真实 agent+假模型负向 e2e `missing_review_submission_propagates_gap_and_marks_partial`
  （6 日完整决策后，复盘模型只回文本、不调 `episode_submit_review`）：agent 复盘运行
  `status=partial`、报告含“未保存完整的结果与反事实复盘。”与“运行缺口”、runner
  `errors=["结果与反事实复盘尚未完整保存。"]`、batch `status=partial`、`generated_steps=6`、
  `episode_status=completed`、`runs[6]` 为 `(review,partial)`、trajectory review 未保存、
  assessment `review_recorded=false`/`research_chain_complete=false`/
  `structurally_complete=false`/`sample_kind=closed_trade_episode`/gaps 含“缺少对决策与假设
  的事后复盘。”。Python 同场景参考探针输出：`review_run_status: partial has_gap: True
  review_saved: False`、`batch_status: partial ... errors: ['结果与反事实复盘尚未完整保存。']`
  ——逐项一致。`qagent-agent` 回归：`cargo test --offline` **38 passed**（34 lib + 1 golden
  ~150.8 s + 3 integration）、`tests/differential.py` **159/159 matched, 0 mismatched**；
  golden 未改且通过（trait 只改 failures 可变性，不影响 agent golden）。
- **N2**：`parse_offset_micros` 冒号段强制前 1–3 段恰 2 位；第 4 段仅作 `:FF` 分数位
  （任意非空数字串，映射为秒的小数），且与 `.`/`,` 分数互斥（`+08:00:00:00.5`/
  `+08:00:00:50.5` 拒）；`+08:00:00:0`/`:000`/`:500`/`:509` 收，`+8:00`/`+08:0`/
  `+008:00`/`+08:000`/`+08:0:0`/`+08:00:0`/`+08:00:000`/`+08:000:00` 拒。
- **N3**：带偏移时，时间后的单个空格/制表符仅对整秒时间允许（`10:00:00 +08:00` 收，
  `10:00:00.5 +08:00` 拒）；末尾 `Z` 前同样仅整秒允许（`10:00:00 Z` 收，
  `10:00:00.5 Z` 拒）；小写 `z` 仅允许紧邻偏移（`10:00:00z+08:00` 收，
  `10:00:00z +08:00` 拒）。
- 新增差分 `timestamp_n2_n3_edges`（14 拒 + 8 收 create/search，22 形态）与 8+ 条断言。
- **REVIEW-3 后数字**：`qagent-episode` `cargo test --offline` **13 passed, 0 failed, 1
  ignored**（5 lib + 7 episode_test + 1 golden ~7.0 s）；clippy/fmt clean；差分 **57 场景 /
  445 ops，445/445 一致，0 mismatch，284 断言**；golden **445 行 / 5,254,718 bytes**，stale 0、
  matches True。`qagent-integration`：**2 passed**（happy + 负向复盘缺口，~3.7 s），
  clippy/fmt clean。
- **剩余**：REVIEW-3 的 N4（basic-week 无分隔等）、N5–N10 未在本轮处理；`.5` 后空格已拒但
  其他 119 形态未逐项重跑；`qagent-agent` 仅 trait/调用/测试 Fake 签名变更，未改
  app WIP（其 `EpisodeBridge` 实现若存在需同步 `&mut Vec<String>`）；真实模型/SSE/网络仍
  未验证。

## REVIEW-3 剩余（N4 + N5–N10 可测项）— 2026-12-22 21:45

- **N4 已修**（`src/time.rs`）：
  - 日期后分隔符允许小写 `z` 及数字等任意非 `Z` 单字符（`2024-01-01z10:00:00+08:00`、
    `2024-01-01010:00:00+08:00`、`2024-01-01910:00:00+08:00`、`20240101100000+08:00`）；
    basic ISO 周日期后紧接数字时不消耗分隔符（`2024W01110:00:00+08:00`）。
  - 基本时间：2–6+ 位数字，`HH`/`HHMM`/`HHMMSS` 截断、额外尾随数字忽略（`T100`/`T1000`/
    `T10000`/`T1234567`）；`T1` 拒。
  - 冒号时间支持第 4 段 `:FF` 分数秒（`T10:00:00:5`/`:50`/`:500` = .5 s），与 `.`/`,`
    小数互斥（`10:00:00:5.5` 拒）；冒号段仍强制 2 位（`10:0`、`100:00`、`100:000` 拒）。
  - 新增差分 `timestamp_n4_edges`（9 拒 + 12 收 create/search，共 42 ops）；其中
    `Z` 分隔符、`10:00:00:5.5`、`2024-01-010910...`、`2024-W01-110...`、
    `2024010110:00:00`、`100:00`/`100:000` 均按 Python 拒绝。
- **N6 已修**：`tests/golden.rs` 读取 golden 后统一 `\r\n` → `\n` 再做行/字节比较，避免
  `core.autocrlf=true` 检出误报。
- **G9 残余畸形形状已修**（`runtime::review_projection`）：非对象 `trajectory`/`row`/
  `decision`；非 list/标量 `steps`、`evidence`、`counterfactuals`；非对象 `metrics`；
  非数组/标量 `metric_refs`/`evidence_ids`；`counterfactuals` 行非对象；缺 `step_id`/
  `as_of`/`episode_id`。按 Python 报 `AttributeError`/`TypeError`/`KeyError` 原文
  （如 `'int' object is not iterable`、`'str' object has no attribute 'get'`、
  `'list' object has no attribute 'items'`、`'step_id'`）。新增差分
  `projection_malformed_shapes`（15 形态）。
- **`py_eq` 大整数**：int↔float 改为精确比较（float 必须有限且为整数，按 `{:.0}` 精确
  十进制展开后规范比较），不再把 int 转 f64；单测覆盖 `2**53+1`、`1e20`、
  `99999999999999999999`、`1.5`、`-0.0`。
- **50MB 边界**：新增 `persist::tests::oversized_state_is_refused_before_write`
  （`MAX_STATE_BYTES + 1` 的状态在写前被拒，已有 state 文件字节不变）。
- **N8 部分**：`python_errno_error` 增加 Windows 32/33→errno 13、267→errno 2；
  `py_repr` 对 0x7f 与 C1 控制字符（0x80–0x9f）按 Python `\xNN` 转义。
- **N9 文档**：`RunnerBackend` 注释写明 `on_progress` 契约（后端须保留/归还回调，
  `run_episode` 调用后取回）。
- **N1 零步负向 e2e**：`qagent-integration` 新增
  `zero_step_decision_round_propagates_gap_and_stops_batch`（决策轮模型只回文本）：
  agent `status=partial`、报告含“本时点未形成已执行决策；实际研究工具及失败已留档。”与
  `## 运行缺口`；runner batch `status=partial`、`generated_steps=0`、
  `episode_status=active`、`errors=["本轮未执行新决策，保留调查和失败，停止自动推进。"]`、
  `runs=[(decision,partial)]`；state cursor=0。Python 同场景探针输出逐项一致。
- **数字（当前）**：`qagent-episode` `cargo test --offline` **14 passed, 0 failed,
  1 ignored**（6 lib + 7 episode_test + 1 golden ~7.2 s）；clippy/fmt clean；差分
  **59 场景 / 502 ops，502/502 一致，0 mismatch，341 断言**；golden **502 行 /
  5,289,160 bytes**，stale 0、matches True。`qagent-integration` `cargo test --offline`
  **3 passed**（happy + 复盘未提交 + 决策零步，~3.0 s），clippy/fmt clean。
- **未修/剩余**：N5（app 接线/app-case 录制，按指示未改 `rust/app`）；N7 真实
  `DataClientProvider`/SQLite `Store`/owned-client/真实 SSE 与 app golden（e2e 仍用
  `MemoryStore` + 文件 episode 存储 + `ScriptedModelClient`）；N10 release 布局与
  `load_default_protocol` 缺资源实际路径（仅 debug 源码回退已测）；`_load` 超大文件
  读取路径（本轮只加写前 50MB 单测）；N8 未知 WinError 映射与非 C0/C1 非打印 Unicode
  `repr`；N4 仅覆盖本轮列出的冷门形态，未穷举 CPython 全部宽松语法（如更多畸形无分隔
  组合、时间字段溢出边界）；N2/N3 既有形态保持。`qagent-agent` 本轮未改（沿用上一轮
  38 passed / 159/159 differential）。

## REVIEW-4（R1/R9/R3）— 2026-12-22 23:45

- **R1 已修**（`src/episode.rs`）：
  - `FIXED_UUIDS` 从进程级 `Mutex` 改为 **thread-local** `RefCell<Option<VecDeque<String>>>`；
    多线程/并发 run 不再互相消费 fixture step id（新增单测：子线程未设置时回退随机 32 位
    hex、子线程自己的 guard 不影响主线程序列）。
  - 新增 RAII `UuidSequenceGuard` / `scoped_uuid_sequence(ids)`（Drop 即清理，含 panic
    展开）与 `clear_uuid_sequence_on_exit()`；旧 `set_uuid_sequence`/`clear_uuid_sequence`
    保留（app 未改仍可用，语义变为当前线程）。
  - `run_episode` 入口安装 `clear_uuid_sequence_on_exit()`：runner 正常返回/错误/panic
    展开时都会清理当前线程的 fixture 序列（单测用 `catch_unwind` 验证 panic 后不残留、
    不串到后续 run）。单线程录制顺序/现有 case 不变。
  - 验证：`rust/app --test episode_commands` **1 passed**（15 个 app golden case 在 app
    未改动的情况下通过）；`qagent-episode` 15 passed；差分 502/502。
- **R9 已补**（`qagent-integration/tests/e2e.rs`，先跑 Python 探针对齐）：
  - `forged_reference_fails_tool_and_marks_partial_without_step`：`episode_decide` 引用
    `evidence_ids=["future"]` → 工具失败 `evidence_ids: duplicated or unobserved
    reference`；agent `partial`、无 step、报告含“未形成已执行决策”+`## 运行缺口`；runner
    batch `partial`、`generated_steps=0`、`episode_status=active`、
    `errors=["本轮未执行新决策，保留调查和失败，停止自动推进。"]`、`runs=[(decision,partial)]`；
    cursor=0。与 Python 探针逐项一致。
  - `early_outcome_tool_failure_keeps_step_and_marks_partial_with_gap`：决策轮先调
    `episode_outcome` → 工具失败 `工具不在本轮白名单中`；随后 observe/search/analyze/decide
    成功；step 仍有 5 个工具（首个 failed，其余 success）、动作 buy；agent `partial`、报告
    含 `episode_outcome: 工具不在本轮白名单中`；runner batch `partial`、
    `generated_steps=1`、`errors=["决策已执行并保存，但运行含缺口；已推进日不会重做。"]`、
    `runs=[(decision,partial)]`、cursor=1。与 Python 一致。
  - `duplicate_decision_in_one_run_is_recorded_once_but_both_tools_succeed`：单次真实
    agent run 中两次 `episode_decide` 均成功且结果相同；轨迹 1 个 step、5 个工具（两个
    decide），agent `completed`、`usage.tool_calls=5`、cursor=1。与 Python 单 run 探针一致。
- **R3 离线可验证部分**（`qagent-integration` 新增 dev 依赖 `store`）：
  `real_sqlite_store_drives_full_lifecycle_with_scripted_model` 用真实 SQLite
  `store::Store` + 真实 `qagent_agent::run_research` + `EpisodeBridge` +
  `ScriptedModelClient` 跑 6 日决策+复盘：7 个 run 全 completed、`store.list_runs()` 7 行
  status=completed/kind=research 且 id 与 agent run_id 一致、轨迹 6 步+review、
  assessment `closed_trade_episode`/`research_chain_complete=true`/`countable=false`。
  仍未验证：真实网络数据/真实 owned OpenAI/SSE、release 安装布局（R3 余项）。
- **R4/R5 未改**（按低风险原则只记录）：R4 的 `_load` 超大文件/磁盘满/os.replace 注入、
  malformed-but-rehashed 状态 panic 面、跨进程锁边界仍为已知残余；R5 typed boundary 仅
  覆盖已新增的畸形形状（非对象 program/trajectory/row/decision/metrics/evidence 等），
  其余标量 `steps` 元素路径/`_contains`/`_metric_values` 组合未穷举。R6 极端 f64、
  R7 未知 WinError/非 C0-C1 repr、R8 未穷举 CPython 宽松组合保持已知限制。
- **数字（当前）**：`qagent-episode` `cargo test --offline` **15 passed, 0 failed,
  1 ignored**（7 lib + 7 episode_test + 1 golden）；clippy/fmt clean；差分 **59 场景 /
  502 ops，502/502 一致，0 mismatch，341 断言**；golden 502 行 / 5,289,160 bytes，
  stale 0、matches True。`qagent-integration` `cargo test --offline` **7 passed**
  （happy + 复盘未提交 + 决策零步 + R9 三个错误面 + 真实 SQLite Store，~4.3 s），
  clippy/fmt clean。`rust/app --test episode_commands` **1 passed**。

### REVIEW-5 R1-1 / R10（2026-12-23）

- **Thread affinity contract**: `qagent_agent::run_research` runs the async loop on the
  caller's thread when no Tokio runtime is entered (so thread-local fixture seams such as
  this crate's UUID sequence stay visible). When called from inside an existing runtime it
  moves the loop to a scoped worker thread; the caller's `EpisodeBridge` must expose the
  thread-local state through `thread_local_snapshot`/`install_thread_local`.
- `EpisodeAgentBridge` (`qagent-integration`) snapshots the episode UUID queue and installs
  it on the worker. The thread-local slot now holds `Arc<Mutex<VecDeque<String>>>`:
  `snapshot_uuid_sequence` shares the queue (does not drain/move it), `install_uuid_sequence`
  sets the worker's slot to the same queue and its guard clears only the worker's slot on
  return/error/panic. The caller keeps the remaining ids, so multi-step `run_episode` calls
  inside a runtime continue with the next id instead of losing/replaying the sequence.
- Tests: `uuid_sequence_snapshot_shares_queue_with_worker_thread` (worker consumes two ids,
  caller continues with the third; guard clears worker only). `qagent-episode` now **16
  tests** (8 lib + 7 episode_test + 1 golden, +1 ignored); differential 502/502;
  `qagent-integration` 7 tests; `qagent-agent` 48 tests; app replay 101/101.
- Still open: installation-state `episode create` DefaultArchive read (R3-1), real
  data/owned-client/SSE (R3-2), app-level forged/early-outcome cases (R9-1), R4–R8.
