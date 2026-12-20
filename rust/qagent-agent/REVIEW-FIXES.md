# Review fixes (2026-12-20 evening, after `REVIEW.md`)

Baseline before fixes: 45/45 golden, 29 lib + 1 golden + 2 integration tests.
After fixes: **76/76 differential cases byte-exact** (45 baseline + 31 new review cases),
**32 lib + 1 golden (76 cases, ~107 s debug) + 3 integration = 36 passed**, clippy
`--all-targets -D warnings` clean, fmt clean. Golden: 76 lines, 6,507,006 bytes;
scenarios: 531,096 bytes. No Python / other crate / app changes; qagent-paper was not
touched (it was concurrently updated by another agent and compiled again before the final
run); no network, no commit/push.

## Fixed with differential cases (all 76 matched)

| Finding | Change | New differential cases |
| --- | --- | --- |
| F1 date Unicode panic | `schema::validate_date`: reject any non-ASCII after the `\d` full-match and raise Python's `ValueError("Invalid isoformat string: '<value>'")` before slicing; no panic path | `date_unicode_month`, `date_unicode_day`, `date_unicode_year` |
| F2 `get_historical_cases` time parsing | `expert.rs`: own `fromisoformat` subset — extended/basic/week dates, `T`/`t`/space, `HH[:MM[:SS]]` with `.`/`,` fraction, offsets `±HH`/`±HHMM`/`±HH:MM`/`±HH:MM:SS` (+`Z` replacement), `_time` error classes (`<label>无效` / `<label>须含时区`) and date-only UTC rule; evidence original-local time uses the same parser | `ge_asof_comma_frac`, `ge_asof_offset_secs`, `ge_asof_basic_date`, `ge_asof_week_date` |
| F3 real `run_backtest` wiring | Verified at agent level with a real `BacktestProvider` fixture + real `store::Store` integration test: tool event keeps full payload, model payload drops `details`, report appendix has summary, experiment row (`completed`, `snapshot_id`, `holdout_previously_viewed`) persisted via `AgentExperimentStore`; `initial_cash=1` (schema-valid int) now yields the backtest error (`run_backtest:` failure, partial) and a `failed` experiment row. **Not** a Python↔Rust differential for the real provider path (agent differential still uses the override for this tool; `qagent-backtest` has its own 71/71 differential) | integration `real_run_backtest_tool_uses_provider_store_and_experiment_rows` |
| F4 malformed tool name | Loop keeps the raw `function.name` JSON value (missing/null/int) from `ChatResponse.raw`, builds the assistant `tool_calls` with it, uses `py_str(name)` in the failure prefix, and `model_tool_payload_value` raises `AttributeError("'<type>' object has no attribute 'startswith'")`, aborting outside the tool try like Python (no final answer, structural-failure report) | `tool_missing_name`, `tool_name_int`, `tool_name_null`, `tool_missing_id` |
| F5 paper labels/blank | `_time` in paper barrier uses default label `"时间"` for both `as_of` and boundary; `decision_summary`/question/answer use Python `strip` (C0 separators); `paper_step` checks cached `steps` before `home`/session access | unit `dispatch::tests::paper_time_labels_and_blank_summary_match_original` (no Python differential for paper dispatch; success path still untested — see below) |
| F6 JSON argument handling | `parse_tool_arguments`: accepts `NaN`/`Infinity`/`-Infinity` like `json.loads` then raises Python's `Out of range float values are not JSON compliant: nan|inf` after the whitelist check; maps a trailing object comma to CPython's `Expecting property name enclosed in double quotes: line 1 column N (char N-1)` | `args_nan`, `args_infinity`, `args_bad_json` |
| F7 `strip` semantics | `value::{py_strip, py_lstrip, py_is_blank}` (Unicode `isspace` incl. `\x1c`–`\x1f`) used for question, summary, answer/reply/prose, decision summary, leftover checks | `question_ctrl_1c`, `question_ctrl_1f`, `reply_ctrl_1c`, `reply_ws_then_ctrl` |
| F8 payload shape / snapshot | `add_sources` only writes back `items`/`data` when the original was an array (dict/str untouched, non-iterable TypeError); `take_snapshot` applied to all five data tools incl. `get_quotes`; non-dict payload raises `TypeError("pop() takes at most 1 argument (2 given)")` for lists / `AttributeError` otherwise | `news_items_dict`, `news_items_string`, `quotes_snapshot`, `news_payload_list` |
| F9 `finish_reason` null | `compress_memory` inspects `ChatResponse.raw` choice: missing attribute → default `"stop"`; present `null`/non-`stop` → fallback | `compress_finish_absent`, `compress_finish_null`, `compress_finish_length`, `compress_finish_tool_calls` |
| F10 typed malformed fields | `rows[].difference` float → `ValueError("Unknown format code 'd' for object of type 'float'")` propagated before `finish_run`; plan warnings string iterates chars (dict keys; non-iterable TypeError); review warnings missing vs present; archived `action_plans` str → last char → AttributeError, int/bool → TypeError, dict → KeyError; truthy non-string final `message.content` → renderer `AttributeError("'<type>' object has no attribute 'strip'")` before `finish_run` | `action_plan_float_difference`, `action_plan_warnings_string`, `review_plan_plans_string`, `review_plan_plans_int`, `answer_content_int` |
| F11 episode failure/success | `make_context` failure keeps `episode_context=None` but `episode_mode` still calls `bridge.render_run(Null, ...)` (`# 交易机会研究\n\n未完成初始化。`) and persists; `episode_phase` requires `phase` (KeyError) when context exists; loop writes `model`/`model_run` into the context after client/model resolution (`owned_client || client_is_openai`); `finalize_context` only when context exists | unit `loop_::tests::episode_make_context_failure_still_renders_initialization_report`, `episode_success_sets_model_fields_and_records_tool` (Rust `EpisodeBridge` double; **no Python differential**, no real `qagent-episode` adapter) |

