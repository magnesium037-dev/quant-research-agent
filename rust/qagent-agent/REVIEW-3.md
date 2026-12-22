# 第三次独立复审：`rust/qagent-agent`（REVIEW-2 修复 + P1-3 默认链路接线后）

复审日期：2026-12-22 17:42–18:10。对象：`rust/qagent-agent` 提交 `8b5fd54`（2026-12-22 17:41:37；含 `a5fbd03` 的 `EpisodeBridge` 签名改动）；复审开始时工作树无改动（`git status -- rust/qagent-agent` 为空；17:56 起出现另一 agent 对 `src/bin/agent-driver.rs` 的 test-only `keep_home` 改动，见“环境/并发”，非本复审写入）。只读 `REVIEW-2.md`、`REVIEW-FIXES.md`、`PORT-NOTES.md`、`src/loop_.rs`/`expert.rs`/`reports.rs`/`testing.rs`、`tests/differential.py`、`tests/golden/`、`tests/llm_wiring_test.rs`、`tests/fixtures/reasonix-model-7.json`、`agent-driver.rs`、`src/bin`，以及 `qagent-llm/REVIEW-3.md`、`qagent-llm/src/{config,client,transport,probe}.rs`、`qagent-integration/PORT-NOTES.md`、`rust/app/src/units/{ask,paper,episode}.rs`。离线真实 Python 3.12.10 + 原 FakeClient/FakeStore/真实 loopback HTTP 对照；未联网、未调真实模型、未改源码/tests/录制/MAP/原 Python、未 commit/push。探针与原始输出在仓库外 `E:\Users\Desktop\qa\_review_agent_scratch3`（`harness3.py`、`probe_d.py`、`probe_e.py`、`probe_d_{py,rust}.jsonl`、`probe_e_scenarios.json`、`probe_d_driver_stderr.txt`、`baseline_rust.jsonl`/`baseline_rust.err`）。仅新增本文件。

## 结论

**P1-3 三项接线在默认路径上真实生效**（`with_model_value` 非字符串 model；`ClientOptions` 的 CA/proxy/`cancel_after_chunk` 经 `resolve_client_config`+`client_from_config` 到生产传输；`ReadTimeout` 等错误分类），独立复跑 `llm_wiring_test` 5/5、`lib` 34/34、166/166 golden；`probe_d` 15 例 10 一致。**但本轮独立发现 1 个配置密钥泄露/脱敏差异（G8，P1/P2）与 2 个新增边界差异（G9 paper 非字符串 model；G10 `on_progress` 异常/流式事件），另有 G11 宿主环境差异。** 因此：

- **`ask`/`chat --plain` 可继续作为 app 默认**（核心 166/166 与 5 项 wiring 测试证据充分），前提是修 G8，并接受/记录 G10 与 qagent-llm REVIEW-3 的 P1-1/P1-2（raw-path 代理/gzip 回归，不在本 crate）。
- **`paper run`（本轮刚接入 app）在配置 model 为非字符串时不建议视为等价**：G9 会改变 `paper_step` 成功/失败与状态推进（Python 报 `Invalid trusted paper audit context`，Rust 正常推进）。
- **`episode run`（本轮接入真实 `qagent-integration::EpisodeAgentBridge`）**：接口改动是正向的（`render_run` 改为 `&mut Vec<String>`，与 Python 共享 failures、渲染后 `completed→partial` 一致）；但无独立 REVIEW、无 agent 级 Python 差分，缺 `phase` 的错误键仍不同，且其 e2e 测试本轮未跑；建议补审后再宣称 episode 默认链路。

## 可信范围（本轮独立复现）

