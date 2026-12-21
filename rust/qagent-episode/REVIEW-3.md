# `qagent-episode` 第三次独立复审（REVIEW-3）

复审对象：commit `989f078` 的 `rust/qagent-episode` 与 `rust/qagent-integration`（`git archive HEAD` 解出的干净树，用于离线构建/对照）；并只读检查了工作树中未提交的 app 接线 WIP。对照原 Python：`src/qagent/episode*.py`、`trajectory.py`、`expert.py`、`agent.py`、`cli.py`、`tests/test_episode*.py`。
复审日期：2026-12-21。复审人只写了本文件；未改源码/tests/fixtures/录制/MAP/原 Python，未 commit/push，未联网，未调用真实模型。临时探针/脚本在 `%TEMP%`（文末列出）。
**环境说明**：复审开始时工作树有并发未提交改动（`rust/qagent-data`、`rust/app`、`rust/qagent-episode/src/episode.rs`、`scripts/record_original.py` 等），直接构建被上游 `qagent-data` 中间态阻塞；因此所有构建/差分/e2e 数字都在 `HEAD` 干净树（`%TEMP%\qa-head`）上取得，工作树 WIP 只做只读审阅并在 N5 标注。

## 结论

**G1–G5、G7–G10 与 REVIEW-1 的 F1/F3/F6/F7/F8 均已实证修复；G6 casefold 全码点一致；G2 时间戳仍不完整且引入新的偏移长度误收回归（N2）、分数秒+空格误收（N3）。**
真实 e2e **确实**走真实 `qagent_agent::run_research` + `EpisodeBridge` + `RunnerBackend`（仅模型为 `ScriptedModelClient`），不是只测 adapter；但只覆盖 happy path，且发现 **N1 [P1]**：agent trait 的 `render_run` 接收不可变 `&failures`，episode 追加的运行缺口传不回 agent，导致复盘未保存/未形成决策时 Rust 状态仍为 `completed`，Python 为 `partial`。
**建议：不要把 `episode create/run` 按现状宣布接入 app。** 工作树已有未提交的 app create/run 接线 WIP，但无 app case/测试、录制脚本被改为固定 uuid/step id/datetime/source，且 N1/N2/N3 未修，尚无 Python↔Rust app golden；`status/export/assess` 可继续保留。

| 项 | 状态 | 关键证据 |
|---|---|---|
| G1 `_when` >80 | ✅ 修复 | 86 字符长小数秒：py/rs 均 `time_isolated=True, gaps=3` |
| G2 时间戳语法 | ⚠️ 部分+回归 | 111 形态旧表仅 3 分歧；119 新形态表 22 分歧（N2/N3/N4） |
| G3 bridge `call_id` | ✅ 修复 | 9 种 `call_id` 类型/值完全一致；`_successful` 真值一致 |
| G4 回调/ClientSlot/home | ✅ 修复 | 回调同型 `&mut FnMut + Send`；`client_slot/downcast_client` 可下转 `dyn ModelClient`；e2e 跑通；`home` 解析经差分 `runner_partial` 验证 |
| G5 `search` 分词 | ✅ 修复 | 8 种 query（含 U+001C..1F）与 Python 一致 |
| G6 casefold | ✅ 修复 | 全 1,112,064 码点 `casefold` 与 Python 3.12.10 **0 差异**（含 `ϐ/ŉ/ΐ/Ꭰ/İ/ẞ/և`）；检索命中一致 |
| G7 OSError/repr | ✅ 大部 | `load_protocol` 目录/缺文件/撇号路径逐字一致；`export` 撇号双引号一致；未知 WinError 映射与 repr 非打印字符残差（N8） |
| G8 list 未符号化持仓 | ✅ 修复 | `{"positions":[{"quantity":5}]}`：py/rs `final_position_flat=False` |
| G9 非对象 `program_result` | ✅ 修复 | `[]`/`5`/`"x"` 均 `AttributeError: '<type>' object has no attribute 'items'` |
| G10 资源路径 | ✅ 修复（debug 布局实测） | 复制 exe+`resources/qagent/knowledge/...`、换 cwd：命中打包来源/协议；缺资源走 debug 源码回退；release 布局未构建（N10） |
| `qagent-integration` e2e | ✅ 真实但仅 happy path | 干净树 `cargo test` 1 passed（3.26 s）；7 次真实 agent run、agent 事件+tools/finalize/render 均真实执行（N7） |

## 本次独立验证基线

