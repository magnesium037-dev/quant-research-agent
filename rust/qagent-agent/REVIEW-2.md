# 第二次独立复审：`rust/qagent-agent`（F1–F11 修复后）

复审日期：2026-12-20 21:38–22:45。对象：`rust/qagent-agent` 提交 `0a9a7e7`（2026-12-20 21:36:20，工作树无改动）。方法：只读 `SKILL.md`/`whole-app.md`、`REVIEW.md`、`REVIEW-FIXES.md`、`PORT-NOTES.md`、`src/*.rs`、`tests/*`、`tests/golden/`、原 `src/qagent/agent.py`/`expert.py`/`planning.py`/`episode_runtime.py`/`paper.py`/`cli.py`、`tests/test_agent.py`/`test_integration.py`/`test_expert_paper_e2e.py`，以及 `qagent-llm`/`qagent-paper`/`qagent-episode`/`qagent-backtest` 的 `REVIEW.md`；用真实 Python 3.12.10（`PYTHONPATH=src`、`.venv\Scripts\python.exe`）+ 原 `FakeClient`/`FakeStore`/`patch` 与 Rust `agent-driver.exe`/自建 `rprobe2.exe` 做新探针。仅新增本文件，未改源码/tests/fixtures/golden/MAP/原 Python，未 commit/push。探针与原始输出在仓库外 `E:\Users\Desktop\qa\_review_agent_scratch2`（`harness.py`、`probe_a/b/c.py`、`paper_probe.py`、`misc_probe.py`、`rprobe2.rs/.exe`、`*_py.jsonl`/`*_rust.jsonl`、`cargo_test.log`）。

## 结论

**F1–F11 的 11 项中，F1/F3/F5/F7/F8 已实质修复；F2/F4/F6/F9/F10/F11 为“观测到的原案例已修、同类输入仍有成组差异”；F12 未修，且本轮确认了其中多个可复现差异。**

**不建议把 `qagent-agent` 宣称为“等价完成”并直接作为唯一/生产默认路径。** 但现状要分清：`rust/app` 的 `ask` 与 `chat --plain` **已经**通过 `units/ask.rs`（`run_research` + `BuiltinDispatcher::live` + 真实 `Store`）接到 agent（`rust/MAP.md`/`HANDOFF.md` 称 11/11、fallback 0/11）；`paper run`、`episode create/run`、TUI、`doctor --online` 仍回退 Python。对“是否继续把 ask/chat --plain 当 app 默认”我的判断是：

- **可以继续**，但仅限：(a) 运行在仓库/源码树内（或先修 F12 的资产路径）；(b) 非流式模型调用（当前 app 即非流式；原 `cli.py` ask/chat 也是非流式）；(c) 接受下面 G1/G2/G6 作为已知差异，或在 `qagent-llm` 修完非数组 `tool_calls`/畸形 JSON 后重新验证。正常路径证据充分：76/76 golden、200 个新差分中 110 个一致、paper 11/11、真实 SQLite 集成 3/3。
- **不要**把 paper 模式、episode 模式、`run_backtest` 之外的未验证接线当默认：`paper run`/`episode create/run` 继续保持 Python 回退；`EpisodeBridge` 尚无真实 `qagent-episode` 适配器接入 `run_research`（`qagent-episode` REVIEW F1–F10 仍开放）；`paper create` 依赖的 `qagent-paper` REVIEW R2/R4/R7 仍开放。
- **lift/打包前必须修 F12**：`ExpertPaths::repo_default` 是编译期绝对路径，二进制里嵌着本机仓库路径；换机/换目录后知识库与框架工具会失败（见 G5）。

## 可信范围（本轮独立复现）

- **基线双向**：重建 `agent-driver` 后，Rust 对 `tests/golden/expected.jsonl` **76/76 字节一致**（`baseline_rust.jsonl`）；用 `run_python` 独立重跑 `tests/golden/scenarios.json` 全部 76 例，对 `expected.jsonl` **0 mismatch**（`golden_recheck_bad.json` 为空）。所以本轮不是只读 PORT-NOTES，录制未被改写且当前 golden 与 Python 一致。未写仓库内 `tests/scenarios.json`/golden。
- **cargo**：`cargo test --offline`（22:23 启动，日志仅重编 `qagent-agent`、使用 21:51 的依赖 rlib）**32 lib + 1 golden（107.8s）+ 3 integration 全过**；`rustfmt --check` 对 `qagent-agent/src`+`tests` 全部 `.rs` 通过。`cargo fmt/clippy` 在 22:40 左右重试时失败，原因见下“环境/并发”。
- **新探针**：200 个 agent 级差分场景（`probe_a` 61、`probe_b` 65、`probe_c` 74）→ **110 一致、90 行差异**；paper 私有探针 12 次运行（11 一致 + 1 缺键差异）；`rprobe2` 自定义探针 8 项（episode fail/null/missing_phase、progress panic、3 个资产/知识库、framework 边界）。差异按根因归并见 G1–G9。
- **环境/并发（重要）**：复审期间其他 agent 并发修改了 `qagent-llm`（22:22–22:35，`endpoint.rs`/`wire.rs`/`pyjson.rs` 等；22:40 时该 crate 工作树不能编译）、`qagent-episode`、`trajectory`、`app-cases`。本报告所有 Rust 结论基于 **21:51 构建的 driver/rlib**（`qagent-agent` 提交 `0a9a7e7` + 当时依赖快照）。与 `qagent-llm` P1-3/P1-5 重叠的发现（G1/G6 及 F9 残）在那些修改落盘后**必须重测**；`cargo fmt/clippy` 的失败来自 `qagent-llm` 半成品，不是 `qagent-agent`。
- **联网事故（披露）**：`probe_b` 的 `args_duplicate_key`（`{"days": 1, "days": 2}`）原本未配 data fixture，Python 侧真实调用了 `qagent.data.get_news`（AKShare HTTP，返回了 2026-12-20 的东方财富快讯），违背“不联网”要求；该例已排除并用 `args_duplicate_key_fixture`（配 fixture，一致）重跑。其余探针均为离线 FakeClient/FakeStore/合成 fixture/合成 paper 行情；Rust 侧无联网。
- **未独立验证**：真实 OpenAI/DeepSeek 网关与真实 SSE（`agent-driver` 只注入脚本事件；`streamed_message` 由 `qagent-llm` 114 例覆盖，本轮未跑流式）；真实 `qagent-data` 联网取数；真实 `qagent-paper` 生产数据源；真实 `qagent-episode` 适配器；并发/超时线程；非 Windows 路径。

