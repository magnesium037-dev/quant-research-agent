# `src/qagent/agent.py` → `rust/qagent-agent` — direct pure-Rust port (ADR-007)

Status: **bounded `run_research` loop, built-in `TOOLS`/`PAPER_TOOLS`, schema validation,
dispatch, citations, memory preparation/compression/finalization, reports, cancel/error
handling and the read-only study/framework tools are ported and differentially tested
offline.** No PyO3, no Python runtime, no live model/network call in tests; the original
Python, other Rust crates and `rust/MAP.md` were not modified; nothing was committed or
pushed. `qagent-agent` is not wired into `rust/app` / `cli.py` yet (wiring notes below).

## Real numbers

- `cargo test --offline`: **32 passed, 0 failed, 0 ignored** — 29 lib unit tests + 1 golden
  test + 2 real-SQLite integration tests (`agent-driver` has 0 tests).
- `cargo clippy --all-targets --offline -- -D warnings`: **clean (0 warnings)**.
- `cargo fmt --all -- --check`: **clean**.
- Python↔Rust differential (`tests/differential.py`, offline FakeClient/FakeStore/patched
  data fixtures): **45/45 cases matched byte for byte, 0 mismatches**. Golden
  `tests/golden/expected.jsonl`: 45 lines, **3,861,171 bytes**; `tests/golden/scenarios.json`
  326,581 bytes. Golden replay (`cargo test --test golden`) runs the offline driver without
  Python and compares all lines byte for byte (~73 s in debug on this machine).
- The differential exercises the **real** `qagent-planning` (plan/review/persist/snapshot
  hash), `qagent-materials` (local authorized file), `qagent-memory` fallback/compaction,
  `store`-style hashing via the in-memory double, and the ported `expert.py` read-only tools
  against the original `qagent.agent.run_research`; the 2 integration tests use the **real
  SQLite `store::Store`** (lineage, pending memory, export files, parent-missing warning).
- No live network request and no real model call was made. All keys in scenarios are
  synthetic test strings.

Reproduce from the repository root (cargo is `F:\环境\rust\cargo\bin\cargo.exe`):

```powershell
& $cargo test --manifest-path rust\qagent-agent\Cargo.toml --offline
& $cargo clippy --manifest-path rust\qagent-agent\Cargo.toml --all-targets --offline -- -D warnings
& $cargo fmt --manifest-path rust\qagent-agent\Cargo.toml --all -- --check
& $cargo build --manifest-path rust\qagent-agent\Cargo.toml --bin agent-driver --offline
$env:PYTHONPATH='src'; .venv\Scripts\python.exe rust\qagent-agent\tests\differential.py
$env:PYTHONPATH='src'; .venv\Scripts\python.exe rust\qagent-agent\tests\differential.py --write-golden
```

## Files

- `Cargo.toml`, `Cargo.lock`, `.gitignore` — independent workspace; path deps on
  `qagent-llm`, `qagent-memory`, `qagent-data`, `qagent-planning`, `qagent-backtest`,
  `qagent-paper`, `qagent-materials`, `qagent-core`, `store`; `serde_json`
  (`preserve_order`, `arbitrary_precision`), `regex 1`, `url 2.5`, `tokio` (`rt`, `macros`,
  `sync`, `time`), `jiff 0.2`. No PyO3/unsafe (`#![forbid(unsafe_code)]`).
- `src/lib.rs` — crate docs and re-exports.
- `src/error.rs` — `AgentError { class, message, value_error, cancelled }`; `detail()` =
  `str(exc)` for `ValueError`/`JSONDecodeError`/`UnicodeDecodeError`, else class name;
  conversions from `ModelError`, `MemoryError`, `StoreError`, `PlanningError`, `DataError`,
  `BacktestError`, `MaterialError`, `PaperError`.
- `src/value.rs` — Python JSON helpers (`char_len`/`truncate_chars`, `clean`/`encoded` via
  `qagent-llm::Redactor`, `loads`, `py_str`/`truthy`/`py_eq` reused from `qagent-memory`).
- `src/tools.rs` — `TOOLS` (16 tools, exact order/descriptions/enums/bounds), `PAPER_TOOLS`
  (4 tools), `ToolRegistry` (name/schema lookup, custom definitions), `SECTIONS`,
  `MAX_MODEL_CALLS=12`, `MAX_TOOL_CALLS=24`, `MAX_EXPERIMENTS=12`, `MAX_CONTEXT=160000`,
  `MODEL_ALIASES`, `FRAMEWORK_SECTIONS`.