- 干净 HEAD：`qagent-episode` `cargo test --offline` **13 passed, 0 failed**（lib 5 + `episode_test` 7 + golden 1；golden 7.7 s）；`qagent-integration` `cargo test --offline` **1 passed**（e2e 3.26 s）。
- 干净 HEAD：`tests/differential.py` **56 场景 / 401 ops，401/401 一致，0 mismatch，240 断言通过；golden 401 行 stale 0 matches True**（输出 `401` 行与 PORT-NOTES 一致）。
- 探针对照（见下）：时间戳 230 形态、全码点 `isspace`/`casefold`、F1 边界、F4/F7/G7/G10、F5/G8/G9、bridge `call_id`、证据 15:00 切点、attempts/stale 顺序。

## G1–G10 核验细节（与上表互补）

- G1：`time.rs:73-81` 去掉 `parse_when` 的 80 上限，仅 `evidence_timestamp` 保留；探针 86 字符长小数秒与差分 `assess_timestamp_edges` 均一致。
- G2：原 111 形态表（REVIEW-2）从 25 分歧降到 3（其中 2 个是 N2 新回归、1 个 basic-week 无分隔）；新 119 形态表见 N2–N4。已修形态确认：`Z`/`z` 不作分隔符（`2024-01-01Z10:...` 拒）、`Z` 前只允许单个空格/制表符（`...  Z`/` \t ` 拒）、`2024W011T...`、`T10+08:00`、`10:00:00.+08:00`、`+08:00:00.5`、`+08:60`→+09:00、`+08:00:00:00`、`z+08:00`、`T10:00:00 Z`。
- G3：`bridge::record_tool_value` 改用 `record_tool_json`（`runtime.rs`），`call_id` 原值保留；探针 `bridge_record` 对 `None/0/False/5/5.0/""/"call-1"/[1]/{"a":1}` 与 Python 完全一致；`_successful` 对 `None/0/False/""` 为 False、其余 True。
- G4：`runner.rs:36-49,98`（`ClientHolder`/`client_slot`/`downcast_client`、回调同型）；`run_episode` 入口 `resolve_path(home)`（`runner.rs:156-166`）；差分 `runner_partial` 断言 `calls[].home` 绝对且无 `..`；e2e 用 `client_slot::<dyn ModelClient>`→`downcast_client` 成功并产生 agent 事件 `request/tool_start/tool_end/tool` + 6 个 `episode_decision`。
- G5：`episode.rs:1057` 按 `py_isspace` 自行分词；`\x1c`/`\x1f`/`a\x1cb` 等与 Python 均返回 7 条。
- G6：`casefold_table.rs`（1,530 条）经全码点 1,112,064 扫描 0 差异；`search` 对 `ϐ→β`、`ŉ→ʼn`、`ΐ→ΐ` 与正向查询一致。
- G7：`load_protocol` 目录：py/rs 均 `PermissionError: [Errno 13] Permission denied: '<path>'`；缺文件/撇号路径逐字一致；`export` 撇号路径双引号一致；`target_is_dir` rename 类一致（`PermissionError [WinError 5]`，仅临时名不同）。
- G8：`trajectory::position` 对 list 行缺 `symbol` 视为 `None`；`assess_episode` 额外扫描未符号化非零行；探针与差分一致。
- G9：`runtime.rs` 开头对非对象 `program_result` 抛 `AttributeError`，`py_type_name` 覆盖 None/bool/int/float/str/list/dict。
- G10：`resource_path` exe 候选在前、结尾 `resolve_path`；打包布局实测命中 `pkg/resources/qagent/knowledge/*`；debug 无 exe 资源时回退源码树；`load_default_protocol` 缺资源返回 errno 2 的 `FileNotFoundError`（代码路径；debug 下被源码回退遮蔽，未在 release 实测）。

## 新发现与残余差异（可复现）

