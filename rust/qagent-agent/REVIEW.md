# 独立复审：`qagent-agent` 与 `src/qagent/agent.py` 的等价性

日期：2026-12-20。复审对象：`rust/qagent-agent` 当前工作树（`src/*.rs` 修改时间 18:21–18:23，`agent-driver.exe` 构建于 18:24；复审期间未变）。方法：只读 `rust/DECISIONS.md`、`rust/MAP.md`、`PORT-NOTES.md`、`rust/qagent-agent/src`、`tests/differential.py`、`tests/golden/`、`tests/integration_test.rs`，以及原 `src/qagent/agent.py`、`planning.py`、`expert.py`、`memory.py`、`data.py`、`backtest.py`、`store.py`、`tests/test_agent.py`、`test_integration.py`、`tests/test_memory_*.py` 和 `rust/qagent-llm/PORT-NOTES.md`；用真实 Python 3.12.10（`PYTHONPATH=src`、`.venv\Scripts\python.exe`）+ 原 `FakeClient`/`FakeStore`/数据 fixture 生成 **133 个新场景**，与 Rust `agent-driver` 逐字节对照。仅新增本文件；未改源码/tests/fixtures/MAP/原 Python，未写 golden、未 commit/push。探针与原始输出在仓库外 `E:\Users\Desktop\qa\_review_agent_scratch`（`harness.py`、`probe1..6.py`、`rustprobe.rs`、`probe*_py.jsonl`/`probe*_rust.jsonl`）。

## 结论

**不建议按现状作为“等价完成”接线。** 基线可复现：45/45 golden 回放字节一致（独立复跑，非只读 PORT-NOTES）；新场景 133 个中 103 个一致、30 行差异，归并为 12 条发现。主要阻断不是另写录制能绕过的边角：

1. `validate` 的日期校验在 Unicode 数字上**直接 panic**（同步包装报 `RuntimeError: agent thread panicked`），Python 是普通工具失败并写入运行记录。
2. `get_historical_cases` 的 `as_of` 解析与 Python `datetime.fromisoformat` 不一致：Python 接受并返回案例的合法 ISO 写法（逗号小数、秒级时区偏移），Rust 报“案例截止时间无效”；另两种写法两边都失败但错误文本不同。
3. `run_backtest` 真实路径继承了 `qagent-backtest/REVIEW.md` 的 P0/P1（`initial_cash=1` 为合法 schema 值：Python 报 `Attempt to go in long direction infinitely`，Rust 成交并完成；8–20 个 symbol 的浮点归约/最小成交额/snapshot 也受影响）。agent 差分只用 dispatch override，未经过真实 provider/store。
4. 畸形工具调用（缺 `name` / `name` 非字符串）路径不同：Python 在 `model_tool_payload(name.startswith)` 处 `AttributeError` 提前结束、不出最终回答；Rust 把 name 变成 `""` 继续跑完并发布报告。
5. paper 模式接线未验证且已确认错误文本/空白语义差异；episode 是纯 hook，`make_context` 失败时报告选择与 Python 不同。

若业务急于把 `ask`/`chat` 接到 Rust，只能带**显式 known-diffs**（逐项经用户确认，ADR-002）并先修 P1；`run_backtest`、paper、episode 在修复/补 fixture 前不应接入生产默认。

## 可信范围（本轮实际验证）