## F1–F11 逐项核验

| 项 | 结论 | 本轮证据 |
| --- | --- | --- |
| F1 日期 Unicode panic | **已修** | 3 个 golden 例一致；新增 6 例一致：`get_disclosures` 的 `２０２４-01-01`、`2024-01-0１`、`२०२४-01-01`、`2024-01-0١`，`run_backtest` 的 `start=2024-٠١-01` / `end=2024-02-0١`（均 Python 工具失败 `Invalid isoformat string`，Rust 不再 panic）。`schema.rs:49-74`。 |
| F2 `as_of` 解析 | **部分修复** | 新增 40 形态中 26 一致（含逗号小数、秒级偏移、basic/week 日期）；**14 形态仍不一致**（G2）。`expert.rs:112-335`。 |
| F3 真实 `run_backtest` | **已修（限 Rust 集成）** | `integration_test.rs::real_run_backtest_tool_uses_provider_store_and_experiment_rows` 通过：真实 `BacktestProvider`+`store::Store`，事件保留 `details`、模型 payload 去 `details`、报告含 summary、experiment 行 `completed`/`snapshot_id`/`holdout_previously_viewed`；`initial_cash=1` → `run_backtest:` 失败、`partial`、`failed` 行。**无 Python↔Rust agent 级真实 provider 差分**；8–20 symbol/快照 tie/重叠 holdout 仍依赖 `qagent-backtest`（其 REVIEW 列 F1–F9；MAP 称 F1–F8 已修、121/121，本轮未复跑）。 |
| F4 畸形工具名 | **原案例已修，同类仍有差异** | `tool_missing_name`/`tool_name_int`/`tool_name_null`/`tool_missing_id` 一致；新增 `name=true/1.5/""/"episode_observe"`、`get_trading_framework` 坏参数、`arguments` 为 int/bool/null/缺失 均一致。但非数组 `tool_calls`、数组项非对象、`function` 缺失/null/int、`id` 非字符串、`name` 为 list/dict、`arguments` 为 JSON 数组仍不同（G1）。 |
| F5 paper 标签/空白 | **已修；成功路径本轮已补证** | `paper_bad_as_of_barrier`（`bad`→`时间无效`）、`paper_bad_summary_ctrl`（`\u001c`→`虚拟盘决策摘要不可为空`）端到端一致；paper 11/11 场景一致（见下）。 |
| F6 JSON 参数 | **部分修复** | `NaN`/`Infinity`/`-Infinity`/裸 `NaN`、尾逗号（含空格/换行/tab/嵌套/重复键）均一致；**6 类畸形 JSON 文本仍不同**（G6，根因 `qagent-llm` P1-3）。 |
| F7 `strip` 控制空白 | **已修（agent 层）；expert 层残** | 4 个 golden 例一致；新增 `## \u001c证据`、`#\u001f研究`、仅控制符前导标题、`summary="\u001c"/"\u001d"` 压缩均一致。`expert.rs` 的 framework `trim()` 不等价见 G5。 |
| F8 `add_sources`/`_snapshot` | **已修** | 4 个 golden 例一致；新增 16 例全部一致：`items` 为 dict/string/None/int/bool、`items`+`data` 并存、五个数据工具（含 `get_disclosures`/`get_research_reports`）的 `_snapshot`、`_snapshot` 为 `0`/`false`/`null`/`list`、`get_quotes` 非对象 payload（str/null/int/bool）。 |
| F9 `finish_reason: null` | **原案例已修，压缩残** | 4 个 golden 例一致（缺失=stop、null/length/tool_calls 回退）。**非数组 truthy `tool_calls`**（`{}`/`"abc"`/`5`/`true`，含 `finish_reason` 缺失/存在）时 Python 回退 extractive，Rust 采用模型摘要（`summary_method: model`、无 warning、messages/事件不同）——5 例差异（G1/根因 wire.rs）；`usage: {}` 时 Rust 不发 `tokens` 事件（G1）。 |
| F10 畸形字段 | **原 5 例已修；同类成组残留** | 原 `difference=1000.0`、`warnings="abc"`、`review plans=string/int`、`answer=123` 一致；新增 archive `action_plans=[1]/[None]/["x"]/{"a":1}/[]` 5 例一致。仍有 30+ 例差异（G3），如 `difference=true`（Python `+1`，Rust 抛 `ValueError`）、`warnings=[1]`、`reference_price` 类型、`rows/orders/target_weights` 非 list、`action` 为 list/dict、`quote_source=5`、`estimated_*`、`review.note/warnings/data`、非 dict `propose_memory`/`review_plan`、`plan_rebalance` 非对象出现顺序、`data_blocked.reason=None`。 |
| F11 episode 失败/成功 | **失败路径已修；成功/畸形桥仍有缺口** | 用真实 `episode_runtime` patch `make_context` 抛 `ValueError("初始化失败")` vs `rprobe2` bridge 返回 `Err`：`result`/`finished`/`finish_calls`/`progress`/`requests` 全部相等，报告 `# 交易机会研究\n\n未完成初始化。`。但：`make_context` 返回 `Ok(Null)` 时 Python 仍 `result partial + finish_run`，Rust 返回 `Err(KeyError "'steps'")` 且不落库；缺 `phase` 时 Python `KeyError "'home'"` vs Rust `KeyError "'phase'"`；成功路径只有 `FakeEpisode` 单测，`qagent-episode::bridge` 值适配器未接进 `qagent-agent`/app（`episode create/run` 仍回退 Python）。 |