### N1 [P1] `render_run` 的 gap 不回传 agent `failures`：复盘未保存/未成决策时状态写成 `completed`
- 位置：`qagent-agent/src/loop_.rs:1983-1987` 把 `&failures` 传给 `EpisodeBridge::render_run`（不可变），`2022-2024` 仅在 `failures` 非空时把 status 从 completed 改 partial；`qagent-integration/src/lib.rs:132-137` 复制 `failures.to_vec()`，episode `render_run` 追加的缺口只进副本；Python `agent.py:978-987` 传同一可变 `failures` 列表，`episode_runtime.render_run`（`episode_runtime.py:262-264`）向其中 `append` 缺口，故 status 变 `partial`；`episode_runner.py:57-59` 据此加 error 与 `partial`。
- 复现（真实 agent 循环 + `ScriptedModelClient`；把 e2e 复盘轮的 3 个响应替换为 1 个纯文本响应，即模型未调用 `episode_submit_review`）：
  - Python（真实 `agent.run_research` + `episode_runner.run_episode`）：复盘 run `status=partial`、报告含"未保存完整的结果与反事实复盘。"、`review_saved=False`；批次 `status=partial`，`runs=[('review','partial')]`，`errors=['结果与反事实复盘尚未完整保存。']`，`episode_status=completed`。
  - Rust（e2e 同构探针 `%TEMP%\qa-head\rust\qagent-integration\tests\probe_gap.rs`）：`last_run_status="completed"`、报告含同一 gap、`review_saved=false`；批次 **`status="completed"`**，`runs` 全部 `completed`，`errors=[]`。
- 影响：`episode run` 的 `status`、`runs[].status`、`errors` 与退出码（CLI 遇 `partial` 返回 1）在"复盘未完整保存"以及"决策轮未形成已执行决策"（`render_run` 加"本时点未形成已执行决策…"）两类路径与 Python 相反；模型只说文字不提交复盘时会被当成成功完成。ADR-002 要求 JSON/退出码精确。
- 建议：`EpisodeBridge::render_run` 签名改为 `failures: &mut Vec<String>`（`qagent-agent` 调用处、integration adapter、bridge `render_run_value` 同步），或返回新增 gap 由 agent 合并；补 e2e 负向 case（复盘未提交、决策轮零步）并同时跑 Python 与 Rust 对照；差分 `render_run` 的 `failures` 目前只在 ScriptedBackend 内验证，需加 bridge 级断言。

### N2 [P2，G2 回归] `parse_offset_micros` 不再约束冒号分段长度，误收 12 种 Python 拒绝的偏移
- 位置：`time.rs:256-324`（`275-289`：只禁空/非数字，未要求每段 2 位；`4` 段或 `:FF` 可叠加小数）。
- 实测（Rust 收/Python 拒，`_timestamp` 与 `_when` 均如此）：`+8:00`、`+08:0`、`+8:0`、`+08:000`、`+008:00`、`+08:00:0`、`+08:00:000`、`+8:00:00`、`+08:0:00`、`+000:00:00`、`+08:000:00`、`+08:00:00:00.5`。例：`2024-04-01T10:00:00+8:00` 被 Rust 当 `+08:00` 接受。
- 端到端（`create` sources `available_at`）：`+8:00`/`+08:0` → Python `create` 抛"Evidence requires an ISO date or timezone-aware timestamp"且不建库；Rust 创建成功并把该来源列为可见（`source_ids=['m']`）。
- 建议：冒号分段（除 4 段 `:FF` 特例）强制每段恰 2 位；把上表加入 `timestamp_grammar_edges` 拒绝组（现有 6 拒 + 10 收未含）。

### N3 [P2] 时间分数秒后接空格/`Z`、以及小写 `z`+空格时误收
- 位置：`time.rs:135-161`（对 `time_part` 无条件去尾部一个空格/制表符、并在 offset 前无条件去小写 `z`）。
- 实测（Rust 收/Python 拒，`_timestamp`/`_when` 同）：`2024-01-01T10:00:00.5 +08:00`、`2024-01-01T10:00:00.5\t+08:00`、`2024-01-01T10:00:00.5 Z`、`2024-01-01T10:00:00z +08:00`。而 `10:00:00 +08:00`、`10:00:00 Z`（无分数）两边均收。
- 端到端：`.5 +08:00`、`.5 Z`、`z +08:00` 作为 source `available_at` 时 Python 拒绝 create、Rust 建库成功（`.5 Z` 因解析为 UTC 18:00 而不可见，但仍建库；前两者可见）。
- 建议：仅当时间无小数部分且无小写 `z` 时允许单个空格/制表符；`z` 仅允许紧邻偏移（`10:00:00z+08:00`）；补 4 条拒绝用例。