- 基线：`agent-driver.exe rust/qagent-agent/tests/golden/scenarios.json` 与 `tests/golden/expected.jsonl` 45/45 字节一致（`baseline_rust.jsonl`）。未生成/改写仓库内 golden。
- 133 个新场景（`probe1` 58、`probe2` 24、`probe3` 5、`probe4` 7、`probe5` 33、`probe6` 6）覆盖：
  - 预算/缓存/取消（6/6 一致）：单轮 13 次 `run_backtest` 触发“实验预算耗尽”、失败实验仍计数且重复调用走失败缓存、25 次有效调用触发工具预算、第 12 轮直接给最终回答仍 `completed`、首轮 tool-call 后 `cancel_after_first_response`、首轮最终回答后取消仍完成。
  - 流式循环接缝（7/7 一致，Python 自定义 chunk stream 对照 driver 事件脚本）：带 reasoning/usage 回复、无 reasoning 回复、流式 tool call + 后续非流式回复、同 chunk 两个 tool call、流中超时、流中取消、长文本预览；driver 不记录 `stream_requests`，比较时去掉了 `requests` 字段。**这只是 loop 对 `AssistantMessage`/事件的消费路径**；真实 SSE 组装只在 `qagent-llm` 差分里，`agent-driver` 的 `ScriptedResponse::Stream` 直接注入事件、不校验 finish/预算/工具 ID。
  - 远程隔离（8/8 一致）：未标记父记录（`local_context` 为 `True`/`0`/`null` 三种）、缺失父、祖先链 recall + `get_run` 裁剪/越权/`review_plan` 越权、环路、未标记祖先停止、带 `working_memory` 的远端父记录、本地 35 条 `list_runs` 截断 30。
  - paper 初始化错误（4/4 一致）：无 `home` 的 FakeStore、合法/非法 session id 的空临时 home、paper+episode 同绑；与真实 `qagent_paper::status_session` 错误文本一致。**成功推进路径未测**。
  - `review_plan`（常规 8 项中 6 项一致）：缺失 run、无 `reference_prices`、`action_plans` 为 dict、归档 plan 缺 `action`、reference 缺 `quote_time`、真实报价核对；仅 `action_plans` 为 string/int 的错误类不同（见 F10）。
  - 报告/行动（20 项中 18 项一致）：五节漂移、重复标题、仅一个标题、未知前导小节、额外键、`reply` 混入章节键、前后空白 reply、来源标题含 `[]`/换行/URL 空格/大写 HTTP、无标题、`title=true`、`get_disclosures` 的 request 记录、review 来源；行动模式无方案（`momentum_selection`/`rebalance_plan`/`plan_review` 三个 intent）、`hold`/`data_blocked`/`expired`/未知 action、真实 rows/orders/estimated 字段、字符串权重、负权重、bool 权重、`plan_rebalance` 真实快照与 blocked。差异见 F10。
  - 记忆准备/压缩/最终化（12 项中 12 项一致，另 F9 与 F7 例外）：105 条 previous 截断、previous 混合非 dict、父 snapshot 无效、父链缺中间项、summary 含密钥脱敏、summary 超长/非字符串/`[]`/`content:null`、压缩失败回退、模型摘要、导出成功/失败（基线）。`finish_reason:null` 见 F9。
  - working state / pending（5/5 一致）：goal 1001 字符、数组 9 项/项 301 字符/非列表/未知键、清空字段、相同 `propose_memory` 两次命中缓存且 pending 重复追加一次、省略 category。
  - 专家工具：`get_trading_framework`、`get_historical_cases`（1 个常规 case）、`get_opportunity_framework` 全部 8 个章节与核心索引一致；`read_material` 授权/未授权（基线）。`as_of` 形状见 F2。
  - schema/参数/日期：bool/未知属性/24 次非法调用预算/空问题/超长问题/两模拟账户同绑（基线）；`null`/`[]`/超大整数/非法 JSON/NaN/Infinity 参数；Unicode 日期见 F1/F6。
- 环境限制：全部离线，无真实模型/网络/真实 SQLite；Python 侧是 FakeClient/FakeStore（或多带 `finish_reason`/stream 的最小扩展），不等于真实 OpenAI SDK 的宽松反序列化；`choices` 畸形等少数场景的差异受此影响（见 F10 标注）。未验证并发、超时线程与平台路径差异。

## 发现（按严重度）

### F1 [P1] 日期校验对 Unicode 数字 panic，运行丢失且不落库（`schema.rs:49-66`）

`validate_date` 先用 `\A(?:\d{4}-\d{2}-\d{2})\z` 做 `full_match`（Rust `\d` 默认 Unicode Nd，与 Python `re` 一样会把 `٠١` 等当数字），再用 **字节下标** `value[0..4]`/`[5..7]`/`[8..10]` 切片并在 `parse().unwrap_or(0)`。当 Unicode 数字占 2 字节时切片落在字符中间 → panic。原实现是 `date.fromisoformat(value)`，抛 `ValueError("Invalid isoformat string: ...")`，被工具内层 `except Exception` 记为工具失败。

复现（`probe1`，均经 `get_disclosures` 工具）：

- `start: "2024-٠١-01"`：Python `status="partial"`，report 含 `- get_disclosures: Invalid isoformat string: '2024-٠١-01'`；Rust driver 观察为 `error={"class":"RuntimeError","message":"agent thread panicked"}`。
- `end: "2024-01-0١"`、`start: "٢٠٢٤-01-01"`：同样 panic（前两处分别落在月/日字节中间，第三处 year 切片解析为 0 但 `[5..7]` 仍非边界）。

影响：工具参数由模型生成（`get_disclosures.start/end`、`run_backtest.start/end` 等合法 schema 字段），`date` 只要求 `YYYY-MM-DD`。同步 `run_research` 的 `std::thread::scope` 会把 panic 转成 `Err(RuntimeError)`：store 不会收到 `finish_run`（真实库留下 `running` 行），无 events/report/failures；`run_research_async` 直接 panic 穿出调用方。这违反 ADR-002“不把 Rust panic 当成原行为的错误”。

建议：`validate_date` 显式拒绝非 ASCII 数字（Python `fromisoformat` 只接受 ASCII）或按 `char_indices` 安全解析；失败统一 `ValueError("Invalid isoformat string: '<value>'")`；补 `date_unicode_month/day0/year` 三个 case。

### F2 [P1] `get_historical_cases` 的时间解析与 Python `fromisoformat` 不一致（`expert.rs:92-120, 599-612`）

Python `_time` 用 `datetime.fromisoformat(value.replace("Z","+00:00"))`；Rust 走 `qagent_data::time::PyDateTime::from_iso`。模型可自由传 `as_of`（`maxLength: 40` 字符串，无 format），因此差异直接改变工具成功/失败与错误文本：

