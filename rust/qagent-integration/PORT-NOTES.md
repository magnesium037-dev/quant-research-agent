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