- `src/schema.rs` — `validate(value, schema, path="arguments")`: object/array/string/
  integer/number type checks (bool excluded from integer/number), enum via Python equality,
  unknown/missing properties, item order, array `minItems`/`maxItems`/`uniqueItems`,
  code-point string lengths, `pattern` full-match, `format: date` with `date.fromisoformat`
  messages (`year 0 is out of range`, `month must be in 1..12`, `day is out of range for
  month`), finite/bounds checks and `OverflowError: int too large to convert to float`.
- `src/expert.rs` — direct port of `expert.py` (`get_trading_framework`,
  `get_historical_cases` with time/evidence filtering, term scoring, 18k output cap,
  `expert_time`) + `framework_core`/`framework_section` (universal-newline read,
  marker/numbered-heading extraction); `ExpertPaths` injectable, defaults resolved relative
  to `rust/qagent-agent` (repo root).
- `src/reports.rs` — `add_sources` (tool + request provenance, per-item citations, source
  record key order), `experiment_summary`, `model_tool_payload` (25 allowed item keys,
  content[:500], item_count, details dropped for backtest), `route_intent`, `parse_sections`
  (heading drift, duplicate headings, decorated headings, leftover under 未知项), pending
  memory appendix, `render_report`, `render_action_report` (`render_plan_value` formatting
  `{:.1%}`, `{:.3f}`, `{:.2f}`, `:+.2%`, `:+d`, `:g`, citation/URL/quantity checks),
  `render_paper_report` (ledger-only numbers, qualitative prose gate).
- `src/store.rs` — `AgentStore` trait (create_run/event/finish_run/get_run/list_runs/
  memory_list/memory_add/save_snapshot/record_experiment/home), impl for `store::Store`,
  `RunStore`/`ExportStore` views for `qagent-memory`, `ExperimentStore` adapter for
  `qagent-backtest`, `export_agent_memory`.
- `src/dispatch.rs` — `ToolDispatcher` seam; `DataProvider`, `LiveDataProvider` over
  `qagent-data::DataClient`, `ScriptedDataProvider` fixtures, `SharedData` +
  `qagent_backtest::MarketDataProvider`; `BuiltinDispatcher` implementing `agent.dispatch`
  for all built-in tools with schema validation, `_snapshot` → `store.save_snapshot`
  (`snapshot_id`), planning `Allocation`/`QuoteBook`/`RunArchive`/`SnapshotStore` adapters,
  backtest `run_backtest` with store/run_id, materials `read_material`, paper
  `qagent_paper::{status,step}_session`, expert/framework, working state, propose/list/get,
  remote `recall_ids` restrictions; `overrides`/`default_override` mirror
  `patch.object(agent, "dispatch", ...)`.
- `src/loop_.rs` — `run_research`/`run_research_async` (async core; sync wrapper drives a
  private current-thread Tokio runtime in a scoped thread so CLI/paper-runner sync callers
  and inside-runtime callers both work), `RunOptions`, `EpisodeBridge` hook, `Emitter`,
  `compress_memory`, SSE `streamed_message` via `qagent-llm`, `probe_tools`. Flow matches
  the original: question validation/`clean`/`create_run` before the try region; episode/
  paper setup; remote lineage boundary (local_context false, 100-step chain, recall set);
  `prepare_memory`; portfolio validation; client/model resolution; overflow compression
  request + `memory_compaction` event; approved/pending memory context (updated_at desc,
  8000-char truncation marker); full system/user/paper prompts; context event field order;
  model loop (12 calls, 160k context budget, 24 tool calls incl. budget-exhausted payloads,
  12 experiments counted before validation, 16000-char argument cap, whitelist, JSON parse,
  success/failure caches keyed by encoded `{name, arguments}`, `update_working_state`
  uncached, `run_backtest` experiment count, `plan_rebalance` dedupe/failure/citation,
  `review_plan` citations, source registration, tool event, model payload summary, tool
  message, `tool_end`, budget break); finally/outside-try ordering (episode finalize,
  overflow fallback, action/paper/normal report selection, completed→partial, finalize
  memory, result key order, first `finish_run`, memory export + warning/second `finish_run`).