| `as_of` | Python | Rust |
| --- | --- | --- |
| `2026-10-01T00:00:00,5Z`（ISO 逗号小数） | 成功返回案例（completed） | 工具失败 `案例截止时间无效`（partial） |
| `2026-10-01T00:00:00+00:00:00`（秒级偏移） | 成功返回案例（completed） | `案例截止时间无效` |
| `20261001`（基本日期格式） | `案例截止时间须含时区`（fromisoformat 接受后判无 tz） | `案例截止时间无效` |
| `2026-W40-4`（周日期） | `案例截止时间须含时区` | `案例截止时间无效` |

（`2026-10-01`、`...Z`、`+08:00`、空格分隔、小写 `t/z`、`T00:00`、`+0800`、`+08`、`.123456`、`.1Z`、负零偏移、`0000-01-01`、`9999-...` 两侧一致。）前两行是“Python 有证据、Rust 无证据”的实质差异；后两行是 ADR-002 的精确错误文本差异。paper 模式的 `_time` 标签差异见 F5。

建议：把 `PyDateTime::from_iso` 补齐到 Python 3.12 常用格式（至少逗号小数、`±HH:MM:SS`、基本/周日期），或在 `expert.rs` 用与 Python 等价的解析并保留其错误分类；补 `ge_asof_*` case。

### F3 [P1] 真实 `run_backtest` 工具路径继承 `qagent-backtest` 的 P0/P1，且在 agent 差分里从未触发（`dispatch.rs:719-756`）

`run_backtest` 的参数经 schema 验证后原样进入 `BacktestRequest`：`symbols` 允许 2..20（`tools.rs:63-71`），`initial_cash` 允许 `minimum:1` 且 `initial_cash()` 保留 JSON int 身份（`dispatch.rs:445-459`）→ `PyNumber::Int(1)`。对照 `rust/qagent-backtest/REVIEW.md`：

- F4：`initial_cash=1`（int）在 Python 触发 `ValueError("Attempt to go in long direction infinitely")`（store 下留 failed 实验）；Rust 目前正常完成并按小资金成交。这是 schema 合法的模型调用，不是内部 API 边角。
- F1（`min_size=1e-8` 未移植）、F3（≥8 个 symbol 的现金/资产归约 1 ulp）、F5（15–17 位浮点 tie 改变 `snapshot_id`）、F8（`parse_py_date` 周日期）在 2..20 symbol/大额价格/`attrs` 浮点等合法输入下同样可达。
- 另外 `BuildinDispatcher::live` 才注入 `backtest_provider`；默认 `repo_default` 下调用会得到新文本 `回测数据源未配置`（Python 会实际取数或抛数据层错误）。`AgentExperimentStore`（`store.rs:174-211`）只经 `NoStore` 单测和 backtest 自己的 `MemoryStore`，没有与真实 `store::Store` 的 agent 级联调；`record_experiment` 失败/成功行形状、`snapshot_id` 二次序列化（`canonical_compact` 排序）未验证。

建议：在 `qagent-backtest` 修复前不要把 `run_backtest` 作为生产默认；给 agent driver 增加可注入的 `BacktestProvider` fixture，加 `run_backtest` 真实 provider/store 的差分（含 `initial_cash=1`、8 symbol、失败实验、重叠 holdout）；或明确在 agent 层拒绝这些输入（但那是 known-diff，不是等价）。

### F4 [P2] 缺 `name`/非字符串 `name` 的工具调用：Python 提前中止并丢最终回答，Rust 继续并改变报告（`loop_.rs:1358, 1665`；`agent.py:869-916, 946, 325`）

Python 在工具失败后仍调用 `model_tool_payload(name, payload)`；`name` 为 `None`/`123` 时 `name.startswith("episode_")` 抛 `AttributeError`（该调用在内层 `try` 之外），异常被外层捕获 → `failures += ["None: 工具不在本轮白名单中", "AttributeError"]`，循环结束、无最终回答，`render_report` 因空 answer 记为结构失败；`status="partial"`，report 各节均为“未形成可验证结论。”。

Rust `name = tool.name.clone().unwrap_or_default()` → `""`：白名单失败但 `name.startswith` 可用，继续读取下一轮最终回答 → 报告保留模型五节，只有 `- : 工具不在本轮白名单中`；事件里 `name=""` 而非 `null`/`None`。

复现：`probe1/tool_missing_name`、`tool_name_int`、`probe2/tool_name_ctrl_missing`（缺 name 时 Python 前缀 `None:`，Rust 为空前缀）。缺 `id` 的场景（`tool_missing_id`）完全一致，问题集中在 name 的类型/缺失。PORT-NOTES #8 只写了“事件/前缀”差异，实际是控制流与最终报告不同。

建议：`AssistantMessage.tool_calls[i].name` 保留 `Option`，在 `model_tool_payload` 复刻 Python 的 `AttributeError`（或在解析阶段按原错误 abort），使失败列表、报告结构与事件一致；补三种 name 缺失 case。

### F5 [P2] paper 工具接线：`_time` 标签与 `strip` 语义不同（`dispatch.rs:585-590, 891`）