### N4 [P3，冷门 Python 语法] Rust 仍拒的合法/怪异形态（不影响常见数据）
- `2024-01-01z10:00:00+08:00`（小写 `z` 作日期时间分隔符，Python 收为 +08:00；大写 `Z` 分隔符双方拒）；`2024-01-01T100+08:00`（Python 解析为 10:00）；`2024-01-01T10:00:00:5+08:00`（第 4 个冒号段作分数秒 → .5 s）；无分隔符：`20240101100000+08:00`（Python → 当日 00:00+08）、`2024-01-01010:00:00+08:00`、`2024-01-01910:00:00+08:00`、`2024W01110:00:00+08:00`（后三为 10:00+08）。属 CPython `fromisoformat` 宽松解析怪癖；建议在 PORT-NOTES/PORT-NOTES 已知限制列明，不必全部复刻，但已知限制不能只写"offset 小数秒/ordinal"（这些已修/已收），应列出剩余类别。

### N5 [P2，app 接线 WIP] 工作树 create/run 接线未验证、录制被改为固定 uuid/step id
- 现状（截至 23:40）：未提交改动含 `rust/app/src/units/episode.rs`（`run_create`、`AppRunnerBackend`、`run_episode_cli`）、`fixture.rs`（`episode_ids`/`episode_sources`）、`Cargo.*`、`qagent-episode/src/episode.rs`（`create_episode_with_id`）、`scripts/record_original.py`（patch `episode.uuid`、`episode.datetime`、`_source_snapshot`）。`rust/app-cases` 与 `rust/app/tests/episode_commands.rs` **尚未**出现 episode create/run case/测试（仍是 HEAD 的 status/export/assess）。
- 风险点：
  1. **step id 不对齐**：`record_original.py:168-176` 用 `episode_ids` 同时固定 episode id 与 `decide_episode` 的 step id；Rust 仅 `create_episode_with_id` 固定 episode id，`decide_episode` 仍随机 UUID（`episode.rs:uuid::Uuid::new_v4()`），`fixture.episode_ids` 只被消费 `.first()`。若 app case 比较 `episode run` 的 SQLite run 行/`result.episode_steps[].last_step.step_id` 或 state 文本，录制值会固定、Rust 随机 → 必须加 Rust step-id seam 或只比较规范化 UUID（并保证录制脚本同样不固定 step id）。
  2. **录制脚本改动**：固定 `episode.datetime` 与 `_source_snapshot` 改变 Python 录制基线；这是合理的确定性 fixture seam（与 Rust `FixedClock`/`episode_sources` 对齐），但必须逐项对照并在 app-case 说明中标注，不能据此宣称时间/资料包语义已与原始真实调用等价。
  3. **生产路径未测**：`build_provider(None)` 走真实 `DataClientProvider`（会联网）；离线 app case 只覆盖 fixture `episode_sources`/`episode_ids`/`ScriptedModelClient`。`episode create` 的真实 AKShare/Tencent 路径、`episode run` 的真实 OpenAI/owned-client（`client=None`）路径仍未验证；fixture 模式靠 `client_is_openai = fixture_client && request.client.is_none()` 让 `model_run=true`，生产模式靠 `options.client.is_none()` 时为 true，两条分支在离线测试里只覆盖前者。
  4. **文档过期**：`units/episode.rs:1-10` 仍写 create/run 走 Python；`episode create` 失败时的 `store.create_run`/`finish_run` 顺序与 `record_creation_failure` 需与 `cli.py:227-239` 逐项对照（已读：order/keys 基本一致；KeyboardInterrupt→cancelled 不适用）。
- 建议：接入 app 前完成 N1/N2/N3；补 `app-cases` 的 episode create/run 录制与 `episode_commands.rs` 断言（stdout、stderr、退出码、SQLite run 行、episodes 文件、episode_exports 文件），并在录制/回放两端处理 step id（统一不固定或统一规范化）；同时更新 doc 注释。

### N6 [P3] golden 测试对行尾敏感，fresh checkout（autocrlf）可能误失败
- `tests/golden.rs:93-106` 用 `golden.lines()` 逐行比较（会吃掉 `\r`），最后又断言 `joined.len() == golden.len()`（LF 拼接 vs 文件字节）。在干净树用 `git archive HEAD` 解出时因 CRLF 即触发 `normalized output bytes must equal golden bytes`（行内容全等），转 LF 后通过；工作树当前 golden 为 LF，但新克隆在 `core.autocrlf=true` 下会 CRLF → 该测试会失败。建议比较前归一化 `\r\n`，或删除字节长度断言改用换行归一后的字节/行数。