- `src/testing.rs` — `ScriptedModelClient`/`ScriptedResponse`, `MemoryStore` (deterministic
  `test-run`/`memory-N` ids, snapshots, runs, events, experiments); used by tests and the
  driver, not by production wiring.
- `src/bin/agent-driver.rs` — offline JSONL scenario driver: env, FakeStore/FakeClient,
  data fixtures, dispatch overrides, cancel/export/client failure hooks, progress/events/
  requests/snapshots/memory-export-file observation; identical normalization to
  `tests/differential.py`.
- `tests/differential.py`, `tests/scenarios.json` (generated), `tests/golden/{scenarios.json,
  expected.jsonl}`, `tests/golden.rs`, `tests/integration_test.rs`,
  `tests/fixtures/evidence.md`.

## Public API (for CLI / app / episode wiring)

```rust
use qagent_agent::{run_research, run_research_async, RunOptions, AgentError};
use qagent_agent::dispatch::{BuiltinDispatcher, ToolDispatcher};
use qagent_agent::testing::{ScriptedModelClient, MemoryStore}; // tests only

// Production: store is store::Store (implements AgentStore); client/model resolve through
// qagent-llm when None; dispatcher None builds a repo-default BuiltinDispatcher.
let mut store = store::Store::new(home)?;
let options = RunOptions::default()
    .with_local_context(true)
    .with_allowed_files(files)          // authorized local files (strings)
    .with_parent_run_id(parent)
    .with_portfolio(portfolio_json)     // optional; validated with planning_now
    .with_planning_now(market_time)     // injected clock for planning/review/validation
    .with_on_progress(callback)         // Option<&mut (dyn FnMut(&str, Value) + Send)>
    .with_cancel(cancel_token);         // qagent_llm::CancelToken
let result: serde_json::Value = run_research(question, &mut store, options)?;
```

- `RunOptions` fields correspond to `run_research` keyword arguments plus injectable
  clocks/paths and bounded-budget overrides: `model`, `client: Option<Arc<dyn ModelClient>>`,
  `redactor`, `allowed_files`, `previous`, `stream`, `cancel`, `parent_run_id`, `portfolio`,
  `local_context`, `paper_session_id`, `episode_session_id`, `dispatcher`, `episode`,
  `on_progress`, `planning_now: Option<MarketTime>`, `expert_now: Option<PyDateTime>`,
  `expert_paths: Option<ExpertPaths>`, `max_model_calls`, `max_tool_calls`,
  `max_experiments`, `max_context`, `tools_override`, `client_is_openai`.
- Test seams (mirroring original `unittest.mock` patches, default `None`): `run_research`
  uses `options.dispatcher` or builds `BuiltinDispatcher::repo_default()` (or
  `paper_default()` in paper mode); `BuiltinDispatcher::{with_override, with_default_override,
  with_scripted_data, with_expert_paths, with_planning_now, with_expert_now}`; `RunOptions`
  `export_failure` (`agent.export_memory`), `client_failure` (`agent.client_from_env`).
- Production dispatcher: `BuiltinDispatcher::live(Arc<DataClient>)` wires data tools,
  planning/review and backtest over the real `qagent-data` client; use
  `qagent_llm::client_from_env()` / `OpenAiClient` for the model. `probe_tools(&client,
  model)` is async.
- Streaming: `RunOptions.stream = true` uses `client.streamed_message` (SSE assembly and
  redaction inside `qagent-llm`); the loop forwards `stream`/`tokens` events to
  `on_progress` and appends `tokens` usage.
- Episode mode: `EpisodeBridge` trait (`episode_tools`, `make_context`, `review_mode`,
  `initial_messages`, `dispatch_episode`, `record_tool`, `finalize_context`, `render_run`)
  is called at the same points as `episode_runtime.py`; `qagent-agent` has no hard dependency
  on `qagent-episode`. Providing `episode_session_id` without a bridge is a pre-try
  `ValueError("未配置 episode 运行时")`.
- `RunOptions`: `on_progress` values are `clean()`ed; `tokens` are also appended (raw) to
  `token_usage`. `run_research` returns the un-cleaned result dict like the original; the
  stored result is `clean()`ed; memory export adds `memory_exports` and finishes the run a
  second time. Errors before the try region (question validation, both sessions bound,
  `create_run`) return `Err(AgentError)`; failures inside the loop become result failures +
  `partial`/`cancelled` status.