- **基线**：重建 `agent-driver`（当前提交）后回放 `tests/golden/scenarios.json`：**166/166 与 `expected.jsonl` 逐字节一致**，0 mismatch。驱动 **stderr 非空（168 字节）**：`progress_raise` 触发的 `catch_unwind` 仍打印 `thread '<unnamed>' panicked at src\bin\agent-driver.rs:453:13: progress boom`（见 G10；`golden.rs` 只在 `returncode != 0` 时检查 stderr，差分脚本不比较 stderr，故 166/166 掩盖了它）。本轮**未重跑**完整 `cargo test --test golden`（~168s）与 Python 侧 166 例重生成；只在基线回放 + 新探针中对真实 Python 对照。
- **测试**：`cargo test --test llm_wiring_test --offline` **5 passed**（1.51s）；`cargo test --lib --offline` **34 passed**（0.18s）。`cargo test` 其余 3 integration + golden 为 `REVIEW-FIXES`/上轮结果，本轮未复跑；`rustfmt/clippy` 未复跑。
- **新探针**：`probe_d` 15 个场景（7 默认客户端/错误路径 + 5 假值 model 回退 + 3 paper 非字符串 model）→ 10 一致、5 差异（其中 2 条仅因 G8 的 `'k'` 脱敏、3 条 G9）；`probe_e`：2 条 G8 密钥泄露 + 1 条真实 loopback 默认链路（隔离代理变量后 `model:7` 两侧一致）。
- **环境/并发**：本轮开始时 `rust/qagent-agent` 与 `qagent-llm` 工作树均干净（提交 `8b5fd54`）；**复审期间（17:56）另一 agent 并发修改了 `src/bin/agent-driver.rs`**（新增 test-only `keep_home` 选项，默认 false、默认输出不变；非本复审改动，本复审只写本文件与 scratch）。基线 166/166 用修改前构建；`probe_d/e` 用其后构建（默认 `keep_home=false`）。宿主 `NO_PROXY` 含 `[::1]`（qagent-llm REVIEW-3 P2-2 已述），未隔离时 Python 默认客户端在 loopback 探针中先报 `InvalidURL`，Rust 正常完成（G11）；`differential.py` 已清代理变量，故 166 例不含该差异。loopback 探针只访问 `127.0.0.1`，未触外网。

## P1-3 接线核验（逐项）

| 项 | 独立验证结果 | 残余/注意 |
| --- | --- | --- |
| 非字符串 `model`（`model_value`/`with_model_value`） | 166 golden 含 7 例：`model_int`(7)/`model_true`/`model_float`(1.5)/`model_list`/`model_dict`/`model_int_compression`/`model_config_int`，全部字节一致；`probe_d` 追加 5 例假值 `0`/`false`/`""`/`[]`/`{}` + `QAGENT_CONFIG model=7` 全部一致（`model=[] or config`→7，Rust `py_truthy` 同）；**默认客户端路径**（无注入 client、`QAGENT_CONFIG` 含 `"model":7` + 真实 loopback HTTP、代理变量隔离）两侧请求体均 `"model":7`、均 `completed`、`loop-7` 一致（`probe_e`）；`probe_tools(client, impl Into<Value>)` 由 `probe_tools_forwards_raw_model_values`（7/true/1.5/list/dict+string，独立运行通过）验证请求 `model_value`/`to_json.model`。 | 非字符串 model 进入 paper 审计上下文见 G9；episode 的 `context["model"]` 保存原始 JSON、`model_run` 仍由 `client.is_none()||client_is_openai` 计算（与 Python 同）。`probe_tools` 非字符串仅 Rust 单测，无 Python 差分（`qagent-llm` 545 例含 probe raw model）。 |
| `ClientOptions` 透传（CA/proxy/timeouts/redirect/`cancel_after_chunk`） | `loop_.rs:1048-1061` 默认客户端确实走 `resolve_client_config` + `client_from_config(config, client_options)`；`cancel_after_chunk` 覆盖 `ClientOptions`。`llm_wiring_test` 5/5 独立通过：① `ssl_cert_file` 缺失→构造期 `FileNotFoundError`、无请求、partial+落库；② 显式 `ProxyConfig`→不可达目标经 loopback 代理、absolute-form `POST http://127.0.0.1:9/v1/chat/completions HTTP/1.1`、completed 含 `via-proxy`；③ `cancel_after_chunk=false`：80ms 取消→`cancelled`+`用户取消…`，<700ms；④ `true`：250ms 读超时→`partial`+`ReadTimeout`、无 `用户取消…`、200–1500ms；且流式请求体 `"model":7`。 | **默认 `cancel_after_chunk` 仍为 `false`**（Rust 及时取消），Python 默认是“下一个 chunk 后才检查/读超时”；`ask`/`chat` 不设 cancel token 故无感，但调用方若要对齐 Python 需显式 `with_cancel_after_chunk(true)`（REVIEW-FIXES 已声明）。CA 只测“缺失失败”，未做注入 CA 的成功 TLS 握手（`qagent-llm` 覆盖）；app `ask` 未透传自定义 `ClientOptions`（仅进程 env 的代理/`SSL_CERT_FILE` 生效；显式注入是编程 API）。 |
| 取消/错误分类 | `loop_.rs` 压缩/主流式/非流式/`streamed_message` 现在只在 `error.is_cancelled()` 时归为 `cancelled`；`ReadTimeout` 等传输错误保持普通失败（`loop_.rs:449-475, 1445-1465`）；`cancel.is_cancelled()` 的前置/后置检查仍在（压缩 create 后、主循环顶）；`llm_wiring_test` 的 `true` 用例实测 `ReadTimeout`；`probe_d` 默认客户端错误路径：缺 `LLM_API_KEY`、`QAGENT_CONFIG` model list/dict、坏 URL/端口 5 类观察层一致（`partial` + 对应 `缺少模型配置: LLM_API_KEY`/`TypeError`/`LLM_BASE_URL 须为…`/`LLM_BASE_URL 端口无效`）。 | 非流式“取消置位后请求报 `APITimeoutError`”与流式“首块前取消”仅代码审读，未做精确时序对照（qagent-llm REVIEW-3 P2-4 已列）；`on_progress` 异常分类见 G10（不等价）。 |