用 `rustprobe`（直接 `BuiltinDispatcher::dispatch` + `PaperContext`）对照 Python `agent.dispatch(..., paper_context=...)`，差异确认为：

- `get_historical_cases` paper 屏障：Python `_time(request["as_of"])` 用默认标签 `"时间"`，Rust 传 `"案例查询时间"`；`_time(boundary)` 同样 Python `"时间"` vs Rust `"案例截止时间"`。`as_of="bad"`：Python `ValueError: 时间无效`；Rust `案例查询时间无效`。无时区：`时间须含时区` vs `案例查询时间须含时区`。`paper_context["as_of"]="bad"`：Python `时间无效` vs Rust `案例截止时间无效`。合法日期/越界比较结果一致。
- `paper_step`：`decision_summary="\u001c"`（Python 视为空白）Python 先抛 `ValueError: 虚拟盘决策摘要不可为空`（在访问会话前）；Rust `.trim()` 非空，继续进入 `step_session`，本例得到 `Invalid paper session ID`。真正只有空白/控制符的摘要由模型生成概率低，但语义不一致。

paper 正常推进（`paper_observe`/`paper_step`、`render_paper_report`、`case_ids` 时间屏障、`paper_steps` 共享、审计上下文）本轮无成功 fixture，**仍未验证**；`paper_step` 还有若干仅代码审读的边角：`paper_context.steps` 缓存检查在 `home` 检查之后、非数组 `case_ids` 处理、`last_step` 非对象等。建议先修标签/空白，再给 driver 加 `PaperContext`/state 目录 fixture 后跑 paper 全流程差分。

### F6 [P2] 工具参数 JSON：`NaN`/`Infinity` 与畸形 JSON 的错误文本不同（`loop_.rs:1407`；`qagent-llm` pyjson）

Python `json.loads` 默认接受 `NaN`/`Infinity`，随后 `encoded({"name":..., "arguments":...})` 因 `allow_nan=False` 抛 `ValueError: Out of range float values are not JSON compliant: nan|inf`；Rust `pyjson::loads` 在解析阶段即失败：

- `get_quotes` 参数 `{"symbols": [NaN, "510500"]}`：Python report `- get_quotes: Out of range float values are not JSON compliant: nan`；Rust `- get_quotes: Expecting value: line 1 column 14 (char 13)`。
- `get_news` 参数 `{"days": Infinity}`：Python `...: inf`；Rust `Expecting value: line 1 column 10 (char 9)`。
- 非法 JSON `{"days": 1,`：Python `Expecting property name enclosed in double quotes: line 1 column 12 (char 11)`；Rust `Expecting value: line 1 column 11 (char 10)`。

这些文本进入工具错误 payload、`failures`、报告“未知项”、`tool` 事件与模型下一轮上下文，影响模型重试行为；ADR-002 要求精确。模型输出非严格 JSON 时 `NaN` 并非罕见。建议在 `pyjson` 的 loads 侧支持 Python 的 `NaN/Infinity/-Infinity` 常量（或在 agent 侧先按 Python 规则处理），并把 malformed JSON 的列/消息对齐 CPython；补 `args_nan`/`args_infinity`/`args_nan_literal_tool`/`args_bad_json`。`args_null`/`args_array`/`args_huge_int` 已一致。

### F7 [P2] `str.strip()` vs `str.trim()`：控制字符空白导致问题/回答/摘要在两侧走向不同（`loop_.rs:577-583`；`reports.rs:530-534, 550-559`；`dispatch.rs:891`）

Python `str.isspace()` 把 `\x1c-\x1f` 等 C0 分隔符算空白，Rust `char::is_whitespace` 不算。复现：

- `probe1/q_ctrl_1c`、`q_ctrl_1f`：question 仅为 `\u001c`/`\u001f`。Python 在 try 前抛 `ValueError("问题须为 1–12000 字符")`（未创建运行）；Rust `trim().is_empty()` 为 false，创建运行、调模型、返回 `completed`。
- `probe2/reply_ctrl_1c`、`reply_ws_then_ctrl`：回答为 `\u001c` 或 `  \u001c  `。Python 视为 `answer.strip()` 为空 → 结构失败、各节“未形成可验证结论。”；Rust 视为非空 reply 路径，**原样发布控制字符串作为 report**。
- `probe5/report_sections` 等正常空白一致；`paper_step` 摘要见 F5。

原语义统一是 Python strip。`qagent-memory::pyvalue::is_stripped_empty` 已实现 Python 空白集（`pyvalue.rs:176`），但 loop/reports/dispatch 未复用。建议所有对 `question`、`answer`、`reply`、`decision_summary`、`summary` 的 `.strip()`/`.lstrip()` 统一改用该 helper；补 `q_ctrl_1c/1f`、`reply_ctrl_1c`。

### F8 [P2] `add_sources`/快照处理对 payload 形状的假设不同（`reports.rs:118-146, 189-193`；`dispatch.rs:410-422, 636-649`）