### Wiring notes for `rust/app` / `cli.py`

1. `cli.py`'s `ask`/`chat --plain`/`review`/`plan` and `paper_runner` (`RunnerBackend`) can
   call `run_research(question, &mut store, options)` directly (sync wrapper). Pass a fresh
   `CancelToken` (UI thread may `cancel()`), an `on_progress` closure forwarding
   `stream`/`tokens`/`reasoning`/`tool*`/`context`/`request` events to the terminal/JSON
   output, and `allowed_files` from `--file`.
2. For production tools build `BuiltinDispatcher::live(Arc<DataClient>)` with the data
   client already used by `backtest`/`plan` commands (clock and transport injected there),
   set `planning_now`/`expert_now` only for tests, and pass `dispatcher` in `RunOptions`.
   `review_plan`'s archive rows come from `store.get_run(run_id)["result"]["action_plans"]`
   through the `RunArchive` adapter; `plan_rebalance` persists `_snapshot` through
   `store.save_snapshot` and appends the `citation`.
3. Data/backtest/paper wiring detail is in [`PORT-NOTES` of the dependency crates] — for the
   agent crate the adapters are `LiveDataProvider`, `SharedData` +
   `MarketDataProvider<SharedData>`, `AgentExperimentStore`, `SnapshotStoreAdapter`,
   `RunArchiveAdapter`, `PlanningMarket`, and `AgentStore for store::Store`.
4. Episode mode: the app should implement `EpisodeBridge` in `qagent-episode` (or an app
   adapter) over `episode_runtime.py`'s `make_context`/`dispatch_episode`/`record_tool`/
   `finalize_context`/`render_run`/`initial_messages`/`episode_tools`, pass it as
   `RunOptions.episode` with `episode_session_id`.
5. `model_config`/`client_from_env` are not duplicated: use `qagent_llm::{model_config,
   client_from_env, SystemConfigSource, OpenAiClient}`; `RunOptions.client = None` resolves
   the OpenAI-compatible client through `qagent-llm` exactly like `client_from_env` (the
   `client_failure` seam exists only for the differential).

## Coverage against original tests / differential scenarios

