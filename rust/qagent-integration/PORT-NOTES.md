# `qagent-integration` — real agent-loop ↔ episode bridge (e2e wiring)

日期：2026-12-21。目的：证明真实 `qagent_agent::run_research` + `ScriptedModelClient`
（假模型、离线、无网络）经 `EpisodeBridge` 与 `RunnerBackend` 驱动一个完整 episode；
不改 `rust/app`、原 Python、其他 crate。

## 文件

- `Cargo.toml`（独立 workspace；path 依赖 `qagent-agent`、`qagent-episode`、`qagent-llm`、
  `qagent-data`、`qagent-paper`；`serde_json` `preserve_order`+`arbitrary_precision`；
  `jiff`；dev `tokio`）。
- `src/lib.rs`：
  - `EpisodeAgentBridge` 实现 `qagent_agent::EpisodeBridge`：`episode_tools` →
    `qagent_episode::bridge::episode_tools_value`；`make_context` 用 `AgentStore::home()`
    （缺省回退构造 home）调用 `make_context_value`；`review_mode` / `initial_messages` /
    `dispatch_episode` / `record_tool`（非致命错误记入 `errors()`；`call_id` 保留原
    JSON 值）/ `finalize_context`；`render_run` 把 `Value::Null` 映射为 `None`（初始化
    失败报告）并复制 `failures` 给 episode runtime。`EpisodeError` → `AgentError::new(
    class, message)`。
  - `AgentRunnerBackend` 实现 `qagent_episode::runner::RunnerBackend`：每次
    `run_research` 新建 `qagent_agent::testing::MemoryStore`（`with_home`/`with_run_id`），
    把 `RunRequest` 的 `question`、`model`、`client`（`downcast_client::<dyn ModelClient>`，
    回退 `default_client`）、`stream`、`on_progress`（本地转发闭包，调用后归还给
    `RunRequest`）、`episode_session_id`、`episode = Some(&bridge)` 传入真实
    `qagent_agent::run_research`；返回 `RunReply{run_id,status,episode_steps}`；所有
    agent 结果保留在 `results()` 供断言。
  - `model_client_slot`、`runner_options` 方便把 `Arc<dyn ModelClient>` 放进
    `RunnerBackend` 的 `client` 槽。
- `tests/e2e.rs`：1 个端到端测试（合成 90 个交易日、6 日机会区间；`policy`/`risk`/
  `future` 冻结来源；`ScriptedModelClient` 21 个静态响应：6×(observe+search+analyze /
  episode_decide / 最终文本) + (episode_outcome / episode_submit_review / 最终文本)）。
  经 `qagent_episode::run_episode`（`RunnerBackend`）驱动真实 loop，断言：
  7 次 agent 运行（6 决策 + 1 复盘）全部 `completed`；每轮报告来自 `render_run` 且含
  “本轮研究说明”、不泄露 `reasoning_content`；`generated_steps=6`、`runs` 相位序列；
  progress 回调同时收到 agent 的 `request/tool_start/tool_end/tool` 事件与 runner 的 6 个
  `episode_decision`；轨迹 6 步动作 buy/increase/hold/reduce/sell/wait、每步 4 个工具
  （call_id `observe/search/analyze/decide-i`、`status=success`、`audit_attached=true`）、
  generation `model=synthetic-model`/`model_run=false`/`protocol_id=trade_lifecycle_v1`/
  `prompt_version=3`、买卖成交、`review`/`review_generation`、`sample_origin=synthetic_test`；
  `assessment` 为 `closed_trade_episode`、`lifecycle_complete`/`research_chain_complete=true`、
  `countable_model_episode=false`、`domain_quality_review=pending_human`、0 gaps；
  state cursor=6/public_review；run_id 与各步 generation 对应；`export_episode` 写出
  report/assessment 且含完整报告与 `closed_trade_episode`。

## 验证数字（2026-12-21 22:57，Windows x64，Rust 1.99.1）

- `cargo test --offline --manifest-path rust/qagent-integration/Cargo.toml`：
  **1 passed, 0 failed**（端到端测试，~3.4 s；真实 `run_research` 执行，非 mock 状态）。