1. `items` 为 dict/字符串时：Python `for item in items` 遍历键/字符，只给 dict 项加 citation，然后返回**原样 payload**；Rust 把遍历结果收集成 `new_items` 并回写 `items`，把 dict 变成键数组、字符串变成字符数组（`news_items_dict`：事件 `result.items` 从 `{...}` 变成 `["a"]`；`news_items_string`：`"abc"` → `["a","b","c"]`）。真实数据源返回 list，但 override/fixture 可触发；随后 `model_tool_payload` 看到数组还会继续压成 `data`。
2. `_snapshot`：Python 对五个数据工具统一 `pop("_snapshot")` 并 `save_snapshot`（`agent.py:255-261`）；Rust `get_quotes` 分支（`dispatch.rs:636-649`）未走 `take_snapshot`。`quotes_snapshot` 复现：Python 事件 `... items, snapshot_id` 且 `snapshots` 有记录；Rust 事件保留 `_snapshot`、无 snapshot、且模型上下文会收到完整 `_snapshot`（仅 `items/data` 被压缩，`_snapshot` 属于剩余键）。真实 `data.get_quotes` 不带 `_snapshot`，故当前生产路径不触发，但这是通用契约缺失；`get_news/screen_etfs/get_disclosures/get_research_reports` 已处理。
3. 数据工具返回非对象（如 list）：Python `payload.pop` 抛 `AttributeError` → 工具失败；Rust `take_snapshot` 对非对象直接 `Ok`，随后 `add_sources` 对非对象原样返回，工具“成功”并把 list 交给模型（`news_payload_list`：Python report 含 `get_news: TypeError`，Rust 无失败）。

建议：`take_snapshot` 移到按工具名匹配前、对五个工具统一执行；非 object 时按 Python 抛 `AttributeError("'list' object has no attribute 'pop'")`；`add_sources` 只在原 `items` 为 list 时重建数组，dict/str 保持原 payload（并保持不额外注册 citation）。补上述三个 case。

### F9 [P2] 压缩请求 `finish_reason: null`：Python 回退摘录，Rust 采用模型摘要（`loop_.rs:410-423`）

原 `getattr(choice, "finish_reason", "stop") != "stop"` 只对**属性缺失**给默认 `"stop"`；真实 SDK 的 `Choice` 总有该属性，JSON `"finish_reason": null` → `None` → 失败（回退 extractive，warning `摘要压缩失败（ValueError）`）。Rust 用 `Option<String>` 无法区分缺失与 null，`matches!(None | Some("stop"))` 两者都接受（PORT-NOTES #7 已列，但按生产 SDK 语义这是**真差异**，不是“更宽松可接受”）。

复现（`probe3`，Python 侧用保留 `finish_reason` 属性的最小 FakeClient 扩展）：输入同一 `{"summary":"模型给出的摘要"}` + `finish_reason:null`，Python `summary_method="extractive"`、warnings 含回退提示、下一轮上下文/报告与 Rust 不同；Rust `summary_method="model"`、无 warning。`<absent>`、`"stop"` 两边成功，`"length"`、`"tool_calls"` 两边失败（一致）。

建议：在 `qagent-llm` 的 `Choice`/`ResponseMessage` 用 `Option<Option<String>>` 或 `finish_reason_present + value` 区分缺失与 null；`compress_memory` 要求 `Some("stop")`；测试 seam 仍可表达“缺失”。补 `compress_finish_null/absent/length/tool_calls` case。

### F10 [P2/P3] 行动/复盘/响应畸形字段的格式化与错误类（`reports.rs:700-707, 892-903`；`dispatch.rs:371-408`；`loop_.rs:1343-1346`）

- `rows[].difference` 为 float（override/旧归档异常）：Python `f"{1000.0:+d}"` 抛 `ValueError("Unknown format code 'd' for object of type 'float'")`，在 `finally` 后、`finish_run` 前穿出 `run_research`（无落库）；Rust `format_signed_int` 走 `py_str` 输出 `+1000.0` 并正常完成（`action_plan_float_difference_override`）。真实 `build_plan` 的 difference 恒为 int。
- `plan["warnings"]` 为非空字符串：Python 逐字符迭代输出 `- a\n- b\n- c`；Rust 只接受数组，静默丢弃（`action_plan_warnings_string_override`）。
- `review_plan` 归档 `action_plans` 为 string/int：Python `plans[-1]` 得字符/抛 `TypeError` → `AttributeError`/`TypeError`；Rust 统一 `KeyError "'-1'"`（`review_plan_plans_string/int`；dict 与缺失键一致）。
- 最终 `message.content` 为非字符串 int：Python `answer.strip()` 在报告阶段抛 `AttributeError`（无 `finish_run`）；Rust 解析为空串 → `partial` 并有 `finish_run`（`answer_content_int`）。非字符串 `choices`/缺 `message` 也有错误类差异（`choices_string`、`choices_message_missing`：Python FakeClient 直索引给 TypeError/KeyError，Rust 给 AttributeError）；这两例受 FakeClient 与真实 SDK 差异影响，列为低置信度。
- 以上多为 override/畸形归档/畸形 provider 边界；真实路径字段类型稳定。但它们属于 ADR-002“错误原文/不 panic”的 typed 边界，接线前应决定是严格校验（在进入渲染前给一致 `ValueError`/`TypeError`）还是记录 known-diff。F10 的 float difference/ warnings string/ actions_plans 类型和 content int 可作为 typed 回归 case。