| Original behavior | Evidence |
| --- | --- |
| Plain reply, reasoning visibility/redaction, previous context, `{"reply"}` validation (`test_agent.py` plain reply cases, `test_context_truncation...`) | differential `plain_reply`, `plain_reply_forged_citation`, `plain_reply_url`, `context_truncation_and_reasoning_redaction`; unit `plain_reply_completed_and_reports` |
| Five-section report, heading drift, missing sections, unrecognised headings kept, duplicated failures, source block, experiments appendix, pending memories (`test_research_answer_survives_heading_drift`, `test_missing_section...`, `test_proposal_and_roundtrip`) | differential `research_heading_drift`, `research_missing_sections_extra_kept`, `research_sources_and_rejected_fabrication`, `state_updates_and_pending_memory`; unit `reports::tests::*` |
| Tool loop protocol: assistant round-trip (`content:""`, `reasoning_content` only when present), `tool` messages, `tool_start`/`tool_end`, events, model-payload compaction, budgets, `tool_calls` usage (`test_proposal_and_roundtrip`, `test_experiment_details...`, `test_budget...`, `test_model_budget`) | differential `experiment_details_not_sent_to_model`, `experiment_budget`, `tool_budget_includes_invalid_calls`, `model_budget`, `quotes_compaction_and_citations`, `state_updates_and_pending_memory` |
| Schema validation: whitelist, unknown/missing properties, bool vs integer, enums, dates, lengths, duplicates, huge-int overflow (`test_schema_rejects_nan_bool_and_dates`, `test_plan_tool_cannot_invent_portfolio_arguments`, `test_no_approval_tool_and_schema`) | differential `schema_rejects_bool_and_unknown_props`, `no_approval_tool_and_schema`; unit `schema::tests::*`, `tools::tests::*` |
| Success cache and failure cache (`test_identical_failed_tool_call_is_not_retried`) | differential `failed_tool_cache`, `success_tool_cache`; unit `tool_cache_and_failed_tool_cache_and_budget` |
| Source/citation registration: per item, tool + request provenance, memory/history never mint citations, snapshot `_snapshot` → `snapshot_id` (`test_citations_name_the_tool...`, `test_sources_and_rejected_fabrication`, `screen_etfs`) | differential `citations_name_the_producing_tool`, `quotes_compaction_and_citations`, `screen_etfs_snapshot`, `read_material_local` |
| Action mode: program plan kept, fabricated prose/citations dropped, quantity instructions removed, action-plan dedupe, `data_blocked` reason failure (`test_action_*`) | differential `action_table_survives_fabricated_prose`, `action_model_cannot_replace_quantity_table`, `plan_rebalance_data_blocked`, `plan_rebalance_real_with_snapshot`, `review_plan_real`; unit `action_plans_and_review_keep_program_output` |
| Real planning crate wiring: `validate_portfolio` with injected now, `plan_rebalance` (allocation/quotes provider, wait-day no quotes, snapshot persistence + re-seal), `review_plan` (archive adapter + quotes + add_sources) | differential `plan_rebalance_real_with_snapshot`, `plan_rebalance_wait_day_no_quotes`, `review_plan_real` (real `qagent-planning` on both sides); `plan_rebalance_data_blocked` |
| Memory: `prepare_memory` lineage/previous/overflow, model summary + extractive fallback + warnings, cancel during summary, export success/failure, re-run context (`test_memory_agent.py`, `test_memory_controls.py`) | differential `compression_invalid_fallback`, `compression_model_ok`, `compression_cancel_after_summary`, `cancel_before_with_overflow`, `client_from_env_failure`, `memory_export_success`, `memory_export_failure`, `context_truncation_and_reasoning_redaction`; integration `real_store_working_memory_lineage_and_export`, `real_store_missing_parent_is_reported_not_fatal` |
| Working state: update/clear, schema limits, redaction, remote restrictions, propose_memory pending (`test_memory_agent.py`, `test_integration.py external instructions`) | differential `state_updates_and_pending_memory`, `state_limits_and_redaction`, `remote_scope_isolation`; unit `working_state_replaces_fields_and_propose_memory_uses_store` |
| `propose_memory` never auto-approves; no approval tool; only pending added | differential `no_approval_tool_and_schema`, `state_updates_and_pending_memory`, `remote_scope_isolation`; integration test asserts pending vs approved lists |
| `update_working_state` / `list_runs` / `get_run` real store branches incl. remote recall filter, local list with current run, missing run (`test_memory_agent.py`) | differential `list_runs_and_get_run_local`, `get_run_missing`, `remote_scope_isolation`; integration tests |
| Timeout/cancel persistence; status projection `completed`/`partial`/`cancelled`; failures in report 未知项; pre-try validation errors (`test_timeout_and_cancel_persist`, `test_budget...`) | differential `timeout_persists`, `cancel_persists`, `question_empty`, `question_too_long`, `both_simulation_accounts`, `tool_budget_includes_invalid_calls`, `model_budget` |
| `clean`/`encoded` secret redaction (`test_redaction`, reasoning roundtrip with `LLM_API_KEY`) | differential `context_truncation_and_reasoning_redaction`, `state_limits_and_redaction`; reused `qagent-llm::Redactor` (its own 114-case differential) |
| `route_intent` routing order (`test_router_keeps_vague_selection_out_of_news`) | unit `reports::tests::route_intent_rules_in_order`; context shows routed intent in every differential scenario |
| `get_trading_framework`, `get_historical_cases` (real knowledge JSON, evidence/time filters, query scoring, output cap) and `framework_core`/`framework_section` (`test_business_framework...`, `test_expert_agent.py`) | differential `expert_study_tools`, `opportunity_framework_section` (real files, real Rust port vs Python `expert.py`); unit `expert::tests::*` |
| `read_material` authorized local file, full vs model-compacted `content`, unauthorized failure text, citations (`test_integration.test_material_report...`, `test_materials.py`) | differential `read_material_local`, `read_material_unauthorized` (real `qagent-materials`) |
| `get_quotes`/`get_news`/`screen_etfs`/`get_disclosures`/`get_research_reports` dispatch post-processing (snapshot, citations, compact model payload) | differential `quotes_compaction_and_citations`, `screen_etfs_snapshot`, `research_sources_and_rejected_fabrication` (data fixtures); live `LiveDataProvider` code compiles but is **not** behavior-tested here |
| `run_backtest` experiment details/report/experiment budget through the loop | differential `experiment_details_not_sent_to_model`, `experiment_budget` (dispatch override + scripted payload); **real `qagent-backtest` + `AgentExperimentStore` wiring is not behavior-tested in the loop** |
| `paper_observe`/`paper_step` dispatch, paper prompts/report | `PAPER_TOOLS` schemas unit-tested; dispatch code wired to real `qagent-paper`; **not exercised by any test/differential** |
| Episode mode / `episode_*` tools / trajectory review | **not ported** (owned by `qagent-episode`); only `EpisodeBridge` hook compiles |
| Streaming (`streamed_message` + `stream`/`tokens` events) | implemented via `qagent-llm` (its SSE/stream differential 114 cases); **loop stream path not covered by this crate's tests/differential** |