### N7 [P3] e2e 的真实性与覆盖边界
- 真实：`tests/e2e.rs` 调 `qagent_agent::run_research`（`ScriptedModelClient` 是真实 `ModelClient` 实现），经 `EpisodeAgentBridge` 真走 `make_context/initial_messages/dispatch/record_tool/finalize/render` 与 `AgentRunnerBackend`/`run_episode`；7 次 run、21 个响应、每步 4 工具、audit 绑定、review、assessment、export 均断言；`qagent_agent` 侧 `tool_start/tool_end/tool` 事件确有到达（非 adapter mock）。不是只测 adapter。
- 未覆盖：仅 happy path——无模型输出非法参数/未知工具/引用伪造、无 `episode_decide` 失败、无 stale/并发、无 `continue_after_partial`、无 `include_review=false`、无 `episode_outcome` 超 110k、无 `--stream`、无 `model_run=true`（`model_run=false` 仅 synthetic 路径）、无 owned-client/真实 OpenAI（离线要求）；无 Python↔Rust 同脚本的集成输出对照（e2e 是 Rust 内部一致性 + 差分覆盖 runtime/runner ScriptedBackend，两个 seam 之间仍有 N1 这类缝隙）。
- `AgentRunnerBackend` 是测试适配器：每次 `run_research` 新建 `MemoryStore` + 固定 `agent-run-N`（`integration-lib.rs:213-215`），与 Python 同一持久 Store / `store.create_run` uuid 不同；app WIP 的 `AppRunnerBackend` 已改用共享 `Mutex<Store>`（好），但 **不要** 把 integration 的 `AgentRunnerBackend` 直接当 app 适配器。建议把 `AppRunnerBackend` 的共享 Store + owned-client 分支纳入 app 测试，并给 e2e 增 2–3 个负向 case（至少 N1 的复盘未提交）。

### N8 [P3] `python_errno_error`/`py_repr` 残余
- `persist.rs:116-154` 仅映射 `NotFound/PermissionDenied/AlreadyExists` 及 raw 2/3/5/183；其它 Windows winerror（如 32 sharing violation、33 lock violation、267 not-a-dir）会得到 `[Errno <winerror>] <本地化文本>`，而 Python 经 `_winerror_to_errno` 映射（32/33→13 等）；未触发测试（权限/共享冲突路径）。`py_repr`（`json_ext.rs`）只转义 `<0x20`，不转义 `\x7f`/非打印 Unicode（Python `repr` 会），路径含这些字符时 OSError 文案不同。属低概率环境边界。

### N9 [P3] `RunRequest.on_progress` 取还约定脆弱
- `runner.rs:185,239` 用 `on_progress.take()` 放进请求，后端返回后再 `request.on_progress.take()` 还回；`RunnerBackend` 实现若取走回调未归还，后续轮/复盘轮丢失回调（Python 始终复用同一可调用对象）。integration 与 app WIP 均正确归还；建议在 trait 文档写明“必须原样放回”，或改为让后端获得 `Option<&mut dyn FnMut>` 重借用（不转移所有权），runner 就不需要取还。

### N10 [P3] 资源/安装态
- debug 打包布局实测通过（exe 旁资源优先于源码树）；**release 构建**（无 `debug_assertions` 时源码/cwd 候选被编掉）未构建实测：若资源缺失，`load_default_sources` 返回 "Episode evidence archive unavailable…"，`load_default_protocol` 返回 `FileNotFoundError` 且期望路径是 `<exe>/resources/qagent/knowledge/expert_protocol.json`（Python 报模块路径 `src/qagent/knowledge/expert_protocol.json`，文案路径不同）。app WIP 的 `run_episode_cli` 依赖 `load_default_protocol()`，安装包/资源布局必须有打包验证与测试。

## 已核对不变项

- 锁/状态机：`persist.rs` 的 `with_episode_lock` 本轮未改（diff 核对）；REVIEW-2 的跨进程 5 s `TimeoutError: Episode is busy`（py 5.00 s / rs 5.03 s）、持锁可 `observe`、释放后可推进结论仍适用。本轮复验：attempts 2499/2500/2501 与 stale-on-completed 顺序/状态文本与 Python 一致（`probe_lock_tail.py`）。
- 证据时点：`15:00:00+08:00`/`07:00:00Z` 可见，`15:00:00.000001+08:00`/`07:00:01Z`/date-only 不可见，7 来源一致；`_execute`/`_mark`/baseline 代码本轮未改；F1 边界 109999/110000/110001 通过。
- 导出：成功路径、相对/绝对 home、`FileExistsError`、目标目录 rename 类/前缀、撇号路径均实测一致（临时名差异固有）。

## 未覆盖