## 新发现（按严重度）

### G1 [P1/P2，根因 `qagent-llm` P1-5/P2-2] 畸形模型响应：非数组 `tool_calls` 等改变 agent 状态与工具账本

`qagent-llm::wire::parse_message`（`wire.rs:540-552`）把非数组 `tool_calls` 当空数组、`parse_tool_call` 丢弃非字符串 `id/name/arguments`；`qagent-agent` 只在非流式分支从 `ChatResponse.raw` 取回 `name`，`id/arguments/reasoning_content` 仍用 typed 值。agent 级新差分（`probe_b`，32 行差异中的主体）：

- **主循环非数组 truthy `tool_calls`**（`{"a":1}`/`"abc"`/`5`/`true`，`content:"回答：你好"`）：Python `partial`、`failures=[AttributeError/TypeError]`、结构失败报告、`model_calls=1, tool_calls=0`；Rust **`completed`**、直接发布 `回答：你好`、写入 working memory。`tool_calls: null/[]/{}`（falsy/空）两边都当无工具调用。
- **`tool_calls` 数组项非对象**（`[1]`/`["x"]`）：Python 在 assistant 回传构造时 `AttributeError`，无 `tool` 事件；Rust 产生 `tool` 事件（`name:null`）、`TypeError`、仍 `partial` 结构失败。
- **`function` 缺失/null/int**：Python 差分 `FakeClient` 在响应构造阶段 `KeyError`/`AttributeError`（真实 SDK 在 assistant 回传时 `AttributeError`，见 `qagent-llm` REVIEW P2-2）；Rust 发 `tool` 事件后以 `TypeError` 中止（报告 `- TypeError` vs Python `- KeyError`/`- AttributeError`）。
- **`id` 非字符串**（`5`/`true`/`["call-0"]`）：Rust 的 `events[0].payload.call_id`、assistant `tool_calls[].id`、tool 消息 `tool_call_id` 全为 `null`；Python 保留 `5`/`true`/`["call-0"]`。
- **`name` 为 list/dict**（如 `["get_news"]`/`{"a":1}`）：Python 白名单 `name not in {…}` 抛 `TypeError: unhashable type`，失败列表 `- ['get_news']: TypeError` + `AttributeError`；Rust 把 `name.as_str()` 取不到→`""`，失败为 `- ['get_news']: 工具不在本轮白名单中`（随后同样 `AttributeError`）。布尔/浮点/空串/`episode_*` 名称一致。
- **`arguments` 为 JSON 数组**（`[{"days":1}]` 或 `[1]`）：Python `list[:16000]` 可切片，进入内层 `json.loads` 后 `TypeError`，**继续下一轮并发布最终回答**；Rust `arguments=None` 走“缺 arguments”分支，**直接中止**、无最终回答（报告结构失败）。int/bool/null/缺失四类两边都中止，一致。
- **非字符串 `reasoning_content`**（`5`/`true`/`["r"]` + 工具调用）：Python `emit("reasoning", raw)` 且 assistant 回传保留 `reasoning_content`；Rust 丢弃（发默认 `本轮接口未返回推理内容。`，assistant 消息无该键，`requests[1].messages[2]` 少键、字符数少 ~24）。空串、`content` 为 int/false/0 一致。
- **`usage: {}`**：Python FakeClient/真实 SDK 的 `usage` 对象为真值，会 `emit("tokens", {})`；Rust `usage_dump` 得 `Some({})` 后被 `truthy` 过滤，不发事件（`progress` 4 vs 3）。`usage: 5/"abc"` 在差分 FakeClient 下 Python 成功发 tokens、Rust `AttributeError`（真实 SDK 同样会 `.model_dump` 失败，属低置信边界）。
- **畸形 `choices` 低置信边界**（FakeClient 直索引 vs `qagent-llm::first_choice`）：`choices={"0":…}` → Python `KeyError` / Rust `AttributeError`；`"abc"` → Python `TypeError` / Rust `AttributeError`；`[{}]` → Python `KeyError` / Rust `AttributeError`；body 为 `5` → Python `TypeError` / Rust `AttributeError`；`{"a":…}`/`5`/`[]`/`null`/`"abc"` body 的其余组合一致。真实 SDK 反射行为见 `qagent-llm` REVIEW P1-5，接线前应与该 crate 一起重测。