## Not covered / differences (explicit, do not claim these)

1. **Episode mode** is a hook only: no `episode_tools`/`dispatch_episode`/`record_tool`/
   `finalize_context`/`render_run` implementation, no tests. `qagent-agent` does not depend
   on `qagent-episode`.
2. **Paper mode** (`PAPER_TOOLS` + `paper_session_id`) is wired but untested end-to-end:
   no paper session fixture is created in this crate, and `render_paper_report` branches
   (numeric-prose gate, ledger-only values, repeated `paper_step`) are not exercised by the
   differential; unit tests cover only the tool definitions. `paper_steps`/`case_ids`
   state sharing and `expected_as_of` audit context mirror the original code but are
   unverified against a real paper state file.
3. **Live data / backtest / paper adapters are compile-checked, not behavior-tested through
   the agent loop.** The differential uses `ScriptedDataProvider` fixtures (mirroring
   `patch("qagent.data.*")`) for data tools/planning; `LiveDataProvider`, `SharedData` +
   `MarketDataProvider`, `AgentExperimentStore`, and the paper `step_session` path have no
   end-to-end test in this crate. Their dependency crates have their own differentials
   (`qagent-data` 28/28, `qagent-backtest` 71/71, `qagent-paper` 147/147), but the adapters
   here (snapshot/experiment/run-id plumbing, `QueryBook`/`Allocation` parsing from Value)
   are not proven by those runs. No live network was used anywhere.
4. **`run_backtest` real tool** in the loop is only covered with a dispatch override
   (scripted payload): the experiment-store call, failed-experiment recording, and the
   `StoreContext` run-id path are unverified here.
5. **Materials**: only local authorized/unauthorized files through `qagent-materials`; remote
   HTTP(S) material fetching is not exercised via the agent (the materials crate's own
   loopback tests cover it). `allowed_files` is a `Vec<String>`; non-string `Path` objects
   are outside the JSON boundary.
6. **`expert.py` edge texts**: `read_json`/`_url`/`_identifier` error paths and
   `history` cases with malformed knowledge files are unit/typed only or not covered;
   missing-framework-file IO error text is Rust `io::Error` wording rather than Python's
   `OSError: [Errno ...]` (the original propagates OSError for `framework_section`; here
   `framework_section_at` returns `OSError` with a Rust path message). `framework_section`
   was differential-tested for `需求` (and unit tests cover `我为什么做它`, `索引` core,
   unknown section); other sections share the same ported code path. `get_historical_cases`
   was differential-tested once (`query: 现金流`, `as_of` fixed, limit 2) plus unit checks;
   `as_of` empty (system clock) is only injection-covered, not differential.
7. **Compression `finish_reason`**: the original `getattr(choice, "finish_reason", "stop")`
   treats a *missing* attribute as `"stop"` (the fake clients in tests omit it) and an
   explicit `None` as failure. `qagent-llm::Choice.finish_reason: Option<String>` does not
   distinguish missing from null, so this port accepts both `None` and `Some("stop")` and
   rejects any other value. A real provider returning `"finish_reason": null` would be
   accepted here while the original rejects it; not exercised by a real gateway.
8. **Malformed tool calls from a provider**: missing `arguments` aborts with the original's
   `TypeError` path (before `tool_start`); a missing `name` is treated as `""` in events and
   failure prefixes instead of Python's `None`/`"None"`; a missing `id` is kept as JSON
   `null` in assistant/tool/event payloads with `""` only where a string is required. Not
   covered by differential cases (FakeClient always supplies complete calls).