- `cargo clippy --offline --all-targets -- -D warnings`：clean；`cargo fmt -- --check`：clean。
- `qagent-episode` 回归见其 `PORT-NOTES.md` 末节（56 场景/401 ops/401 一致/240 断言；
  golden 5,230,638 bytes；13 passed + 1 ignored）。

## 边界 / 剩余

- 假模型是静态脚本（`ScriptedModelClient`）；决策中的 evidence/metric 引用由已知合成日期
  静态写入，不解析真实工具返回后动态生成；工具 schema 校验、dispatch、record_tool、
  finalize、render 均走真实 agent/episode 代码。
- 本 crate 的适配器尚未接入 `rust/app`（app 目前只接 status/export/assess）；未跑真实
  OpenAI/SSE/网络（按要求不联网）、未接真实 `DataClientProvider`/SQLite `store::Store`
  （e2e 用 `MemoryStore` + 文件型 episode 存储；`MemoryStore.home` 提供路径）。
- 复盘 `decision_reviews[].step_id` 用静态 `s1..s6`（episode 只要求字符串；Python 集成
  测试用真实 step_id）；不影响账本/评估。
- 未修改 `qagent-agent` / `qagent-llm`；`cargo` 编译 `qagent-data` 的既有 warnings 来自
  其他 crate，本轮未动。

## REVIEW-3 N1 修复与负向 e2e — 2026-12-22 02:10

- `qagent_agent::EpisodeBridge::render_run` 的 `failures` 改为 `&mut Vec<String>`；
  `EpisodeAgentBridge::render_run` 直接透传该共享列表给 `episode::runtime::render_run` /
  `bridge::render_run_value`，不再复制。episode 追加的
  `"未形成已执行决策"` / `"未保存完整的结果与反事实复盘。"` 缺口因此回到 agent，触发
  `status = "partial"`（Python 共享 list 语义）。
- 新增负向测试 `missing_review_submission_propagates_gap_and_marks_partial`：6 个完整决策
  日后，复盘轮 `ScriptedModelClient` 只回文本（不调 outcome/submit_review）。
  断言真实 agent 复盘运行 `status=partial`、报告含缺口与 `## 运行缺口`；runner
  `errors=["结果与反事实复盘尚未完整保存。"]`、batch `status=partial`；
  `trajectory.review` 未保存；assessment `review_recorded=false`、
  `research_chain_complete=false`、`sample_kind=closed_trade_episode`、gaps 含复盘缺失。
  Python 同场景参考探针：`review_run_status: partial has_gap: True review_saved: False`、
  `batch_status: partial`、`errors: ['结果与反事实复盘尚未完整保存。']`、`episode_status:
  completed` —— 一致。
- **数字（当前）**：`qagent-integration` `cargo test --offline` **2 passed**（happy ~3.4 s +
  负向，合计 ~3.7 s），clippy/fmt clean。`qagent-agent` **38 passed**（34 lib + 1 golden
  ~150.8 s + 3 integration；golden 通过未改）与差分 **159/159 matched, 0 mismatched**。
  `qagent-episode` 回归 13 passed + 1 ignored；差分 57 场景/445 ops/445 一致/284 断言；
  golden 5,254,718 bytes stale 0 matches True。
- **改动文件**：`qagent-agent/src/loop_.rs`（trait、调用点、两个测试 Fake 的 `failures:
  &mut Vec<String>`）；`qagent-integration/src/lib.rs`、`tests/e2e.rs`、`PORT-NOTES.md`；
  `qagent-episode/src/time.rs`、`tests/{make_fixtures.py,differential.py,fixtures/,golden/}`、
  `PORT-NOTES.md`。未改 app/Python/其他 crate。
- **剩余**：真实模型/SSE/网络未测；`qagent-agent` trait 变更后 app WIP 若实现
  `EpisodeBridge::render_run` 需同步 `&mut Vec<String>`（本轮按指示未改 app）；N4/N5–N10
  未处理。

## REVIEW-3 N4/N5–N10 与决策零步负向 e2e — 2026-12-22 21:45