**影响**：非数组 `tool_calls` 一项会改变“完成 vs 部分失败”、是否发布回答、是否写 working memory，是 qagent-llm REVIEW 已列的 P1-5 在 agent 层的实际表现；`id` 非字符串会破坏事件/审计与工具消息关联。**建议**：在 `qagent-llm::wire` 修正前，agent 层不要依赖 typed 空数组作为“无工具调用”；至少让 `run_research` 对 truthy 非数组 `tool_calls` 走与 Python 相同的失败路径；`id/name/arguments/reasoning_content` 保留原始 JSON 或显式拒收；随后补入差分/golden。

### G2 [P2，F2 残] `_time` 仍有 14 种 `as_of` 形态不一致

`probe_a` 的 40 形态（`get_historical_cases.as_of`，limit=1）；14 个差异：

| `as_of` | Python | Rust |
| --- | --- | --- |
| `2026-10-01Z`、`2026-10-01+08:00` | `案例截止时间须含时区`（fromisoformat 接受为 naive 日期） | `案例截止时间无效` |
| `2026-10-01T00:00:00+8:00`、`2026-10-01T00:00:00+08:0` | 无效 | **成功返回案例**（`parse_offset` 允许 1 位时/分） |
| `+08:00:00.5`、`+08:00:00.123`、`+08:00:60`、`+08:00:99`、`+08:60`、`+0860` | 成功（偏移秒可 >59、可带小数；`+08:60`=+09:00） | 无效（`parse_offset` 要求分/秒 ≤59 且无小数） |
| `2026-10-01T00:00:00 +08:00`、`2026-W40-4T00:00:00 +08:00` | 成功（时间与偏移间允许空格） | 无效（`clock_text` 带尾空格） |
| `9999-12-31T23:59:59-01:00` | 工具失败 `OverflowError`（`_time` 的 `astimezone` 溢出，经内层 catch 记 `OverflowError`） | 成功（年 10000 被 `PyDateTime` 表示，返回案例） |
| `0001-01-01T00:00:00+01:00` | 工具失败 `OverflowError` | 不报错，截断前无案例，`status` 与 Python 不同 |

（其余 26 形态一致：`2026-10-01T`、小写 `t`/`z`、`.`/`,` 空小数、`+080`、`+24:00`、`+23:59`、`+00:00:00`、7/9 位小数、`T00:00Z`/`T0000Z`/`T000000Z`、`T24:00`/`T25:00`、`20261001T000000Z/+0800`、basic/week 带时区等。）`_time` 在 paper 模式同样使用，`as_of` 自由字符串由模型生成；空格偏移、`+8:00`、`+08:00:60` 都可能被模型写出。`OverflowError` 也说明 `parse_time` 未模拟 `astimezone` 溢出。**建议**：补齐 `fromisoformat` 偏移规则（Python 用 `timezone(timedelta(...))`，分/秒可越 59，但总偏移 <24h；允许空格和偏移秒小数），对 UTC 转换溢出抛 `OverflowError`；把上述形态加入 `ge_asof_*`。

### G3 [P2/P3，F10 残] 行动/复盘/归档畸形字段仍有成组差异

`probe_c` 74 例中 37 行差异，除已修复项外：