9. **`on_progress` callback errors**: the original propagates exceptions raised by
   `on_progress` through the try/except/finally; this port ignores a failing/redacting
   closure (callback is `FnMut + Send`, called best-effort). Token usage is recorded before
   redaction like the original; exported/stored payloads are cleaned.
10. **Tool dispatch override semantics**: `overrides`/`default_override` bypass schema
    validation exactly like `patch.object(agent, "dispatch", ...)`, and `propose_memory` is
    not covered by `update_working_state`'s forced dispatch path; `default_override` returns
    the same result for every call (no `side_effect` sequence). Used only by tests/driver.
11. **Memory export**: file paths/content are compared after replacing the temp home, ISO
    UTC `updated_at` values and `fetched_at` values with placeholders; the export file
    writer and content shape are `qagent-memory`'s (its own 162/162 differential). Real
    export `OSError` text (`[Errno ...]`) is not produced; the `export_failure` seam injects
    the class only, and the warning uses the class name like the original.
12. **Non-JSON Python values**: the typed/JSON boundary means Python objects like
    `Path` in `allowed_files`, non-string `run_id`/`parent_run_id`/`question`, or custom
    store return objects are outside the port; normal ids/strings are used everywhere.
    `create_run` kind is fixed to `"research"` (the original default).
13. **`RunOptions` budget overrides** (`max_model_calls` etc.) exist as test seams; the
    original tests monkeypatch module constants, and the differential uses defaults except
    where noted. `MAX_CONTEXT` reads `encoded(messages)` each round like the original.
14. **No `rust/app` / `cli.py` wiring, no MAP update, no commit/push, no `rust-anything`
    gate claim** (direct port per ADR-007). Old Python and other crates untouched.
15. **Golden replay time**: ~73 s in debug because the 45 cases include ~14k-char previous
    histories and full context echoes in observations (3.86 MB golden); release builds are
    much faster. The driver emits one JSON line per scenario; observations are normalized
    for non-deterministic timestamps/paths (`updated_at`, `fetched_at` ISO UTC, tool
    `seconds` set to 0, temp home/repo root placeholders) identically in Python and Rust.

## Next steps

1. Wire `run_research` into `rust/app`/`cli.py` (ask/chat/review/plan/paper); add app-level
   replay cases with a scripted model transport (offline) before any live smoke test.
2. Add real-crate adapter tests: `run_backtest` through `AgentExperimentStore` + a
   fixture `BacktestProvider`; `LiveDataProvider` over `ScriptedAkSource`/`ScriptedTransport`
   for `get_news`/`get_quotes`/`screen_etfs`; paper create → `paper_observe`/`paper_step` →
   `render_paper_report`; a paper-mode differential with a shared Python-generated state dir.
3. Implement the `EpisodeBridge` adapter in `qagent-episode` (session context, record_tool
   with call ids, review phase filtering, `render_run`) and add episode-mode differential
   scenarios once that crate lands.
4. Loop streaming differential: drive `ScriptedResponse::Stream` on both sides (Python fake
   stream) and compare `stream`/`tokens` progress + final message round-trip.
5. Ask the lead for a review of differences 7, 8 and 9 (all in malformed-provider/callback
   edge paths) before claiming full parity; add recorded cases if the gateway can emit
   `finish_reason: null` or incomplete tool calls.

## Runtime assets / install layout (G5, 2026-12-22)

`ExpertPaths::repo_default()` resolves at runtime (no compile-time repo fallback): env `QAGENT_FRAMEWORK_PATH` / `QAGENT_KNOWLEDGE_DIR`; then exe-dir/cwd ancestors for `<dir>/resources/qagent/{OPPORTUNITY_FRAMEWORK.md,knowledge/}` or `<dir>/docs/OPPORTUNITY_FRAMEWORK.md` + `<dir>/src/qagent/knowledge/`; fallback defaults are `<exe_dir>/docs/...` and `<exe_dir>/src/qagent/knowledge`, so missing assets are `FileNotFoundError`. Installed asset manifest: `resources/qagent/OPPORTUNITY_FRAMEWORK.md`, `resources/qagent/knowledge/expert_protocol.json`, `resources/qagent/knowledge/historical_cases.json` (episode tools also need `knowledge/episode_pilot_sources.json`). Validated by `tests/package_layout_test.rs` (relocated binary + markers, missing-install errors, no source-tree reads).