### F11 [P2 接线] episode hook 失败路径与上下文注入（`loop_.rs:641-650, 710-751, 1728-1731`；`agent.py:701-707, 752-754, 978-985`）

- `make_context` 返回 Err 时：Python 仍 `if episode_mode:` 调 `render_run(None, ...)`，`episode_runtime.render_run` 对 `None` 返回 `"# 交易机会研究\n\n未完成初始化。"`（已直接调用确认），并 `finish_run`；Rust 因 `episode_context=None` 落入普通研究/行动报告分支（`rustprobe`：返回 `status=partial`，report 为 `# 研究问题 ... - init fail ...`）。接线后 episode 初始化失败会产出不同报告/缺口记录。
- `model`/`model_run`：Python 在 `make_context` 之后设置 `episode_context["model"] = model`、`model_run = owned_client or type(client).__module__.startswith("openai")`；Rust 在 `make_context(...)` 时传入并从 `options.client.is_none() || client_is_openai` 计算，之后不再回写。bridge 若照搬 Python `make_context`（`model=None`）会丢字段；且默认 `client_is_openai=false`：生产若把 `OpenAiClient` 放 `RunOptions.client` 而忘记设该标志，`model_run` 变 false。PORT-NOTES 提到 `client_is_openai`，但未要求 bridge 回写 `model/model_run`。
- `episode_phase`：Python `episode_context["phase"]` 缺失抛 `KeyError`（不落库）；Rust `path_value` 给 `null`。`available_tools`/review 过滤、`record_tool`、`finalize_context`、`render_run` 其余顺序与 Python 对应；`episode_tools` 无错误通道（Python 在 try 前调用，异常会穿出）。

建议：修 `episode_context=None` 分支（调用 bridge 的 `render_run` 或直接返回原初始化失败文案），明确 bridge 需合并 `run_id/model/model_run`，补一个 Rust `EpisodeBridge` 双实现的失败/成功差分；在 `qagent-episode` 适配器落地前不要把 episode 视为已接线。

### F12 [P2/P3 接线与残余] 资产路径、默认 dispatcher、client 关闭、配置密钥脱敏、导出错误类

- `ExpertPaths::repo_default` 用编译期 `env!("CARGO_MANIFEST_DIR")`（`expert.rs:38-49`），默认 `BuiltinDispatcher::repo_default()` 同源。二进制换目录/打包后：`framework_core_at` 静默返回 `""`（业务方法核心从提示词消失），`get_trading_framework`/`get_historical_cases` 报 `FileNotFoundError`，`get_opportunity_framework` 非索引报 `OSError`（Python 为 `FileNotFoundError`，工具 detail 只取类名时不同，见 PORT-NOTES #6）。原 Python `FRAMEWORK_PATH` 也是仓库相对路径（wheel 只打包 `src/qagent`，docs 本就不进包），但 knowledge 随包；Rust 需要运行时可解析资产目录并打包两者，不能依赖构建机路径。
- `BuiltinDispatcher::repo_default()` 没有 data/backtest provider；直接 `run_research` 默认 options 调用 `get_news`/`plan_rebalance`/`run_backtest` 会得到原 Python 不存在的 `数据源未配置`/`回测数据源未配置`。接线必须显式传 `BuiltinDispatcher::live(Arc<DataClient>)`（或 agent 内默认构造）；`review_plan` 缺 archive 的路径此前可能先读 archive 再报数据错误，顺序需保持。
- `client.close()`：Python 在 `finally` 对 `owned_client` 调 `client.close()`，失败追加 `模型连接关闭失败；研究结果已保留。`（`agent.py:962-967`）；Rust 循环从不调用 `ModelClient::close`（仅 `testing` 实现）。当前 `OpenAiClient::close` 为 no-op，影响有限；若接入有资源清理语义的 client 或需要 close 失败告警则不一致。建议在 `run_research` 结束时补 `close` 及同样告警。
- 脱敏：`update_working_state`/`paper_observe`/`paper_step` 用 `Redactor::from_env()`（`dispatch.rs:777, 886, 904, 955`），而 loop 的 `final_redactor` 在仅配置 `QAGENT_CONFIG`（无 env `LLM_API_KEY`）时通过 `model_config` 的 `setdefault` 语义补充了配置密钥（`loop_.rs:933-944`）。Python 的 `clean` 读 `os.environ`，`model_config` 已 `setdefault`，因此 `update_working_state` 立即清洗配置密钥；Rust 的 dispatch 不认它。loop 后续大多会用 `final_redactor` 再清洗（context/报告/落库），但 `working` 中间态、paper 缓存步骤等仍可能保留原始配置密钥，且 `source.request` 本来就原样保留。需要用 `QAGENT_CONFIG` fixture 验证；当前 driver 固定 `model="fake"` 从不解析配置，无法覆盖。
- 导出失败告警：`qagent-memory` 把所有 IO 错误折成 `OSError`（`memory.rs:1080`），Rust 告警写 `（OSError）`；Python 真实文件错误是子类（如 `PermissionError`/`FileNotFoundError`），`type(exc).__name__` 会写子类名。`export_failure` 注入 `OSError` 的差分覆盖不到真实权限错误；接线后 home 不可写时文本可能不同。循环已按 `OSError`/ValueError 捕获，告警路径不会升级为异常。
- `on_progress` 抛异常（PORT-NOTES #9）：Python 会经 try/except/finally 中止并留下 partial/cancelled；Rust best-effort 忽略。UI 回调实现若可能抛错，行为不同。
- 知识库畸形数据（不可由当前 knowledge 文件触发，仅代码审读）：`sources_map` 缺 `source_records` 键时 Python 默认 `[]`、Rust 报 `来源记录数量无效`；`alternatives/counterevidence/risk_checks/invalidation` 缺键时 Python `[]`、Rust 报 `研究资料列表无效`；`get_trading_framework` 缺 `title/reference_url/research_date` 时 Python `KeyError`、Rust 写 `null`；`_url` 用 `url::Url::parse` 比 Python `urlsplit` 严格（如 URL 含空格、非法端口）；`framework_section` 的 `^## \d+\.` 边界与 Python 正则在“`## 99.x`（无空格）”“Unicode 数字”等下不同。建议后续用 ExpertPaths 注入的畸形 knowledge 单测补齐；当前离线 knowledge 下 8 个章节与已有案例均一致。