- **`rows[].difference` 为 bool**：Python `f"{True:+d}"`→`+1`、`False`→`+0`（bool 继承 `int.__format__`）；Rust `format_signed_int` 对 `Value::Bool` 抛 `ValueError("Unknown format code 'd' for object of type 'bool'")` → 顶层错误，无结果。`probe_c:plan_diff_bool_true/false`。
- **`warnings` 列表含非字符串**（`[1]`/`[None]`/`[[1]]`/`[True]`，plan 或 review）：Python `"- " + w` 抛 `TypeError: can only concatenate str (not "int"/"NoneType") to str`（渲染在 try 外，无 `finish_run`）；Rust `warning_lines` 统一 `format!("- {}", py_str(item))` 成功渲染 `- 1`/`- None`/`- [1]`/`- True`。`warnings` 为 string/dict 已一致。
- **`rows/orders` 非 list**（`rows={"a":1}`/`"ab"`、`orders={"a":1}`/`"ab"`/`null`）：Python 迭代 dict 键/字符后 `r['symbol']`/`o["depends_on_sales"]` `TypeError`；Rust `if let Some(rows)=rows.as_array()` 静默跳过，正常渲染。
- **`target_weights` 非 dict**（`[1]`/`"x"`）：Python `.items()` `AttributeError`；Rust `as_object()` 不匹配→跳过权重表，仍渲染现金行。
- **`action` 为 list/dict**：Python `labels.get(action, action)` 抛 `TypeError: unhashable type`；Rust `py_str` 后渲染 `## 建议：[1]`/`{'a': 1}`。
- **`rows[].reference_price` 类型**：`"10.5"` → Python `ValueError("Unknown format code 'f' for object of type 'str'")`；`null` → `TypeError`；`true` → Python `1.000`。Rust 一律 `.as_f64().unwrap_or(NaN)`→`NaN`（且不报错）。
- **`quote_source` 非字符串真值**（`5`）：Python `5` → `实价来源：5`；Rust 仅接受非空字符串，输出 `未提供`。
- **`estimated_cash_after`/`fee_bps` 类型**：`"100"`/`fee_bps="5"` Python `ValueError(... 'str')` vs Rust `TypeError`；`estimated_cash_after=true` Python `1.00` vs Rust `TypeError`；`fee_bps=true` Python `1bp` vs Rust `TypeError`；`fee_bps` 字符串的 Rust 错误还硬编码 `NoneType.__format__`。
- **review 字段**：`note` 为 int/list → Python `TypeError: can only concatenate str`；Rust `py_str` 渲染。`warnings` 列表含非串同上。`data[].reference_price`/`price_change` 为 str/bool → Python `ValueError`/`1.000`；Rust 均 `NaN`（`as_f64` 失败回落）。`review_plan` 返回非 dict（`[1]`）→ Python `TypeError: list indices must be integers`；Rust `KeyError: 'note'`。
- **`propose_memory` 返回非 dict**（`"abc"`/`null`/`[1]`，仅 override）：Python `_append_pending_memories` 的 `memory.get`→`AttributeError`；Rust `KeyError "'text'"`。
- **`plan_rebalance` 返回非 dict 且 `action_plans` 为空**：Python `any(...)` 对空列表短路→**先 append 非 dict payload**，再 `payload.get("status")` `AttributeError` 被内层 catch，随后 `render_plan([1])` 在 try 外 `TypeError: list indices must be integers`（无 `finish_run`）；Rust 在 append 前 `as_object()` 拒绝→`partial` 且 `action_plans=[]`、报告“本轮未形成行动方案”。
- **`data_blocked` 的 `reason=None`**：Python `failures.append(payload["reason"])` 追加 `None`，渲染 `"- " + item` 时 `TypeError`；Rust `py_str(reason)` 得 `"None"`，正常渲染 `- None`。
- 一致的控制例：`difference=400`/`1000.0`、`reference_price` 正常数值、`warnings` 为 `"abc"`/dict/`null`、`action=1.5`、`target_weights` 含 bool、`estimated_*` 正常、`fee_bps` 缺失/`estimated_fees` 缺失、`review.warnings` 缺失/`null`、archive 5 类。

这些多数是 override/旧归档/畸形 provider 边界（真实 `qagent-planning` 输出类型稳定）；但 **bool `difference`、bool 权重/参考价、`quote_source` 非字符串** 在旧归档或注入数据上可达，且错误类/是否发布差异明显。**建议**：按 Python 语义显式分流（bool 视作 int 格式化；非字符串 warnings 项抛 `TypeError`；`as_f64` 失败不要回落 `NaN`，按类型抛 `ValueError`/`TypeError`；先做 `.get`/迭代类型检查再决定是否 append）；或统一在进入渲染前做 typed 校验并记录 known-diff。

### G4 [P2，F12 残 + paper 成功路径] `get_historical_cases` 拒绝缺少可选列表键的合法案例

原 `expert.py` 对 `alternatives/counterevidence/risk_checks/invalidation` 缺键用 `.get(key, [])`，`source_records` 缺键用 `[]`；Rust `expert.rs:391-403,560-599` 要求字段存在且为 list。项目自带 `tests/test_expert_paper_e2e.py` 的合成案例恰好没有 `alternatives`/`risk_checks`：

- 复现（`paper_probe.py`，知识库只放该合成案例）：model 依次 `paper_observe` → `get_trading_framework` → `get_historical_cases({"query":"","limit":1})` → `paper_step(execute, case_ids:["TEST-CASE"])`。
  - Python：`get_historical_cases` 返回 `items[0].id=TEST-CASE`（`alternatives/risk_checks` 为 `[]`），`paper_step` 推进 1 步，`status=completed`，`paper_steps=1`，状态 `completed_steps=1`。
  - Rust：`get_historical_cases` 工具失败 `研究资料列表无效`；随后 `paper_step` 失败 `只可引用本轮按时间屏障检索到的案例 ID`；`status=partial`、`paper_steps=0`、`completed_steps=0`。
- 补上 `alternatives: []`/`risk_checks: []` 后，同一场景 11/11 paper 场景全部一致（含 execute、hold、同轮重复 `paper_step`、同参数缓存、无 step 的数值 prose、执行后数值 prose 门、case_ids 越界/未检索、坏摘要、未来 `as_of`/坏 `as_of` 屏障）。
- 另测 `source_records` 缺键：Python `ValueError: 案例引用了未登记来源`（detail 原文）vs Rust `ValueError: 来源记录数量无效`。

**影响**：当前离线 `src/qagent/knowledge` 每个案例都有这些键，故 76 golden 不触发；但项目自己的 paper E2E fixture/旧知识库/外部知识包会触发，使 paper 模式无法取案例、无法推进。**建议**：缺键按 Python 默认 `[]`/`{}`；无需报错时不要收紧；补“缺可选键”差分 case。

