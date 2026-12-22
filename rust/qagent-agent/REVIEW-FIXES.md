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

---

# REVIEW-2 fixes (2026-12-21)

Baseline before this round (re-run first): 36 passed = 32 lib + 1 golden (76 cases, 77s) + 3 integration; 76/76 golden.
After: **139/139 differential cases byte-exact** (76 previous + 63 new REVIEW-2 cases), **38 passed** = 34 lib + 1 golden (139 cases, 117.7s) + 3 integration; clippy `--all-targets -D warnings` clean; `cargo fmt -- --check` (crate) clean. Golden 139 lines, 9,408,029 bytes; scenarios 642,922 bytes. No Python/other crate/app changes; qagent-llm's new `ToolCall`/`AssistantMessage` raw-value fields were kept as-is (no edits needed beyond existing loop adaptations); no commit/push.

## Fixed with differential cases (all 139 matched)

- **G2 (F2 residual, 13 cases)**: `expert.rs::fromisoformat`/`parse_offset` now mirror Python: date-only with trailing offset is naive (`2026-10-01Z`, `2026-10-01+08:00` → 须含时区); hour/minute fields exactly two digits (`+8:00`/`+08:0` invalid); minute/second may exceed 59 (`+08:60`, `+08:00:60`, `+0860`); fractional offset seconds (`+08:00:00.5`, `.123`) compute exact UTC microseconds; space before offset (`T... +08:00`, week-date version); UTC conversion outside years 1..9999 raises `OverflowError`. Cases `ge_asof_date_z/offset`, `ge_asof_short_*`, `ge_asof_offset_frac_s/ms`, `ge_asof_offset_60s/60m/0860`, `ge_asof_space_before_offset`, `ge_asof_week_space_offset`, `ge_asof_utc_overflow_upper/lower`.
- **G3 (F10 residual, 20 cases)**: bool `difference` formats `+1`/`+0`; non-string warning items raise TypeError; rows/orders non-list iterate/subscript TypeError with CPython messages; target_weights non-dict → AttributeError `.items`; action list/dict → TypeError unhashable; `reference_price`/`latest_price`/`estimated_*`/`fee_bps` typed formatting (`ValueError Unknown format code ... for 'str'`, `TypeError` for None/list, bool as 1/0); `quote_source` non-string truthy uses `str(value)`; review `note` non-str → TypeError, `data` non-list/price types typed, payload non-dict → TypeError; `propose_memory` non-dict override → AttributeError; `plan_rebalance` non-dict with empty `action_plans` appends first then AttributeError (action report TypeError). Cases `plan_diff_bool_true/false`, `plan_warn_list_int/list/bool`, `plan_rows_dict`, `plan_orders_null/string`, `plan_weights_list`, `plan_action_list`, `plan_refprice_str/bool`, `plan_quote_source_int`, `plan_est_cash_string`, `plan_fee_bps_string`, `review_note_int`, `review_data_price_str`, `review_warn_list_int`, `review_payload_list`, `propose_override_str`, `plan_override_list`.
- **G4 (missing optional lists / source_records)**: `expert.rs` uses Python defaults: `alternatives/counterevidence/risk_checks/invalidation` missing → `[]`; `source_records` missing → empty map (then unregistered evidence gives `案例引用了未登记来源`); present null/non-list still errors. Cases `ge_missing_optional_lists` (fixture `tests/fixtures/knowledge-missing-keys`), `cases_missing_source_records` (`knowledge-no-sources`).
- **G5 (F12 subset)**: `ExpertPaths::repo_default` resolves at runtime: env `QAGENT_FRAMEWORK_PATH`/`QAGENT_KNOWLEDGE_DIR`, then executable-dir/cwd ancestors for `docs/OPPORTUNITY_FRAMEWORK.md` + `src/qagent/knowledge`, compile-time layout only as dev fallback; framework read missing file → `FileNotFoundError`; protocol `title`/`reference_url`/`research_date` missing → `KeyError` in order; framework core/section use Python `strip` (incl. `\x1c`), section end boundary `^## <digits>\.` accepts no space after dot and Unicode digits; `client.close()` is called for owned clients (env_client seam) with fixed `模型连接关闭失败；研究结果已保留。` failure and persist; a raising `on_progress` (caught panic) becomes a ValueError failure (`progress boom`), partial, one `finish_run`; config-key redaction follows `os.environ.setdefault` semantics: if `LLM_API_KEY` exists as empty string the config key is NOT redacted, if absent it IS redacted and injected. Cases `framework_missing`, `protocol_missing_title`, `framework_core_ctrl_trim`, `framework_heading_no_space`, `framework_heading_unicode`, `redaction_empty_env_config_key`, `redaction_unset_env_config_key`, `progress_raise`; Rust tests `owned_client_close_is_called_and_failure_becomes_warning`, `episode_null_context_is_uninitialized_and_persisted`.
- **G1/G6 re-confirmed fixed by qagent-llm + loop adaptations (20 cases)**: non-array truthy `tool_calls` (obj/str/int/true) now emit reasoning then error (partial, structural-failure report, no tool event, no completed); array item non-object, missing function, non-string id, `arguments` as JSON array (inner TypeError, loop continues to final answer), name list/dict (TypeError unhashable + AttributeError), non-string `reasoning_content` round-trip, `usage: {}` emits `tokens`; malformed JSON `[1`, leading zero, trailing dot, literal newline in string, bad `\u` escape, whitespace-only all match CPython texts (qagent-llm pyjson + agent `parse_tool_arguments`). Cases `tc_*`, `reasoning_int_with_tool`, `usage_empty_dict`, `args_array_open/leading_zero/dot_trailing/newline_in_string/bad_escape/whitespace`.
- **G7 (episode) partial**: `make_context` returning `Null`/non-object now raises TypeError as a setup failure, leaves `episode_context=None`, renders `# 交易机会研究\n\n未完成初始化。`, `episode_steps=[]`, `episode_phase=null`, and persists; unit test added. Missing `phase` still produces `KeyError 'phase'` (Python's real `render_run` raises `KeyError 'home'` first); no real `qagent-episode` adapter/differential (unchanged).

## Still open / residual after REVIEW-2

1. **G7**: real `qagent-episode::bridge` adapter still not wired into `qagent-agent`/app; episode success is only a `FakeEpisode` unit test; missing-`phase` error key differs (`'phase'` vs Python `'home'`); non-string answer to `render_run` not represented (`&str`).
2. **G3 residual**: `plan_rebalance` `data_blocked` with `reason=None` (Python appends None then action-report `"- " + item` TypeError; Rust stores `"None"` string); `rows`/`orders` residual element-type/attributes and `fee_assumptions` non-object errors not exhaustively cased; `choices`/`message` malformed response classes (FakeClient-vs-SDK low-confidence boundary) remain.
3. **G5 residual**: `ExpertPaths` still carries the compile-time manifest path as last-resort fallback (embedded in the binary); packaging must ship `docs/OPPORTUNITY_FRAMEWORK.md` + `src/qagent/knowledge` (env/searched paths otherwise); `url::Url` vs `urlsplit` strictness for exotic URLs; `framework_section` Unicode digit boundary uses `char::is_numeric` (Nd/Nl/No) vs Python `\d` (Nd only); `on_progress` panic capture covers main-loop/context/request/reasoning/tool emits, not callbacks raised inside `compress_memory`/`streamed_message` events; `client.close()` cannot surface a real error (trait returns `()`) so only the `close_failure` seam exercises the warning; dispatch cleaning still uses `Redactor::from_env()` (config-key + `LLM_API_KEY=""` covered at loop level through differential but paper cached intermediate state not separately probed).
4. **G6**: remaining malformed JSON texts beyond the 6 cased forms still come from `qagent-llm::pyjson` (now unmodified by this crate).
5. **G1 low-confidence**: malformed `choices`/body shapes and `usage` non-object behavior under the real SDK vs FakeClient remain unverified (qagent-llm P1-5/P2-2 boundary).
6. Unchanged from before: paper success path has no agent differential fixture (paper 11/11 was verified by reviewer probes, not part of the 139-case golden); `run_backtest` real-provider path is a Rust integration test only; live `DataClient` network path and streaming agent path untested.

---

# REVIEW-2 follow-up: paper success path + G3 residuals (2026-12-21 evening)

After: **159/159 differential cases byte-exact** (139 + 9 paper + 11 G3 residual), **38 passed** = 34 lib + 1 golden (159 cases, 137.0 s) + 3 integration; clippy `--all-targets -D warnings` clean; `cargo fmt -- --check` (crate) clean. Golden: 159 lines, 11,182,198 bytes; scenarios 690,096 bytes. No Python / other crate / app changes; no network, no real model, no commit/push.

## Paper mode agent-level differential (real `qagent-paper`, shared state, fake model)

- `tests/make_paper_fixture.py` regenerates two shared state fixtures with the original Python `qagent.paper.create_session` (synthetic base calendar/frames copied from `tests/test_paper.py`, fixed session id `00000000000000000000000000000001`): `tests/fixtures/paper-home/paper/<sid>.json` (cursor 0, as_of 2023-12-29, evaluation 2024-01-01/02) and `tests/fixtures/paper-home-completed/paper/<sid>.json` (two steps advanced, completed). `agent-driver` and `tests/differential.py` copy the fixture into each side's temp home before `run_research`; both run the **real** `qagent-paper::status_session` / `step_session` against the same state and persist the same file layout (no qagent-paper or app interface gap was hit; no other crate changed).
- Cases (9): `paper_hold_success` (observe + hold + qualitative prose → completed, report ledger + prose), `paper_execute_success` (real execute fills/account), `paper_numeric_prose_gate` (digit prose removed → partial), `paper_citation_gate` ([S9]/URL removed), `paper_no_step` (no step → 未推进 failures, prose ignored), `paper_repeat_step` (two `paper_step` calls in one turn → second returns clean first step, `paper_steps` len 1), `paper_step_blank` (`\x1c` blank summary), `paper_unknown_case_id` (case-id barrier error), `paper_completed_session` (completed state → `虚拟盘已经完成，没有可推进的决策时点` + 未推进 report). All 159 byte-exact.
- Still not covered for paper: successful `get_historical_cases` → `case_ids` registration inside a paper run (the default knowledge has no cases before 2024-01-01; a custom paper knowledge fixture was not added); paper `paper_execute_failure` seam is Rust-only; real `paper_runner`/CLI wiring remains outside this crate.

## G3 residuals fixed and cased (11)

- `data_blocked`/`quotes_blocked` `reason` non-string (None/int/...): `failures` carries a sentinel encoding the raw value; `render_report` f-string renders `str(value)` while `render_action_report`/`render_paper_report` tails raise Python's `TypeError("can only concatenate str (not \"<type>\") to str")` outside the try region (no `finish_run`). Cases `plan_blocked_reason_null`, `plan_blocked_reason_int`.
- `fee_assumptions` non-object: list/str/None now use Python subscripting error classes/messages (`subscript_error`); missing `fee_bps`/`min_fee` still KeyError. Cases `plan_fee_assumptions_list/null/str/missing_bps`.
- `estimated_cash_after` bool (`True` → `1.00`), `reference_price=None` (`unsupported format string passed to NoneType.__format__`), review row bool prices (`1.000`, `+100.00%`), `propose_memory` override `None` (`AttributeError` on `.get`), `plan_rebalance` override int (`action_plans` gets 5, AttributeError tool error, then plan report `'int' object is not subscriptable`). Cases `plan_est_cash_bool`, `plan_refprice_null`, `review_data_price_bool`, `propose_override_none`, `plan_override_int`.
- Remaining G3 edges not cased: other non-object `rows`/`orders` element types and attributes beyond the string/int/list/dict/null set; `fee_assumptions` missing key (KeyError class matches, message not cased); raw failure values in `render_report`/episode renderer paths (only action/paper tails exercised); `review["data"]` dict/str truthy iteration (iter_subscript_error implemented, not cased).

---

# REVIEW-3 P1-3 default-chain wiring (2026-12-22)

Only `rust/qagent-agent` changed; `qagent-llm`/other crates untouched. After: **166/166 differential cases byte-exact** (159 + 7 raw-model cases), **43 passed** = 34 lib + 1 golden (166 cases, 168.2 s) + 3 integration + 5 new `llm_wiring_test`; clippy `--all-targets -D warnings` clean; `cargo fmt -- --check` (crate) clean; `cargo check --manifest-path rust/app/Cargo.toml --offline` passed. Golden 166 lines, 11,702,271 bytes; scenarios 735,174 bytes; no commit/push, no network/real model.

- Raw `model`: `RunOptions.model_value: Option<Value>` (builder `with_model_value`); `model_config().model` raw value is kept; `ChatRequest`/`StreamRequest` send it via `.with_model_value(...)` for main loop, compression and streaming; `run_research` context `"model"` and episode `context["model"]` keep the raw value; display/audit fields (`paper.model`, episode bridge hint) use Python `str(model)`; `probe_tools(client, model: impl Into<Value>)` forwards raw values. Differential cases `model_int` (7), `model_true`, `model_float` (1.5), `model_list`, `model_dict`, `model_int_compression` (summary + main request), `model_config_int` (`QAGENT_CONFIG` model 7). Rust test `probe_tools_forwards_raw_model_values` covers 7/true/1.5/list/dict + string.
- `cancel_after_chunk`: `RunOptions.cancel_after_chunk: Option<bool>` / `with_cancel_after_chunk` overrides `ClientOptions.cancel_after_chunk`; default stays `None` (prompt/immediate cancellation). Fixed model-error classification so a transport `ReadTimeout` is a normal failure even when the cancel token is set (`error.is_cancelled()` only; Python outer `except Exception`). `cancel_after_chunk_false_cancels_promptly_during_stream` (~80 ms cancel) and `cancel_after_chunk_true_waits_for_next_chunk_then_read_timeout` (250 ms read timeout, partial + `ReadTimeout`) both pass against a loopback stalling SSE server and assert the streamed request body carries raw `"model":7`.
- `ClientOptions` pass-through: default client now built via `resolve_client_config` + `client_from_config(config, client_options)` instead of `client_from_env()`, so `RunOptions.client_options` (TLS `ssl_cert_file`/`ssl_cert_dir`, `tls_trust_env`, explicit `proxy: ProxyConfig`, timeouts, redirects, `cancel_after_chunk`) reaches `ReqwestTransport`. Tests: `ssl_cert_option_reaches_production_transport_before_any_request` (missing CA → `FileNotFoundError` before request), `explicit_proxy_option_routes_request_through_loopback_proxy` (unreachable target, explicit HTTP proxy receives absolute-form POST and returns reply → completed).
- Residual: `cancel_after_chunk` default remains `false` (timely TUI cancellation, not Python); `on_progress` events are still delivered after `streamed_message` returns (so a callback cannot cancel mid-stream; tests use a timer/token, matching qagent-llm’s loopback harness); proxy/CA wiring tested with loopback proxy and missing-CA failure only (no real TLS handshake success with injected CA; qagent-llm covers TLS); `probe_tools` raw values are Rust-unit-tested, not a Python differential case; non-string model in paper audit context stays `str()` as `AuditContext.model` is typed; P1-1/P1-2/P2-* in qagent-llm REVIEW-3 are outside qagent-agent and untouched.