- 真实 AKShare/Tencent/`DataClientProvider`、真实 OpenAI/SSE、`--stream`、真实 SQLite 与 app WIP 编译/测试；app create/run golden 尚不存在（N5）。
- `os.replace` 状态文件失败注入（`_save` 仍 `qagent_paper::atomic_replace`）；50MB/2MB/32KB 磁盘满/截断；malformed-but-rehashed 状态 panic 面（`execution_dates[0]`/`index-1`/`index-61` 未改）；`py_eq` 超大整数；`Decimal` 极端指数与 5 标的反事实。
- 时间戳：2 个 111/119 形态表合计 230 形态，未穷举全 `fromisoformat` 语法（ordinal、`T100`、无分隔、`z` 分隔、`:5` 等 N4 已列）。
- 锁：仅前轮 2 进程 1 字节锁；3+ 竞态、Unix `flock`、锁文件为目录/硬链接未测；本轮未重跑跨进程锁（代码未变）。

## 建议补的 case

1. **N1**：integration e2e 负向：复盘轮仅文本（不提交 review）→ 断言 Rust 与 Python 同为 `partial`/`["结果与反事实复盘尚未完整保存。"]`；决策轮零步同理；差分可加 bridge 级 `render_run` failures 断言。
2. **N2/N3**：`timestamp_grammar_edges` 拒绝组补 12 种偏移长度 + 4 种分数秒空格小写 z 形态；N4 按“已知限制”记录或补收。
3. **N5**：`app-cases/episode-create-*`、`episode-run-*`（stdout/stderr/exit/DB run 行/state/export），录制与回放统一 step-id 处理；`episode_commands.rs` 断言；安装态资源测试。
4. **N6**：golden 归一化行尾。
5. `load_default_protocol` 缺资源/目录/release 布局；`python_errno_error` 共享冲突/非打印路径。

## 是否建议把 `episode create/run` 接入 app

**不建议按当前 HEAD/工作树状态接线完成。** 顺序建议：
1. 先修 **N1**（render_run failures 回传；这是 `episode run` 状态/退出码/`errors` 的语义错误，且 e2e/差分都未覆盖该缝隙）与 **N2/N3**（时间戳误收会让 write 出的 episode 证据时点/创建结果与 Python 分叉；至少修偏移长度与分数秒空格，N4 可列已知限制）。
2. app WIP（`AppRunnerBackend` 共享 Store、`create_episode_with_id`、fixture seam）方向正确，但必须完成 **N5**：补 app-case 录制与回放、统一 step-id 处理、生产/owned-client 与资源布局测试、更新过期注释；录制脚本的 uuid/datetime/source patch 需在 PORT-NOTES 明确其 fixture 语义边界（不能当作真实网络/时钟基线）。
3. `qagent-integration` 的 e2e 证明了真实 agent 循环 + bridge 的 happy path，可作为接线基础；但应把 app 适配器（而非 integration 的 `MemoryStore`/`agent-run-N`）与前述负向 case 纳入测试后，再宣布 `episode create/run` 接入。
4. `status/export/assess` 保持现状即可；`export` 失败路径在 G7 后已与 Python 一致（除已知临时名/罕见 winerror）。

## 复审留档（临时，`%TEMP%`，非仓库文件）

- 干净树：`%TEMP%\qa-head`（`git archive HEAD` 的 `rust/`+`src/`；golden 转 LF 后运行）。
- 探针：`%TEMP%\ep-probe`（path 指向 `qa-head/rust/qagent-episode`；`time/casefold/isspace/load_protocol/load_default_*/resource_path/projection/assess/render/validate/decide/observe/review/trajectory/export/search/analyze/attach/set_opportunity/bridge_record`）。
- 脚本：`probe_time2.py`（111 形态）、`probe_time3.py`（119 形态）、`probe_unicode2.py`（全码点 isspace/casefold）、`probe_boundaries.py`/`probe_remaining.py`/`probe_quote.py`/`probe_review3.py`（F1/F4/F6/F7/G7/G8/G9/G10/打包布局/create 时间戳）、`probe_cutoff_casefold.py`、`probe_qsplit.py`、`probe_bridge.py`、`probe_lock_tail.py`、`probe_review3.py`。
- N1 复现：`%TEMP%\make_probe_gap.py` → `%TEMP%\qa-head\rust\qagent-integration\tests\probe_gap.rs`（`cargo test --offline --test probe_gap -- --nocapture`）；Python 侧 `%TEMP%\probe_py_gap.py`（复用 `tests/test_episode_integration.py` 的 `LifecycleClient`/`fixture`/`response`，仅将复盘响应改为纯文本）。