### G5 [P1（lift/部署）/P2（当前）] F12 资产路径、framework 边界与知识库错误

- **编译期绝对路径**：`expert.rs:38-49` `env!("CARGO_MANIFEST_DIR")`；`agent-driver.exe` 字节中可直接检出 `E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022\rust\qagent-agent`（2 处完整路径 + 86 处仓库名片段）。`framework_core_at` 读不到文档时静默返回 `""`（Python 也返回 `""`），但 `get_opportunity_framework`/`get_trading_framework`/`get_historical_cases` 会失败。换目录/安装包/另一台机器后，`ask` 的商业方法核心会静默缺失、三个研究工具失败。Python 的 `KNOWLEDGE` 随包 `Path(__file__).with_name("knowledge")`，只有 `docs/OPPORTUNITY_FRAMEWORK.md` 是仓库相对；Rust 连 knowledge 也绑到构建机路径。
- **缺 framework 文件**：`agent.framework_section("需求")` → Python `FileNotFoundError: [Errno 2] …`；Rust `framework_section_at` → `OSError: "…": 系统找不到指定的文件。 (os error 2)`。工具层 `detail` 只显示 `FileNotFoundError` vs `OSError`（类不同）。`framework_core` 两边 `""`。
- **protocol 缺 `title`**：Python `KeyError: 'title'`（`get_trading_framework` 工具失败，`detail=KeyError`）；Rust 成功返回 `items[0].title=null`（还补 `url/published_at/research_date` 缺失为 null）。另缺 `reference_url/research_date` 同理。
- **framework `trim()`/标题边界**（`expert.rs:424-497`）：用 `\x1c` 包住 core 时 Python `.strip()` 得 `CORE`，Rust `.trim()` 保留 `\x1c\nCORE\n\x1c`；section 1 后接 `## 2.使用者`（点后无空格）时 Python 在 `## 2.` 处截止，Rust 要求 `". "` 而把 `## 2.使用者…` 并入 `## 1. 需求` 内容；`## ９９.`（Unicode 数字）方向相反（Python 截止，Rust 不认）。
- **`client.close()`**：`qagent-agent/src` 中仅 `testing.rs:262` 实现 `close`，无任何 `.close(` 调用；`OpenAiClient::close` 为 no-op 且 `ModelClient::close` 无错误通道。Python 对 owned client（`client is None`）在 finally 调 `close()`，失败会追加 `模型连接关闭失败；研究结果已保留。` 并继续落库；Rust 不可达。
- **`on_progress` 抛错**：Python 回调抛 `ValueError("progress boom")` → `result partial`、报告含 `- progress boom`、`finish_run` 1 次；Rust 闭包 panic → sync 包装返回 `Err(RuntimeError "agent thread panicked")`，`finished=null`、无落库（`Emitter::emit` 忽略 `clean` 错误，回调无错误通道）。
- **配置密钥脱敏（环境 `LLM_API_KEY=""` + `QAGENT_CONFIG` 有 `apiKey`）**：Python `model_config` 用 `os.environ.setdefault`，空串已存在→不写；`clean` 不脱敏配置 key，`update_working_state` 状态/事件/报告与 `propose_memory` 文本保留明文 `cfg-secret-key-123456`；Rust 的 `final_redactor` 用 `env.is_empty()` 判定并纳入配置 key → 全部 `[REDACTED]`（方向与 F12“漏脱敏”相反）。`LLM_API_KEY` 未设置时两边都脱敏（一致）。`dispatch` 的 `Redactor::from_env()` 与 loop `final_redactor` 不一致在本轮“env 未设 + config key”场景未观察到输出差异（最终 `clean` 兜住）；paper 缓存/working 中间态风险仍需 `QAGENT_CONFIG` + paper 场景验证。

**建议**：`ExpertPaths` 改为运行时可解析（`QAGENT_HOME`/exe 相对/显式环境变量）并随包携带 framework+knowledge；`read_json` 缺键按 Python 默认；framework 用 Python strip/正则边界（或至少 `## \d+\.` ASCII/Unicode 规则一致）；loop 补 `close`（owned client）与失败告警，或明确记录 known-diff；`on_progress` 若要对齐 Python 异常需改为 `Result` 回调或文档化“panic 不保证落库”；脱敏统一用 `ModelConfig::redactor()` 并处理“空 env”语义（Python 不脱敏 vs Rust 脱敏，需产品决策/known-diff）。

### G6 [P2，F6 残 / 根因 `qagent-llm` P1-3] 畸形 JSON 工具参数的剩余文本差异

`probe_b` 的 17 个 JSON 输入中 6 个仍不同（都在 `get_news` 工具失败 → 报告“未知项”/工具事件/下一轮上下文）：

| 输入 | Python `JSONDecodeError` | Rust |
| --- | --- | --- |
| `[1` | `Expecting ',' delimiter: line 1 column 3 (char 2)` | `Expecting value: line 1 column 2 (char 1)` |
| `{"days": 01}` | `Expecting ',' delimiter: line 1 column 11 (char 10)` | `Expecting value: line 1 column 11 (char 10)` |
| `{"days": 1.}` | `Expecting ',' delimiter: line 1 column 11 (char 10)` | `Expecting value: line 1 column 12 (char 11)` |
| `{"keyword": "a\nb"}`（字面换行） | `Invalid control character at: line 1 column 15 (char 14)` | `Invalid control character at: line 2 column 1 (char 15)` |
| `{"keyword": "\u12"}` | `Invalid \uXXXX escape: line 1 column 15 (char 14)` | `Invalid \escape: line 1 column 19 (char 18)` |
| `'  '`（仅空白） | `Expecting value: line 1 column 3 (char 2)` | `Expecting value: line 1 column 2 (char 1)` |