## G 项复核（REVIEW-2）

166/166 golden 覆盖上轮全部 G1–G7 修复 case（含 G1 畸形 `tool_calls`/`id`/`arguments`、G2 `as_of` 13 形态、G3 20 例、G4 缺可选键/`source_records`、G5 framework/脱敏/close/`progress_raise`、G6 6 类 JSON、G7 null 上下文、paper 9 例），Rust 回放全部一致，未观察到回归。新探针 `probe_d/e` 额外确认：假值 model 回退、默认客户端错误类、loopback 默认链路与 G8/G9 新差异。**注意**：`progress_raise` 的观察一致但 stderr 不一致（G10），旧 G5 仅覆盖主循环首次 `context` emit 的 panic。

## 新发现（按严重度）

### G8 [P1/P2] 默认客户端构造失败时，配置 apiKey 未进入脱敏器 → 报告/落库保留明文（Python 已脱敏）

- 触发：`client=None`（默认路径），`QAGENT_CONFIG` 含 `apiKey`，且 `resolve_client_config` 的 URL/端口校验失败（或 `client_from_config` 构造失败，如 CA 缺失）——但 `LLM_API_KEY` 未在进程 env 中。
- 根因：Python `client_from_env()` 先 `model_config()`，其中 `os.environ.setdefault("LLM_API_KEY", str(apiKey))` 在 URL 校验**之前**执行；即使随后 `client_from_env()` 抛错，`clean()` 已能脱敏配置 key。Rust 的 `resolve_client_config` 只读配置、不改 env；loop 的配置 key 注入在 `client_from_config` **成功之后**（`loop_.rs:1065-1069`，`client.redactor().llm_api_key` 分支），失败路径 `break 'try_region` 前未注入；而 `final_redactor` 仅来自 `Redactor::from_env()`。
- 复现（`probe_e.py`，真实 Python vs driver）：
  - env `QAGENT_CONFIG=<file {"apiKey":"cfg-secret-key-123456","model":"m","baseUrl":"http://localhost:1/v1"}>`（`LLM_API_KEY` 未设），或 `LLM_BASE_URL=http://localhost:1/v1` + 同文件；question = `请核对 cfg-secret-key-123456 是否泄露`，无 responses。
  - Python：`partial`，report 中 `请核对 [REDACTED] 是否泄露`，`finished`/落库结果无明文；
  - Rust：`partial`，report **`请核对 cfg-secret-key-123456 是否泄露`**，`finished`/`result.working_memory` 保存明文（`secret_in_report=True`、`finished_secret=True`）。
  - 同一根因的短 key 现象（`probe_d` 的 `default_config_bad_url`/`bad_port`，`apiKey:"k"`）：Python 把 JSON 文本里所有 `k` 替换（连 `token_usage`→`to[REDACTED]en_usage`、`working_memory`→`wor[REDACTED]ing_memory` 也变），Rust 原样；导致 `$.finished` key 名 diff。