- 新增 `zero_step_decision_round_propagates_gap_and_stops_batch`：真实 agent 循环 +
  假模型在首个决策轮只回文本（不调 episode_decide）；`render_run` 把
  `"本时点未形成已执行决策；实际研究工具及失败已留档。"` 追加进共享 failures →
  agent 运行 `status=partial`、报告含 `## 运行缺口`；runner batch `status=partial`、
  `generated_steps=0`、`episode_status=active`、
  `errors=["本轮未执行新决策，保留调查和失败，停止自动推进。"]`、`runs=[(decision,partial)]`；
  trajectory steps 空、review 未保存、state cursor=0。Python 同场景探针输出：
  `batch_status: partial generated: 0 episode_status: active runs: [('decision','partial')]
  errors: ['本轮未执行新决策，保留调查和失败，停止自动推进。']` —— 一致。
- **数字（当前）**：`qagent-integration` `cargo test --offline` **3 passed**（happy +
  复盘未提交 + 决策零步，~3.0 s），clippy/fmt clean。`qagent-episode` 回归 14 passed
  （6 lib+7 episode_test+1 golden）+1 ignored；差分 59 场景/502 ops/502 一致/341 断言；
  golden 502 行 / 5,289,160 bytes stale 0 matches True。
- **未修/剩余**：app 接线/app-case（N5，按指示未改 app）、真实数据源/SQLite Store/
  owned-client/SSE/app golden（N7）、release 资源布局（N10）、`_load` 超大文件路径、
  N8 未知 WinError/更多非打印 repr；详见 `qagent-episode/PORT-NOTES.md` 末节。

## REVIEW-4（R9 错误面 + R3 真实 SQLite Store）— 2026-12-22 23:45

- **R9 三个错误面 e2e**（均先跑 Python 探针，对齐 status/errors/runs/tools）：
  - `forged_reference_fails_tool_and_marks_partial_without_step`：decide 引用
    `evidence_ids=["future"]` → 失败工具 `evidence_ids: duplicated or unobserved
    reference`，无 step；batch `partial`、`generated_steps=0`、
    `errors=["本轮未执行新决策，保留调查和失败，停止自动推进。"]`、active、cursor=0。
  - `early_outcome_tool_failure_keeps_step_and_marks_partial_with_gap`：决策轮先调
    `episode_outcome` → 失败 `工具不在本轮白名单中`，后续正常决策；step 保留 5 个工具
    （首 failed 其余 success）；batch `partial`、`generated_steps=1`、
    `errors=["决策已执行并保存，但运行含缺口；已推进日不会重做。"]`、cursor=1。
  - `duplicate_decision_in_one_run_is_recorded_once_but_both_tools_succeed`：一次真实
    agent run 两次 decide 均 success 且 payload 相同；轨迹 1 step、5 tools、agent
    completed、`usage.tool_calls=5`、cursor=1。
- **R3 离线验证**：Cargo.toml 增加 `store = { path = "../store" }`；新增
  `real_sqlite_store_drives_full_lifecycle_with_scripted_model`：真实 SQLite
  `store::Store` + 真实 `run_research` + bridge + `ScriptedModelClient` 跑 6 日+复盘；
  `store.list_runs()` 7 行、id 与 run_id 一致、status completed、kind research；轨迹
  6 步+review、assessment `closed_trade_episode`/`research_chain_complete=true`。
  仍缺：真实网络数据/owned OpenAI/SSE/release 布局（R3 余项）。
- **R1 影响**：episode uuid seam 改为 thread-local + RAII；`run_episode` 入口清理；
  integration 适配器无需改动；`qagent-agent` 未改；app 未改且
  `rust/app --test episode_commands` 仍 15-case golden 通过。
- **数字（当前）**：`qagent-integration` `cargo test --offline` **7 passed**（~4.3 s），
  clippy/fmt clean。`qagent-episode` 15 passed +1 ignored，差分 502/502、golden
  5,289,160 bytes；app episode_commands 1 passed。剩余同 REVIEW-4 R2/R4–R8（真实网络/
  owned client/SSE/release、81 harness 入 CI、畸形状态/锁边界、更多畸形形状/极端数值/
  WinError/repr、CPython 宽松组合穷举）。