## 未覆盖 / 残余盲区

- **paper 成功路径**：无 paper session fixture，`paper_observe`/`paper_step`（execute/hold、重复调用、`case_ids` 时间屏障、失败推进）、`render_paper_report` 的数值门/引用/步骤共享均未对照；只测了 4 个初始化错误路径与直接 dispatch 两个错误文本。
- **episode 正常路径**：`qagent-agent` 只有 `EpisodeBridge` trait；`qagent-episode` 尚未提供适配器，`episode_tools` schema、review/decision 工具过滤、`record_tool`、`finalize_context`、`render_run`、`model_run` 均未与 Python `episode_runtime` 对照。
- **真实 `run_backtest`/实验 store/真实 SQLite**：agent 差分只用 override；`AgentExperimentStore` 与 `store::Store` 的 `record_experiment`/`save_snapshot` 行形状、失败实验回滚、holdout 重叠、`snapshot_id` 的二次排序序列化未验证；`get_run` 经工具返回的真实 SQLite 行也未在 agent 级对比（store crate 自身 246/246 不能覆盖 agent 适配层）。
- **LiveDataProvider / 数据真实 payload**：`LiveDataProvider`、`SharedData + MarketDataProvider` 只编译；数据工具用脚本 fixture。真实数据的 `_snapshot`、`items/data` 双键、缺失字段、错误类未在 agent 中跑过；`qagent-data` 自身复复审 P0/P1（`rust/qagent-data/REVIEW.md`）也会经 `get_news/get_quotes/...` 暴露。
- **流式真实 SSE**：只验证 loop 接缝（driver 手工事件），未用 `OpenAiClient`/真实 SSE 跑 agent；`agent-driver` 也不记录 `stream_requests`，流式请求体无法由该差分比较（由 `qagent-llm` 自己 114 例覆盖）。
- **materials**：只覆盖本地授权文件；远程 URL 抓取、PDF/HTML 边界、非字符串 `allowed_files`（Path）未在 agent 内验证。
- **typed 非 JSON 值**：`allowed_files` 含 `Path`、`parent_run_id`/`run_id`/question 非 str、store 返回自定义对象、非 list `memories` 等不在 `serde_json::Value` 边界内；`RunOptions` 预算覆盖仅 test seam（driver 只支持 model/tool/experiments，不支持 `max_context` 覆盖）。
- **并发/取消时序**：没有并发 store/client 竞争、真实超时线程、`run_research_async` 直接调用 panic 传播、取消后 `client.close`/导出顺序的测试；`cancel_after_first_response` 仅覆盖首个响应后置位。
- **超时/导出/回调异常**：`on_progress` 抛错、真实 `client.close` 失败、真实 home 权限错误、`export_failure` 之外的非 OSError/ValueError 导出异常未对照。
- **Unicode/平台**：未做全量 Unicode 空白/数字/大小写对照；`PyDateTime` 仅在 Linux/Windows 相同路径；未验证非 Windows 换行/路径。

## 建议补充的 case（均已在探针中构造，可按现有 scenario schema 落地）