## Still open / residual (do not claim fixed)

1. **F5 paper success path** is still not tested end-to-end: no paper state fixture in the
   agent differential. Only dispatch error paths (labels, blank summary) and the earlier
   initialization errors are covered. `render_paper_report` numeric/ledger gates,
   `paper_observe`/`paper_step` execute/hold/repeat, `case_ids` barrier and paper audit
   context remain unverified in the agent loop.
2. **F11 episode** has no adapter and no Python differential: the two Rust tests use a
   fake `EpisodeBridge`; real `episode_runtime` semantics (`episode_tools`, phase
   filtering, `dispatch_episode`, `record_tool`, `finalize_context`, `render_run` output,
   `model_run` for an explicit `OpenAiClient`) are not compared with Python. The bridge
   never receives a non-string answer (loop passes `&str`).
3. **F3** real `run_backtest` is covered by one Rust integration test; no Python↔Rust
   agent-level differential with a real provider/store, so 8–20 symbol floats/snapshot ties
   and failed-experiment/overlap behavior are only covered by `qagent-backtest`'s own
   differential/integration. `initial_cash=1` is asserted through the agent error/report
   and failed row, not compared byte-exact with Python.
4. **F6** only the observed literals and trailing-comma case are aligned; other malformed
   JSON texts still come from `qagent-llm::pyjson` (which was not modified).
5. **F10** other malformed `choices`/missing `message` cases remain low-confidence
   differences from the FakeClient-vs-real-SDK boundary; rows/orders with other malformed
   types and `plan["cash_weight"]` oddities were not added.
6. **F12 (not in the requested F1–F11 scope) remains open**: `ExpertPaths::repo_default`
   still uses compile-time `CARGO_MANIFEST_DIR` (no runtime asset resolution/env override);
   `BuiltinDispatcher::repo_default()` has no data/backtest provider (live wiring must pass
   `BuiltinDispatcher::live(Arc<DataClient>)`); `client.close()` is not called at the end
   of the loop (`ModelClient::close` returns `()`); `update_working_state` / paper cached
   cleaning still uses `Redactor::from_env()` rather than the loop's config-key redactor;
   export failures always say `OSError` (not subclasses like `PermissionError`); a raising
   `on_progress` is ignored; malformed knowledge-file defaults (`source_records`,
   `alternatives`, missing protocol title keys, `url::Url` strictness, framework heading
   regex) differ from Python's `urlsplit`/`.get` defaults; `framework_section`/core still
   use Rust `trim` for doc ends.
7. `ExpertPaths` knowledge/framework read errors remain Rust `io::Error` text for missing
   files; qagent-data `LiveDataProvider` remains fixture-tested only; no live network.