- 影响：真实配置 key 若出现在 question、工具输出、记忆/摘要或错误文本中，Python 会在报告/SQLite 脱敏，Rust 在“客户端构造失败”这一路径**写入明文**；属于安全/数据落库差异，不只是文案。`llm_wiring_test` 的 CA 失败用例设了 `LLM_API_KEY=test-key`，故未覆盖“仅配置 key”场景。
- 建议：在 loop 进入 try/`resolve_client_config` 之前，用与 `ClientConfig.redact_api_key` 相同的 `setdefault` 语义先算出配置 key 并注入 `final_redactor`（`LLM_API_KEY` 不存在时才注入；存在空串时不注入）；或在 `resolve_client_config` 错误上附带该 key 给调用方。补差分：`default_bad_url_config_key_in_question`（env 未设/空串两种，含真实 key）、`default_missing_ca_config_key`。

### G9 [P2] paper 模式 + 非字符串 model：Python `paper_step` 审计失败，Rust 正常推进

- 根因：Python `paper_context["model"] = model` 保留原始值（如 `7`/`["m"]`/`True`），`paper_step` 将其作为 `audit_context["model"]` 传入 `step_session`；`paper.step_session` 要求 `audit_context` 的 `run_id/model/protocol_id` 均为 1..200 字符的无控制符字符串，非字符串 → `ValueError("Invalid trusted paper audit context")`。Rust `dispatch.rs` 的 `PaperContext.model` 是 `String`，loop 用 `model_text = py_str(model_value)`（`loop_.rs:1099-1101`）→ `"7"`/`"['m']"`/`"True"`，审计通过并推进状态。
- 复现（`probe_d`，`paper-home` fixture + `paper_step hold`，`options.model` = `7` / `["m"]` / `true`）：
  - Python：工具失败 `paper_step: Invalid trusted paper audit context`，报告 `未推进；…` + `本轮没有成功推进虚拟盘…`，`status=partial`，`paper_steps=[]`，状态 cursor 0；
  - Rust：`paper_step` 成功、`completed`、`paper_steps=1`、状态推进；事件/报告/`post_status` 全不同。
- 影响：`REVIEW-FIXES` 已列为残余（“`AuditContext.model` is typed”）；但 `rust/app/src/units/paper.rs:296-325` 已把 `paper run` 接到 agent paper 模式且不显式传 model → 配置 `model` 为非字符串时，Python `paper run`（原实现）会在 `paper_step` 审计失败，Rust app 会正常推进/写状态。属状态/成功路径差异，不只是错误文案。episode 的 `_generation.model` 同属 typed 边界，风险类似（未单独探）。
- 建议：paper 模式按 Python 原值传审计 model（或显式把非字符串 model 判为 `Invalid trusted paper audit context`）；若产品决定“Rust 更宽容”，需 known-diff + 用户确认并记录 app 差异；补 `paper_model_{int,list,true}` 差分 case。

### G10 [P2/P3] `on_progress` 异常/流式事件与 Python 仍不等价（含 stderr panic 噪声）

1. **捕获的 panic 仍由默认 panic hook 打印到 stderr（新确认）**：`Emitter::emit`（`loop_.rs:335-347`）`catch_unwind` 后转为 `pending_error`，但未临时替换/抑制 panic hook；`progress_raise` 一次运行即向 stderr 打印 `thread '<unnamed>' (pid) panicked at src\bin\agent-driver.rs:453:13: progress boom` + backtrace 提示（本轮基线 `baseline_rust.err` 168 字节）。Python `on_progress` 抛 `ValueError` 不打印任何 stderr。`golden.rs` 只在 `returncode!=0` 时看 stderr；`differential.py` 不比较 stderr，故 166/166 隐藏。`ask` 若在真实回调中 panic，CLI stderr 会多出 panic 文本（含线程名/pid/行号）再输出正常报告。**建议**：`catch_unwind` 期间用 `panic::take_hook/set_hook` 静默（或用 `panic::always_abort` 之外的受控 hook），并补 stderr 断言。
2. **检查点缺口（代码审读，未单独跑 selective 探针）**：`check_progress!()` 覆盖 `context`(1388)、压缩 `request`(1143)、主 `tokens`(1489)、`reasoning`(1540/1563)、`tool`/`tool_start`(1607/1617)、`tool_end`(1970)，但：
   - 主循环 **`request` emit（1416）之后没有 check**：下一次检查在 1489（create 返回、tokens 后）。若回调只在 `request` 事件抛错，Python 在 `emit("request")` 即抛出→外层 except→**不调用模型**；Rust 仍会执行 `client.create`（多一次模型调用/请求记录/费用），之后才以 pending_error 结束。
   - 压缩 `tokens` emit（471）与 `streamed_message` 事件回放（604）后无 check；Python 在 `compress_memory` 的 `try` 内 emit `tokens`，回调异常被 `except Exception` 捕获→**按压缩失败回退 extractive + warning `摘要压缩失败（ValueError）` 并继续主循环**（最终 completed、model_calls=2）；Rust 把异常存为 pending_error、仍采用模型摘要，直到 `context` emit 后（1388）才以 `progress boom` 中止（partial、model_calls=1、无压缩失败 warning）。流式事件回放后也要到 `reasoning`(1539/1563) 才检查，期间已 emit `reasoning` 并可能产生额外事件。
   - 这些与 REVIEW-FIXES 的“covers main-loop/context/request/reasoning/tool emits, not callbacks raised inside compress_memory/streamed_message”一致；但 `request` 也在声明覆盖内却实际缺检查，属新的具体缺口。