1. `date_unicode_month` / `date_unicode_day0` / `date_unicode_year`（`get_disclosures`；并加一个 `run_backtest` 的 `start` 版本）：断言 Rust 不再 panic，错误文本与 Python `Invalid isoformat string` 一致（或至少为工具失败而非 `Err`）。
2. `ge_asof_comma_frac`、`ge_asof_offset_secs`、`ge_asof_basic`、`ge_asof_week`（`get_historical_cases`）：前两个断言与 Python 一样成功返回；后两个断言错误文本同为 `案例截止时间须含时区`。
3. `run_backtest_min_cash_int1`（store/no-store）、`run_symbols_8_20`、`run_attrs_float_tie`：agent 级真实 `BacktestProvider`+`store::Store`/FakeStore；在 `qagent-backtest` F1/F3/F4/F5 修复前保持失败/known-diff。
4. `tool_missing_name`、`tool_name_int`、`tool_name_ctrl_missing`（以及 `tool_missing_id` 作为已通过对照）：断言失败列表/报告结构/事件 name 类型与 Python 一致。
5. `paper_get_historical_cases_bad_as_of`、`paper_bad_boundary`、`paper_step_ctrl_summary`：直接 dispatch 级断言 `时间无效`/`时间须含时区`/`虚拟盘决策摘要不可为空`；再补 paper 成功全流程。
6. `args_nan`、`args_infinity`、`args_nan_literal_tool`、`args_bad_json`：断言错误文本对齐 Python（`Out of range float values are not JSON compliant: nan|inf` 与 CPython JSONDecodeError 文本）。
7. `q_ctrl_1c` / `q_ctrl_1f`、`reply_ctrl_1c`、`reply_ws_then_ctrl`：断言与 Python 相同的预检 `ValueError` / 结构失败（不发布控制字符）。
8. `news_items_dict`、`news_items_string`、`quotes_snapshot`、`news_payload_list`：断言 payload `items` 不被改写、`_snapshot` 在五个数据工具统一 pop+落 snapshot、非 dict payload 工具失败。
9. `compress_finish_null/absent/length/tool_calls`：在 differential 的 FakeClient 中保留 `finish_reason` 属性（或 driver 单设场景），断言 `null` 走 extractive 回退、缺失走默认 `stop`。
10. `action_plan_float_difference_override`、`action_plan_warnings_string_override`、`review_plan_plans_string/int`、`answer_content_int`、`action_plan_rows_orders_override`（正常对照）：明确 typed 校验或记录 known-diff。
11. `episode_make_context_failure`（bridge 返回 Err）、`episode_context_fields`（model/model_run/phase）：驱动 `EpisodeBridge` 双实现，断言 `未完成初始化` 报告与 `model_run` 来源。
12. `remote_chain`、`remote_cycle`、`remote_missing_parent`、`list_runs_local_many`、`state_*`、`propose_duplicate_cache`、`review_plan_no_reference` 等已一致场景建议纳入常驻回归（本轮已 103/133 一致）。

## 是否建议接线

- **不建议现在把 `qagent-agent` 接成生产默认。** 先修 F1（panic）、F2（`as_of` 解析）、F4（缺 name 控制流）、F5（paper 标签/空白）、F6（JSON 参数错误文本）、F7（strip 语义）、F9（finish_reason null）、F8/F10 的明确项；F3 依赖 `qagent-backtest` 的 P0/P1 修复，修复前 `run_backtest` 不应作为生产工具开放。修复后把上述 case 加入 `tests/differential.py` 并重新生成 golden（**再**写 golden，而非为通过去改录制），重跑 `cargo test`/`clippy`/`fmt` 与真实 SQLite 集成。
- 若业务急需 `ask`/`chat` 先跑起来：只能带**显式 known-diffs**（逐项用户确认）并建议限制：请求 dispatcher 必须为 `BuiltinDispatcher::live`（否则数据工具新错误文本）、暂不开放 `run_backtest`/paper/episode；同时明确 paper/episode 仅“未接线/未验证”。这不是“等价完成”。
- paper/episode 接线顺序：先补 `qagent-episode` 的 `EpisodeBridge` 适配器与 paper state fixture 的离线差分为主，再考虑 app；`ExpertPaths` 需要改成运行时资产解析并随发行包携带 `src/qagent/knowledge` 与 `docs/OPPORTUNITY_FRAMEWORK.md`。

## 复现

```powershell
cd E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022
# 基线：45/45（不写仓库文件）
rust\qagent-agent\target\debug\agent-driver.exe rust\qagent-agent\tests\golden\scenarios.json > E:\Users\Desktop\qa\_review_agent_scratch\baseline_rust.jsonl
# Python↔Rust 新探针（仅写 scratch；不会改写仓库 differential scenarios/golden）
$env:PYTHONPATH='src'
.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch\probe1.py probe1
.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch\probe2.py probe2
.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch\probe3.py
.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch\probe4.py
.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch\probe5.py probe5
.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch\probe6.py probe6
# 直接 dispatch/episode 探针（已编译）
E:\Users\Desktop\qa\_review_agent_scratch\rustprobe.exe
```

探针结果：`probe{1..6}_py.jsonl`（Python 观察）与 `probe*_rust.jsonl`（Rust 观察）；`harness.py` 复用 `tests/differential.py` 的 `run_python`/`normalize`/`diff_path`，未执行其 `main()`（避免写 `tests/scenarios.json`）。`probe3`、`probe4` 分别替换/扩展了 FakeClient（保留 `finish_reason`、模拟 chunk stream），其余场景与现有 differential 的 FakeClient/FakeStore 完全相同。`rustprobe.rs` 通过现有 `target/debug/deps` 的 `libqagent_agent` 直接编译，验证 paper dispatch 与 episode 失败路径，未改仓库源码。