（`-Infinity`、裸 `NaN`、`{`、`{"days": 1}`+extra、`tru`、空串、`null`、`1e999`、`{"days":1, }`/`{"days":1,\n}`/`{"days":1,\t}`、嵌套尾逗号、重复键（配 fixture）本轮一致。）**建议**：随 `qagent-llm` P1-3 的 CPython 错误状态表一起修；agent 侧仅在 `value.rs::parse_tool_arguments` 保留现有 NaN/尾逗号特判，不要另起炉灶。

### G7 [P3] episode 桥接契约的畸形返回与真实适配器缺口

- `make_context` 返回 `Ok(Value::Null)`（`rprobe2` 模式 `null`）：Python 侧 `make_context` 返回 `None` → `episode_context["run_id"]` `TypeError` 被 try 捕获 → `episode_context=None` → `render_run(None)` 初始化报告 + `finish_run`（`status=partial`、`episode_steps=[]`、`episode_phase=null`）；Rust `Some(Null)` → `render_run(Null)` 后 `finalize_context(Null)`，再在 `require(context,"steps")` 返回 `Err(KeyError "'steps'")`、**无 `finish_run`、无结果**。
- `make_context` 返回缺 `phase` 的对象：Python 在 try 内两次 `KeyError`，随后 `render_run` 首个 `context["home"]` 抛 `KeyError "'home'"`（无落库）；Rust 继续跑到结果组装，`require("phase")` 抛 `KeyError "'phase'"`。
- 成功路径仍只用 `FakeEpisode`；`qagent-episode/src/bridge.rs` 的值适配器（`make_context_value`/`dispatch_episode_value`/`render_run_value` 等）没有在 `qagent-agent`/`rust/app` 中实现 `EpisodeBridge`；`episode create/run` 仍回退 Python。`qagent-episode` REVIEW F1–F10 未修完（含 `review_projection` 字节/字符、时间戳、`QAGENT_EPISODE_SOURCES`、export 错误类、`render_run` 缺 `opportunity` 等）。
- **建议**：`make_context` 的 `Ok(Null)`/非对象按 Python 的“None=未初始化”或返回 `Err` 统一；补真实 `EpisodeBridge` 适配器（用 `qagent-episode::bridge` + 合成 episode 状态）和 agent 级差分后再接线。

### G8 [P2/P3] paper 模式的剩余依赖风险（已验证范围内）

- 成功路径 11/11 一致（含 `paper_observe`、`get_trading_framework`、`get_historical_cases` 时间屏障、`paper_step` execute/hold、同轮重复返回首步、同参缓存、`render_paper_report` 数值门/引用/来源、completed 后行为未测）。
- 本轮未覆盖/仍依赖上游：`paper create` 的真实数据源（`qagent-data` live 未测）；`qagent-paper` REVIEW R2（非有限价格写状态）、R4（日期边界）、R7（畸形/手工状态互操作）仍开放；`paper run`（`paper_runner.py`）仍走 Python；agent 的 paper 模式目前只被 `run_research(..., paper_session_id=...)` 的调用方使用（app 未走此路径）。
- **建议**：保持 `paper run` 回退；`paper create/step` 若有 Rust 路径，先修/复核 qagent-paper R2/R4/R7 并补 app-case。

### G9 [P3] 其他已确认一致/残余

- 一致：`get_historical_cases` 的 40 形态中 26 个（含逗号小数、秒级偏移、basic/week）、`date` Unicode 扩展、`strip` 控制空白扩展、F8 扩展、archive `action_plans` 5 类、`get_run` 缺省/远程裁剪、`list_runs` 截断、状态更新/propose 缓存、`_snapshot` 统一 pop、`compress_finish_absent/null/length/tool_calls`。
- 残余盲区（未测/低置信）：真实 SDK 与 FakeClient 的 `choices`/`usage` 反序列化差异（G1 中已标注低置信项）；`agent-driver` 的 `ScriptedResponse::Stream` 不记录 `stream_requests`，本轮未跑流式 agent；`tools_override`/`client_is_openai`/`max_context` 仅 test seam；`RunOptions.on_progress` 非 panic 的慢/重入行为；Windows 路径/换行；非 CSV/PDF 的 materials 远程抓取；`expert._url` 的 `url::Url` vs `urlsplit`（如 `https://example.com:abc/x`、未配平 IPv6）仅代码审读；`agent.py` 的 `framework_section` 数字/`## 2.使用者` 边界已在 G5 复现。

## 是否建议把 agent 作为 app 默认路径