`expert::url_field` follows CPython 3.12 `urlsplit` (leading C0/space strip, tab/CR/LF removal, loose scheme/netloc, bracketed-host IPvFuture/IPv4/IPv6 validation, no `.port` parsing). Episode loop matches Python's KeyError order for missing `home`/`phase` (`KeyError 'home'` at render, setup `KeyError 'phase'` caught/skips loop, `研究工具账本补存失败：KeyError` for missing finalize keys). Differential: 185/185; tests: 48 passed (37 lib + golden 185 + 3 integration + 5 llm_wiring + 2 package_layout).

## Packaging consumer note (2026-12-23)

The install package (`scripts/package-rust.ps1`, docs `rust/PACKAGING.md`) ships
`resources/qagent/OPPORTUNITY_FRAMEWORK.md` and `resources/qagent/knowledge/{expert_protocol.json,
historical_cases.json,episode_pilot_sources.json}` beside `qagent.exe`. This is exactly the
`resources/qagent` layout resolved by `ExpertPaths::repo_default()` (exe-side candidate before the
checkout `docs/`+`src/qagent/knowledge` layout; no compile-time manifest fallback). The package
script verifies `--help`, offline `doctor`, fixture `ask` (framework context from packaged assets),
fixture `episode run` (packaged `expert_protocol.json`; negative test removes it and expects exit 1),
and the episode evidence archive presence/JSON; `tests/package_layout_test.rs` continues to cover the
`agent-driver` relocated-binary layout (markers + missing-asset `FileNotFoundError`). qagent-agent
code/tests/fixtures were not modified for packaging; 185/185 differential and 48 tests remain green.

Packaging follow-up (2026-12-23): `scripts/package-rust.ps1` additionally replays 10 self-contained
`rust/app-cases` fixtures in install state (allocation, plan, backtest, paper create/run/list,
episode create/status/export/assess) from a relocated package outside the repo; all pass with
fallback log 0 bytes (VERIFY.txt 31 PASS / 0 FAIL). review/memory/runs seeded app-cases were not
replayed because their `.in` directories lack the seed DB/archived run; agent code/tests unchanged.

### `run_research` thread affinity (2026-12-23)

- No Tokio runtime entered: the loop's current-thread runtime runs on the caller thread, so
  thread-local fixture seams (episode UUID sequence) stay visible.
- Existing Tokio runtime entered: the loop runs on a scoped worker thread (blocking on a
  private runtime inside another runtime would panic). Caller thread-local state must be
  carried explicitly: `EpisodeBridge::thread_local_snapshot` (captured before the hop) and
  `EpisodeBridge::install_thread_local` (reinstalled on the worker; returned token drops on
  the worker at run end). `qagent-integration::EpisodeAgentBridge` implements this for the
  episode UUID queue (shared `Arc<Mutex<VecDeque>>`, remaining ids stay with the caller for
  the next step). Other thread-local seams must use the same hooks. Tested by
  `qagent-episode::episode::fixture_uuid_tests`; agent 48 tests / 185 differential unchanged.

Packaging R3-1 follow-up (2026-12-23): `scripts/package-rust.ps1` now replays 14 app-cases in install
state (adds `ask-file-fixture`, `episode-create-default-sources` proving packaged
`episode_pilot_sources.json` via default-archive snapshot `d76867cf…`,
`episode-run-forged-reference` and `episode-run-early-outcome` expected exit 1/partial). VERIFY.txt =
39 PASS / 0 FAIL (old 31 retained); final package 7 files / 17,925,523 bytes; agent code/tests unchanged
(185/185 differential, 48 tests).

Packaging R3-1 续（2026-12-23）：`scripts/package-rust.ps1` 增加 `ask-file-read-material`（exit0，
read_material 成功）、`ask-file-unauthorized`（exit1，未授权文案）、`ask-file-unsupported-type`（exit1，
类型不支持文案）三条安装态重放；fixture 的 `{WORKDIR}` 占位由 app fixture 层替换为进程 cwd，需用
当前源码重建 release（旧 05:14 二进制不含该支持会误报未授权）。VERIFY.txt = 45 PASS / 0 FAIL
（旧 39 不回归）；最终包 7 文件 18,069,520 字节，`qagent.exe` 17,717,760 字节 sha256 `ac9c076c…`。
agent 代码/测试未改；差分 185/185，既有测试保持。