3. **流式事件顺序/时机**：`streamed_message` 用 sink 收集事件（`loop_.rs:575-604`），在 `client.streamed_message` **返回后**才逐条 `emitter.emit`；Python 在流循环中逐 chunk 立即 `emit("stream")`、结束 `emit("stream", final)`/`tokens`。相对顺序（stream…→tokens→reasoning）一致，但 preview 实时性/中途取消（回调或 UI 依赖进度）不同；`llm_wiring_test` 的两个取消用例用计时器+token，不检查 progress 事件时间/顺序。**建议**：把 sink 改为直接转发 `emitter.emit`（或至少检查 pending_error），并补“回调在 stream/tokens/request/压缩 tokens 抛错”的差分/单测与 stderr 检查。

### G11 [P3/环境] 默认链路在宿主 `NO_PROXY` 含 `[::1]` 下 Python 构造失败、Rust 成功（qagent-llm REVIEW-3 P2-2 的 agent 级表现）

未隔离宿主代理变量时，`probe_d` 的 `default_loopback_model_7`：Python `run_research(client=None, model=None, QAGENT_CONFIG 含 model 7 + 127.0.0.1 baseUrl)` 在 `client_from_env()` 构造期抛 `InvalidURL`（host `no_proxy` 含 `[::1]`），`partial`+report `- InvalidURL`；Rust 正常完成 `loop-7`。隔离 8 个代理变量后（`probe_e`），两侧 `completed`、请求体 `"model":7`、报告 `loop-7` 一致。该差异根源在 `qagent-llm`（`httpx` 的 `NO_PROXY` 解析），非 agent 引入；但说明 agent 默认链路在真实宿主环境下仍会出现“Python 不可构造/Rust 可运行”的状态差。`differential.py`/166 例已清代理变量，不覆盖。建议在用户可见已知差异列出，或按 qagent-llm REVIEW-3 决策处理。

## paper / episode bridge 接口改动对 agent 的影响

- **`EpisodeBridge::render_run` 改为 `&mut Vec<String>`**（`a5fbd03`，`loop_.rs:121-127, 1988`）：与 Python `render_run(context, answer, failures)` 共享同一 `failures` 列表一致；bridge 在渲染时追加的缺口（如 `本时点未形成已执行决策…`）会进入 `failures`，随后 `completed→partial` 投影（`loop_.rs:2048+`）生效，顺序与 Python（render_run 后 `if failures and status=="completed"`）一致。**正向**。
- **新 `qagent-integration::EpisodeAgentBridge`**（`rust/qagent-integration/src/lib.rs:67-130`，`qagent-episode` bridge 值适配器 + 真实 `run_research`）已由 `rust/app/src/units/episode.rs:487-531` 用于 `AppRunnerBackend`（app 的 `episode run` 走真实 agent loop）。`EpisodeBridge` 的 `make_context` 接收 `(store, session_id, run_id, model, model_run)`，`render_run` 对 `Null` 映射 `None`（初始化失败报告）。**但**：`qagent-integration` 无独立 `REVIEW.md`，其 `tests/e2e.rs` 本轮未运行；agent 侧仍无真实 bridge 的 Python 差分（只有 `FakeEpisode` 单测 + `qagent-integration` 自测）；缺 `phase` 的错误键仍是 Python `'home'` vs Rust `'phase'`；`PaperContext.model` 的 typed 问题（G9）与 `Episode` 的 `_generation.model` 同类风险。
- **`paper run` 接入 app**（`paper.rs:296-325`，默认 `client=None` 由 agent 解析）：使 G8（配置 key 脱敏）与 G9（非字符串 model 审计）成为 app 默认路径的实际边界；`paper run` 原先的 Python 回退被移除后，这两项应在 app 级比较中显式记录/修复。
- 结论：paper/episode 的 **agent 接口**方向正确；但“已接线”不等于“已与 Python 等价”。建议给 `qagent-integration` 做一次独立复审 + agent 级差分（真实 bridge + 合成 episode 状态 + 真实 `run_research`），并补 G8/G9/G10 的回归。