- **ask / chat --plain**：当前 app 已用 `run_research`；本轮基线 76/76、200 新场景 110 一致、paper 11/11、真实 SQLite 集成 3/3，常规单轮/工具/预算/缓存/记忆/行动/回放路径可信。**保留现状可以**，但需把它当“有已知差异的默认”，不是“等价完成”：
  1. 上线前修/复核 **F12 资产路径**（否则离开仓库即丢知识库/框架工具）与 **G1 非数组 tool_calls / id**（`qagent-llm` P1-5 修复后重测）；
  2. 记录或修复 **G2 `as_of`、G6 畸形 JSON、G3 旧归档 typed 字段**；
  3. 维持非流式；流式未在 agent 层验证；`qagent-llm` P1-1（私有 CA）、P1-2（重定向）、P1-4（BOM/UTF-16）未修前，真实 HTTPS/本地网关场景仍不应视为可用（这些由 `qagent-llm` 负责，本轮未复测）。
- **paper run / episode run / TUI / doctor --online**：继续 Python 回退。paper 成功路径本轮已补证，但 `qagent-paper` R2/R4/R7 与 G4 缺键案例未清；episode 无真实适配器且 `qagent-episode` F1–F10 未清。
- **不要**为通过而改录制/golden：本轮 76/76 与 Python 重跑 76/76 证明录制本身可复现；剩余差异应通过新增 case + 修复或显式 `known-diffs`（逐项用户确认）处理。

## 建议补充的 case（按优先级）

1. **G1**：`tool_calls_obj/string/int/true`（主循环 + 压缩）、`tool_calls_item_int/str`、`tc_function_missing/null/int`、`tc_id_int/bool/list`、`tc_args_list`、`tc_name_list/dict`、`reasoning_int/bool/list_with_tool`、`choices_dict_0/string/message_missing/body_int`、`usage_empty_dict`。主循环 4 例应作为 P1 回归（Rust 必须 `partial`，不得 `completed`）。
2. **G2**：`ge_asof_date_offset`（`2026-10-01Z`、`2026-10-01+08:00`）、`ge_asof_short_offset`（`+8:00`、`+08:0`）、`ge_asof_offset_frac_or_60s`（`+08:00:00.5`、`+08:00:60`、`+08:60`、`+0860`）、`ge_asof_space_before_offset`（`T... +08:00`、week 版本）、`ge_asof_utc_overflow`（9999/0001 两侧）。
3. **G3**：`plan_diff_bool_true/false`、`plan_warn_list_{int,none,list,bool}`、`plan_rows_dict`、`plan_orders_{dict,string,null}`、`plan_weights_list`、`plan_action_{list,dict}`、`plan_refprice_{bool,str,null}`、`plan_quote_source_int`、`plan_est_cash_{string,bool}`、`plan_fee_bps_{string,bool}`、`review_warn_list_*`、`review_note_int/list`、`review_data_price_{str,bool}`、`review_payload_list`、`propose_override_{str,null,list}`、`plan_override_list`、`plan_blocked_reason_null`。
4. **G4**：`paper_case_missing_optional_lists`（用 `test_expert_paper_e2e` 的案例形状，经 `get_historical_cases` + `paper_step`）。
5. **G5**：`asset_missing_framework`（`framework_section` 错误类）、`protocol_missing_title`、`cases_missing_source_records`、`framework_core_ctrl_trim`、`framework_heading_no_space`；真实运行时的 `ExpertPaths` 解析/打包测试；`client.close` 失败告警（需 owned-client 注入或测试 seam）；`on_progress` raising；`QAGENT_CONFIG`+`LLM_API_KEY=""` 脱敏方向。
6. **G6**：`args_array_open`（`[1`）、`args_leading_zero`（`{"days":01}`）、`args_dot_trailing`、`args_newline_in_string`、`args_bad_escape`、`args_whitespace`（随 qagent-llm P1-3 一起）。
7. **G7**：`episode_make_context_null`、`episode_make_context_missing_phase`（Rust `EpisodeBridge` 测试；真实 `qagent-episode` 适配器后用合成 episode 状态跑 agent 级差分）。

## 复现

```powershell
cd E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022
# 基线（已独立复跑：Rust 76/76、Python 重跑 76/76）
rust\qagent-agent\target\debug\agent-driver.exe rust\qagent-agent\tests\golden\scenarios.json > E:\Users\Desktop\qa\_review_agent_scratch2\baseline_rust.jsonl
F:\环境\rust\cargo\bin\cargo.exe test --manifest-path rust\qagent-agent\Cargo.toml --offline   # 32+1+3
# 新差分（只写 scratch；不写仓库 scenarios/golden）
$env:PYTHONPATH='src'
E:\Users\Desktop\qa\.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch2\probe_a.py
E:\Users\Desktop\qa\.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch2\probe_b.py
E:\Users\Desktop\qa\.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch2\probe_c.py
E:\Users\Desktop\qa\.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch2\paper_probe.py
E:\Users\Desktop\qa\.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch2\misc_probe.py
# 自定义 Rust 探针（paper/episode/asset/progress）
E:\Users\Desktop\qa\_review_agent_scratch2\rprobe2.exe paper <json>
```

原始输出：`probe_a/b/c_{py,rust}.jsonl`、`paper_probe_{py,rs}.jsonl`、`paper_missing_keys_{py,rs}.json`、`cargo_test.log`；`rprobe2.rs` 为探针源码（用 `target/debug/deps` 的 rlib 以 `rustc` 编译，未改仓库）。环境/并发限制与一次误触网（`args_duplicate_key`）见“可信范围”。