## 未覆盖 / 残余盲区

- 流式真实 SSE 端到端（`agent-driver` 的 `ScriptedResponse::Stream` 不记 `stream_requests`；`llm_wiring_test` 只覆盖取消/超时，不比对 progress 事件顺序）；真实 TLS 注入 CA 成功握手（仅缺失 CA 失败；qagent-llm 自测）；raw-path 代理/gzip（qagent-llm REVIEW-3 P1-1/P1-2，属本 crate 外）；深嵌套 JSON 阈值（llm REVIEW-3 P2-1）；`NO_PROXY` 细节（P2-2）；`episode`/`paper` 真实模型/数据源与 live `DataClient`；`qagent-integration` e2e 测试；非流式取消时序/写超时；`cancel_after_chunk` 默认值（app 未设置）与 Python 差异；`probe_tools` 非字符串仅 Rust 单测；`cargo test --test golden` 与 Python 侧 166 例重生成本轮未重跑；`qagent-llm` 非字符串/畸形响应在真实 SDK 下与 FakeClient 的低置信边界仍沿用上轮说明。

## 建议补充的 case（按优先级）

1. **G8**：`default_bad_url_config_key_in_question`（`apiKey=cfg-secret-key-123456` + `baseUrl=http://localhost:1/v1` + question 含 key；env `LLM_API_KEY` 未设/空串）、`default_missing_ca_config_key`；断言 report、`finished`、`events`、`working_memory` 无明文。
2. **G9**：`paper_model_int`/`paper_model_list`/`paper_model_true`（paper fixture + `paper_step`；Python `paper_step: Invalid trusted paper audit context` vs Rust 推进）；同时补 episode `model` 非字符串的 `_generation` 审计（若 qagent-episode 校验）。
3. **G10**：`progress_raise_request_only`（回调仅 `request` 抛）、`compress_progress_raise_tokens`（压缩带 usage，回调仅 `tokens` 抛）、`stream_progress_raise`；断言 `requests` 长度、`usage`/`model_calls`、压缩 warning、progress 序列与 **stderr 为空**。
4. 默认链路错误：`default_missing_api_key`、`default_bad_url`、`default_bad_port`、`default_config_model_list/dict`（本轮观察一致，建议固化为 case）；`model_config_int` + 真实 loopback（隔离代理）默认客户端 `model:7`。
5. `qagent-integration` 真实 bridge：`episode_make_context_null/fail`、`episode_render_run_appends_gap`（bridge 追加 failure → partial）、`episode_missing_phase`；与 `qagent-episode` 联合对拍。

## 复现

```powershell
cd E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022
# 基线（Rust 166/166；stderr 168 字节为 G10）
rust\qagent-agent\target\debug\agent-driver.exe rust\qagent-agent\tests\golden\scenarios.json > E:\Users\Desktop\qa\_review_agent_scratch3\baseline_rust.jsonl 2> E:\Users\Desktop\qa\_review_agent_scratch3\baseline_rust.err
F:\环境\rust\cargo\bin\cargo.exe test --manifest-path rust\qagent-agent\Cargo.toml --offline --test llm_wiring_test   # 5 passed
F:\环境\rust\cargo\bin\cargo.exe test --manifest-path rust\qagent-agent\Cargo.toml --offline --lib                 # 34 passed
# 新探针（真实 Python + driver；只写 scratch）
$env:PYTHONPATH='src'
E:\Users\Desktop\qa\.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch3\probe_d.py
E:\Users\Desktop\qa\.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch3\probe_e.py
```

原始输出：`probe_d_{py,rust}.jsonl`、`probe_d_driver_stderr.txt`、`probe_e_scenarios.json`、`baseline_rust.{jsonl,err}`。`probe_d.py` 的 `paper_model_*` 与 `default_config_bad_url/bad_port` 差异即 G9/G8；`probe_e.py` 直接给出 G8 的明文报告与 loopback `model:7` 对照。未写仓库 `tests/scenarios.json`/golden。
