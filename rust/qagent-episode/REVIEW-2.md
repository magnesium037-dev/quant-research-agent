# `qagent-episode` 第二次独立复审（REVIEW-2）

复审对象：`rust/qagent-episode`（commit `3d6fc25` 中按 `REVIEW.md` 修复后的源码、tests/golden、driver），并对照 `src/qagent/episode*.py`、`trajectory.py`、`expert.py`、`tests/test_episode*.py`、`tests/test_trajectory.py`。
复审日期：2026-12-21。复审人只写了本文件；未改源码/tests/fixtures/录制/MAP/原 Python，未 commit/push，未联网。临时探针/脚本在 `%TEMP%`（文末列出）。
方法：先用 `git diff HEAD^ HEAD` 逐项读修复；再用 `.venv\Scripts\python.exe`（3.12.10，`PYTHONPATH=src`，离线）与 Rust 公开 API 探针/`episode-driver.exe` 对同一输入做新对照；同时独立跑 `cargo test --offline` 与 `tests/differential.py`。

## 结论

**F1、F3、F6、F7、F8 完全修复；F2、F4、F5、F9、F10 部分修复，均有可复现残余差异。** 仍未建议接入 `episode create/run` 与 agent bridge：F2 的时间戳误收/误拒、`_when` 的 >80 字符分歧、bridge `record_tool` 的 `call_id` 类型改写、以及 `ProgressCallback`/`ClientSlot` 与 `qagent-agent` 的类型不兼容仍在。`status/export/assess` 正常路径与 F4 主失败路径已对齐，可保留接线，但导出/协议错误文案与路径 repr 仍有边界差异。

| 项 | 状态 | 一句话证据 |
|---|---|---|
| F1 110k 字符上限 | ✅ 全修复 | 109999/110000 双方通过、110001 双方拒绝（chars，非字节） |
| F2 时间戳 | ⚠️ 部分 | 原 5 形态已修；111 形态新对照仍有 25 处分歧（见 G1/G2） |
| F3 `QAGENT_EPISODE_SOURCES` | ✅ 全修复 | 设置 env 后两语言均用默认资料包，8 来源一致 |
| F4 export 错误 | ⚠️ 大部 | `FileExistsError` 类+文案一致；重命名/权限与路径 repr 有残差（G7） |
| F5 `_position` | ⚠️ 大部 | A/B/final-flat 已修；list 行缺 `symbol` 且非零仍分歧（G8） |
| F6 render 缺 opportunity | ✅ 全修复 | 输出 `{}` 一致 |
| F7 投影缺 content | ✅ 全修复 | 默认 `""` 一致 |
| F8 `strip` 空白集 | ✅ 全修复 | 全 1,112,064 码点 `py_isspace` 与 Python 零差异；但 split 仍残（G5） |
| F9 casefold | ⚠️ 部分（已声明） | 194,736 码点中 344 个仍不同；`ϐ→β`、`ŉ→ʼn`、`ΐ→ΐ` 检索漏召回（G6） |
| F10 接线项 | ⚠️ 部分 | runner 透传/协议形式/clock/资源查找已做；Agent 适配类型与 call_id 仍不成立（G3/G4/G10） |

## 复核基线（本次独立执行）

- `cargo test --offline`：**12 passed**（lib 5、`episode_test` 6、golden 1；golden 7.68 s）。
- `tests/differential.py`：**46 场景 / 306 ops，306/306 一致，mismatches 0；166 条断言通过；golden 306 行 stale 0 matches True**。运行仅重写 `tests/.tmp/`，未改 fixture/golden/源码。
- 第一轮 30 组随机撮合对照（对账本/反事实）本轮未重写；`decide_episode`/`_execute`/`_mark`/baseline 代码本轮未改（diff 已核对），既有结论沿用为"未回归"。

## F1–F10 修复核验（逐项）

- **F1**：`runtime.rs:1125` `text.chars().count() > 110_000`。新探针把单步投影精确构造为 109999/110000/110001 字符（均含中文之外的 ASCII 填充与正常字段）：`py=ok:109999/110000/110001` 与 Rust 完全一致（110001 双方同一文案）。中文 49k/145k 字节已由 `review_projection_utf8` 覆盖并随 306/306 通过。**修彻底。**
- **F2**：`time.rs:90-264` 已改为自实现解析；原 5 形态（`...z` 拒、`... +08:00` 收、`dateZ`/`date+offset` 拒）全部与 Python 一致；24 形态单测与差分 `source_timestamp_forms`/`assess_timestamp_forms` 覆盖原差异。**但**对 111 个扩展形态的新对照仍有 25 处分歧（G1/G2），其中 1 处是 `_when` 独立的 >80 字符上限，其余为语法边界。**部分。**
- **F3**：`episode.rs:256-298` 删除 env 分支；探针在 `QAGENT_EPISODE_SOURCES` 指向单来源文件时调用 `load_default_sources`，结果不含 `envonly`；`default_archive_env_ignore` 在差分进程带该 env 运行通过；默认资料包 8 来源、默认协议与 Python 对象相等。**修彻底。** 资源查找残差见 G10。
- **F4**：`persist.rs:68` `python_os_error`，`runner.rs:252-290` 自建 `.memory-*` 临时文件 + `rename`。实测：
  - `episode_exports` 为普通文件：Python `FileExistsError: [WinError 183] 当文件已存在时，无法创建该文件。: '<path>'`；Rust 类与文案一致（仅 home 路径本身不同）。
  - `<id>.json` 为目录（`os.replace` 目标为目录）：Python `PermissionError: [WinError 5] 拒绝访问。: '<tmp>' -> '<target>'`；Rust 同为 `PermissionError`、`[WinError 5]`，仅临时文件名不同（Python `tempfile` 随机名 vs Rust `.memory-<pid>-<serial>`，失败消息无法逐字节相等，属实现固有）。
  - 残差：路径含 `'` 时 Python repr 用双引号（`"...\\q'uote py\\..."`），Rust 用单引号转义（`'...\\q\'uote rs\\...'`）；open 类权限错误统一 `[Errno 13]`/`[Errno 2]` 与 `[WinError N]` 的区分（G7）。**大部修复。**
- **F5**：`trajectory.rs:159-220` list 未命中/缺 `quantity` 返回 `0.0`。差分 `trajectory_list_positions` 通过；探针确认"列表持仓缺该 symbol（sell 159915）"与"dict 行缺 quantity"均与 Python 一样 `decisions_valid=false` 且有 `action: no position to manage`；`final_position_flat` 缺 symbol 的列表场景为 True。**残差**：list 行无 `symbol` 且有非零数量（G8）。
- **F6**：`trajectory.rs:1233` 缺省 `EMPTY_OBJECT`；探针 `render_missing_opportunity` 输出 `{}\n`，一致。**修彻底。**
- **F7**：`runtime.rs:1027-1031` 缺省 `""`；探针 cited_sources 的 `content == ""`，一致。**修彻底。**
- **F8**：`json_ext.rs:64-76` `py_isspace`（Unicode White_Space + U+001C..1F）用于 `text_value`/`opportunity`/`reasoning_summary`/`source_id`。穷举 0..0x10FFFF（除代理）1,112,064 码点，Python `chr(i).isspace()` 与 Rust `py_isspace` **0 差异**；控制空白差分 4 组通过。**strip 语义修彻底**；同名空白在 `search` 的 `split()` 中未同步（G5）。
- **F9**：`episode.rs:1019-1040` 增加 `casefold` 特例表，`Straße`/`STRASSE`/`ss` 检索一致（差分通过）。穷举 194,736 码点仍 **344** 个与 Python `casefold()` 不同（G6），属未内嵌完整 CaseFolding 表；`ϐ`/`ŉ`/`ΐ` 等实际漏召回。**部分（与 PORT-NOTES "known-limit" 一致，但已知限制清单应更新为"希腊变体/组合符/连字等"）。**
- **F10**：
  1. Runner 透传：`runner.rs:29-116,138-222` 增 `RunOptions.model/client`、`RunRequest.model/client/on_progress`，每次 `run_research`（含 review）均携带；`differential` 的 `runner_partial` 断言 `model=="synthetic-model"` 且事件 `["tokens","episode_decision"]` 通过；`cargo test` 断言 client 槽 `is_some`。**但**与 `qagent-agent` 的真实适配类型不成立（G4）。
  2. `provider.clock()`：`provider.rs:120-155`；`create_episode` 的 `clock` 为 `options.clock.or_else(provider.clock())`（`episode.rs:2195`）。代码核对正确；无独立可注入 provider-clock 的门面验证（Fixture 返回 None）。
  3. 资源：`resource_path` 多候选、无 env；默认 sources/protocol 与 Python 相等；残差见 G10。
  4. `load_protocol`：`runtime.rs:1246-1279`。实测缺文件（`FileNotFoundError: [Errno 2] No such file or directory: 'path'`）、空文件、坏 UTF-8、list、schema 1.0/true/2、>32k 均与 `expert._read_json` 一致；**目录路径不一致**（G7）。`make_context` 写解析后的 home（`runtime.rs:552`），对 cli/Store 解析过的路径与 Python `store.home` 一致；相对路径直调时 Python 保留相对、Rust 绝对（P3，见 G10）。`bridge::record_tool_value` 改为 `&Value` 后出现新差异（G3）。
  5. 仍未接 app：只接 status/export/assess；create/run、真实 `run_research` 循环、`EpisodeBridge` 真实运行、`DataClientProvider` 真实取数仍未验证（与 PORT-NOTES 一致）。

## 新发现/残余差异（可复现）

### G1 [P2] `_when` 无 80 字符上限，Rust 共用 `parse_stamp` 的 80 字符上限
- 位置：`time.rs:73-83`（`parse_stamp` 对 `char_len > 80` 返回 None，被 `parse_when` 复用）vs `trajectory.py:148-158`（`_when` 无长度限制；`episode._timestamp` 才有 `len > 80`）。
- 复现：把 assess 轨迹的 step `as_of`、工具 `as_of`、evidence `available_at` 设为 `"2024-04-01T10:00:00." + "0"*60 + "+08:00"`（86 字符；`"1"*60` 同理）：
  - Python `assess_episode`：`time_isolated=True`，gaps=3（常规缺工具/证据缺口）；ranges 内时间被 fromisoformat 截断为微秒。
  - Rust：`time_isolated=False`，gaps=6（多出"决策时钟缺失/工具缺时钟/证据缺可用时间"）。
- 影响：`assess`/`render`/`review` 对超长但合法的时间戳（长小数秒或尾随可解析字符）判定不同；`_timestamp` 侧双方都拒 >80，故 Python 自身两个 helper 不一致，Rust 整齐地偏严。建议：`parse_when` 不受 80 限制（或把上限放在 `evidence_timestamp` 调用处）；差分加 `assess_timestamp_long`。

### G2 [P2/P3] 时间戳语法残余：Rust 误收 2 类、误拒 7 类
- 位置：`time.rs:112-133`（分隔符只判"非数字"，`trim_end_matches([' ','\t'])` 允许任意多空白）、`153-264`（时间/偏移语法）；Python 为 3.12 `fromisoformat`。
- 实测（同一 111 形态表；原 5 形态不在下表，均已一致）：

| 方向 | 输入（代表） | Python | Rust |
|---|---|---|---|
| 误收 | `2024-01-01Z10:00:00+08:00`、`20240101Z10:00:00+08:00`、`2024-W01-1Z10:00:00+08:00`（`Z`/`z` 被当日期时间分隔符） | 拒 | 收 |
| 误收 | `2024-01-01T10:00:00  +08:00`、`... \t +08:00`、`...  Z`、`... \t Z`（≥2 空白；Python 只收单个空格/制表符） | 拒 | 收 |
| 误拒 | `2024W011T10:00:00+08:00`（basic ISO 周日期） | 收 | 拒 |
| 误拒 | `2024-01-01T10+08:00`（仅小时） | 收 | 拒 |
| 误拒 | `2024-01-01T10:00:00.+08:00`（空小数） | 收 | 拒 |
| 误拒 | `2024-01-01T10:00:00+08:00:00.5`（偏移带小数秒） | 收（偏移 28800.5s） | 拒 |
| 误拒 | `2024-01-01T10:00:00+08:60` / `+0860`（分钟 60，Python 归一为 +09:00） | 收 | 拒 |
| 误拒 | `2024-01-01T10:00:00+08:00:00:00`（第 4 段 `:00`） | 收 | 拒 |
| 误拒 | `2024-01-01T10:00:00z+08:00`（时间与偏移间夹 `z`） | 收（取 +08:00） | 拒 |

- 影响：`create` 证据时间校验（误收→Python 拒绝的资料包 Rust 建库成功；误拒→合法资料包 Rust 建库失败）与 `assess` 时钟判定。`Z` 分隔符与多空白误收会静默接受畸形时间戳；basic 周日期/`T10+08:00`/空小数/偏移小数秒/Junk 属 Python 可解析形态。建议至少修 `Z`/`z` 分隔符与多空白（收紧到 Python 行为），其余按成本补；把表中 9 类加进 `source_timestamp_forms`/`assess_timestamp_forms`（当前 24 形态表未含这些）。**G1+G2 合起来说明 F2 的"完整等价"尚不成立。**

### G3 [P2] Bridge `record_tool_value` 把非字符串 `call_id` 字符串化，改变账本与 `_successful`
- 位置：`bridge.rs:82-100`：`Value::String → 文本`，其它 `→ py_str(...)` 存成字符串（`None→"None"`、`0→"0"`、`false→"False"`、`[1]→"[1]"`、`{"a":1}→"{'a': 1}"`）。Python `agent.py:941` `record_tool(episode_context, tool.id, ...)` 原样存 `tool.id`（`episode_runtime.py:237-241` 不改类型）。
- 复现（`bridge_record` 探针，`call_id` 取 `None/0/False/5/5.0/""/"call-1"/[1]/{"a":1}`）：除 `""` 与 `"call-1"` 外，Rust `tool_log[].call_id` 均与 Python 类型/值不同（如 `None` vs `"None"`、`0` vs `"0"`、`False` vs `"False"`、`5` vs `"5"`、`5.0` vs `"5.0"`）。
- 后果：`trajectory._successful` 要求 `bool(tool["call_id"])`；Python 对 `None/0/False` 判失败（`tool_traceable=false` 并生成"缺少实际成功工具调用账本"及指标/来源无法绑定缺口），Rust 存的 `"None"/"0"/"False"` 为真 → 视为成功。模型/网关省略或给数字 id（`agent.loop_` 已允许 `id=None`）时，审计账本与 `assess_episode` 结果不同，且持久化 state 中 `tools[].call_id` 不再是原 JSON 值。
- 建议：`record_tool_value` 直接存转换后的 `Json` 值，仅当是字符串时与旧签名一致；差分加 `bridge_record_call_id`（None/0/false/数字/id 缺失）。PORT-NOTES 注释"记录为字符串 tool.id"仅对字符串 id 成立。

### G4 [P2] F10.1 透传的适配类型不成立（`ProgressCallback`/`ClientSlot`/`home`）
- `qagent-episode`：`runner.rs:81` `pub type ProgressCallback<'a> = &'a dyn Fn(&str, &qagent_paper::Json)`（共享引用、非 `Send`、payload 为 `Json`）；`RunRequest.on_progress` 即此类型。
- `qagent-agent`：`loop_.rs:44` `pub type ProgressCallback<'a> = &'a mut (dyn FnMut(&str, serde_json::Value) + Send)`；`RunOptions` 字段 `on_progress`/`client: Option<Arc<dyn ModelClient>>`（`loop_.rs:131-146`），`run_research(question, &mut dyn AgentStore, RunOptions)`（`loop_.rs:587`）。
- 实测编译：把 episode 回调包进 `Box<dyn FnMut(&str, i32) + Send>` 报 `E0277: dyn Fn ... cannot be shared between threads safely`；`dyn Fn` 无 `Send`，捕获它无法满足 agent 的 `+ Send` 约束。适配器只能改类型/用 unsafe，或复制事件另行转发（那就不是"同一回调"）。
- `ClientSlot = Arc<dyn Any + Send + Sync>`（`runner.rs:25`）：文档示例"e.g. an `Arc<dyn ModelClient>`"**无法构造**也无法下转——实测 `let slot: Arc<dyn Any + Send + Sync> = a.clone()`（`a: Arc<dyn M>`）报 `E0308 mismatched types`；`Arc::downcast::<dyn M>()` 报 `E0277 Sized`。只能由 app 自定义 concrete `struct Holder(Arc<dyn ModelClient>)` 再 `Arc::new(Holder)` 放入槽并下转 `Holder`。测试用 `Arc::new(7u8)` 仅验证 `is_some`，未验证真实下转。
- `RunRequest.home` 文档称"resolved store home"，但 `run_episode` 直接 `home.to_path_buf()`（`runner.rs:156,207`），与 Python `store.home`（cli 已解析）仅在 app 传入已解析 home 时一致；差分 `calls` 不记录 home，未覆盖。
- 建议：把 `qagent-episode::ProgressCallback` 改为与 `qagent-agent` 同型（`&mut (dyn FnMut(&str, serde_json::Value) + Send)`，bridge 层做 `Json↔Value`）或提供 `Value` 版回调并在 adapter 文档写明；`ClientSlot` 改为具体 `ClientHolder` 类型或 trait（如 `AnyClient: Any + Send + Sync` 的 `downcast` 方法）；`run_episode` 解析 home 或在文档/字段命名上明确"调用方负责解析"。差分增加"经 `EpisodeBridge` 调真实 `qagent-agent::run_research`（假模型）"的最小端到端 case（目前 306/306 的 ScriptedBackend 直接调用 `Json` 回调，绕过了该类型边界）。

### G5 [P3] `search` 分词未同步 Python `str.split()` 的 U+001C–U+001F 空白
- 位置：`episode.rs:1057` `folded.split_whitespace()`；Python `episode.py:434` `query.casefold().split()`。`py_strip` 只修了 strip，split 仍按 Rust White_Space。
- 复现（7 条可见来源的 episode）：`query="\u001c"`、`"\u001f"`、`"a\u001cb"`、`"\u001c "`：Python 均返回全部 7 条（`\x1c` 被当分隔符 → 空 token → 不过滤；`a\x1cb` → 两 token 匹配）；Rust 返回 0 条（把控制符留在 token 里，JSON 中它被转义为 `\u001c`，不匹配）。`" "`/`"\t"`/`"\u3000"` 两边一致。
- 建议：分词用 Python `.isspace()` 集合（`split` 实现按 `py_isspace` 切分）；差分加 `search_split_whitespace`。

### G6 [P3，已知限制但需更新/量化] `casefold` 仍有 344 码点不等价；实际漏召回
- 位置：`episode.rs:1019-1040`。对照 0..0x30000 + `0xFB00..0xFB50` + `0x1E900..0x1E960` 共 194,736 码点：**344 个与 Python `chr(i).casefold()` 不同**。代表性：
  - 希腊符号变体：`ϐ(U+03D0)→β`、`ϑ→θ`、`ϕ→φ`、`ϖ→π`、`ϰ→κ`、`ϱ→ρ`、`ϵ→ε`（Python 折叠，Rust 原样）；`ΐ→ΐ`、`ΰ→ΰ`；希腊 ypogegrammeni 系列（`ᾈ→ἀι` 等）；
  - 连字/组合：`ŉ→ʼn`、`ǰ→ǰ`、`ͅ→ι`、亚美尼亚 `և` 已映射但其它连字未全；
  - Cherokee 大写：Python 保留大写（`Ꭰ→Ꭰ`），Rust 先 lowercase（`Ꭰ→ꭰ`）；等价类在纯 Cherokee 内仍一致，但规范形数值不同。
- 实际检索复现（同一 episode）：query `"ϐ"` → Python 命中含 `β` 的来源，Rust `[]`；`"ŉ"` → Python 命中 `ʼn`，Rust `[]`；`"ΐ"` → Python 命中 `ΐ`，Rust `[]`；`"ʼn"`/`"β"` 两边命中。
- 建议：要么内嵌完整 CaseFolding 表（或按需序列化）实现完整 `casefold`，要么把 PORT-NOTES 的 known-limit 写明"希腊变体/组合符/连字/Cherokee 方向等 344 码点"，差分的 `search_casefold` 增加上述 3 组作为 known-diff 单独记录（不要把 `search_casefold` 描述成完整大小写折叠等价）。

### G7 [P3] OSError 映射与路径 repr 残余（F4/F10.4）
- 位置：`persist.rs:68-106` `python_os_error`。实测：
  - `load_protocol` 指向目录：Python `PermissionError: [Errno 13] Permission denied: '<path>'`；Rust `PermissionError: [WinError 5] 拒绝访问。: '<path>'`。类同、文案不同（Python `open()` 权限错误走 errno 13，`mkdir`/`os.replace` 才走 WinError）。同类风险：文件被占用/ACL 拒绝的 open。
  - 路径含 `'`：`export` 阻断时 Python `FileExistsError: ...: "C:\\...\\q'uote py\\episode_exports"`（repr 选双引号）；Rust `...: 'C:\\...\\q\'uote rs\\episode_exports'`（单引号+`\'`）。控制字符路径（`\n`/`\t`）Python repr 会转义、Rust 不转义。
  - `os.replace` 目标为目录：类一致（`PermissionError`/`[WinError 5]`），但 `->` 两侧临时文件名必然不同（Python `.memory-<8 随机>.tmp` vs Rust `.memory-<pid>-<serial>.tmp`），逐字节无法对齐（属实现形态，建议差分只断言类/前缀）。
- 建议：`python_os_error` 按操作区分 errno/WinError 规则（open→errno 映射），引用 Python `repr()` 规则（含 `'` 时选双引号、转义控制字符）；差分加 `load_protocol_directory` 与 `export_quote_path`，重命名失败只比类与非临时段。

### G8 [P3] F5 残差：list 持仓行缺 `symbol`（或非字符串 symbol）且数量非零
- 位置：`trajectory.rs:159-220` 与 `assess_episode` 的 `portfolio_symbols` 构造（仅收 `Json::Str`）；Python `trajectory.py:343-349` 对 list 行取 `row.get("symbol")`（可为 `None`）并入 `symbols | portfolio_symbols`。
- 复现：`portfolio_after={"positions":[{"quantity": 5}]}`、`symbols=["510300"]`：Python 的 `portfolio_symbols={None}`，`_position(portfolio, None)` 命中该行 → 数量 5 → `final_position_flat=False`；Rust 忽略非字符串 symbol → 对 `510300` 得 0 → `final_position_flat=True`。crafted/外部轨迹专用；引擎自身写出的持仓恒为字符串 dict。

### G9 [P3] `review_projection` 对非对象 `program_result` 的容错不同（typed boundary）
- `program_result=[]/5/"x"`：Python `program_result.items()` → `AttributeError`；Rust 返回 `{"program_result":{"counterfactuals":[]}, ...}`。同样 `steps` 为非 list、evidence 行非 dict 时 Python 抛异常/Rust 忽略。持久化路径 `review_episode` 恒返回 dict，仅公共 API；建议在 PORT-NOTES typed boundary 明列或校验。

### G10 [P3] 资源路径/`make_context` home 残余
- `resource_path` 返回的是未规范化路径：`E:\...\rust\qagent-episode\..\..\src\qagent\knowledge\episode_pilot_sources.json`；开发树候选排第一且恒存在，因此在构建机上**无法验证**安装态 `resources/...` 候选（打包测试可能误用源码树）；cwd 候选（`src/qagent/knowledge`）在安装态若用户 cwd 恰有该目录会覆盖随包资源。建议 release 构建把开发树/cwd 候选后置或 `cfg(debug_assertions)` 限定，仅保留 exe 相对资源；并补一个"移出源码树 + 改 cwd"的安装态手动/集成验证。
- `load_default_protocol()` 在资源缺失时报 `ValueError: 研究资料不是有效 UTF-8 JSON`（`runtime.rs:1273-1278`），而 Python 缺 `expert_protocol.json` 是 `FileNotFoundError`（带路径）。正常安装不会缺；但错误类不同。
- `make_context` 现在 `resolve_path(home)`（`runtime.rs:552`）；Python `make_context` 原样写 `store.home`。cli/Store 场景一致；直接 API 传相对路径时 Python 保留相对串、Rust 绝对。`RunRequest.home` 与 `run_episode` 同（G4）。

## 本次已验证等价/可信范围

- F1 精确边界；F2 原 5 形态与 19 个其它形态；F3 默认资料包/协议对象、env 忽略；F4 `FileExistsError` 与目标目录重命名类/前缀；F5 A/B/flat；F6/F7；F8 全码点 `isspace`；F9 `Straße`/`STRASSE`/`ss`；F10 runner `model`/事件顺序、`load_protocol` 缺文件/空/坏 UTF-8/版本/大小/合法、`make_context`/资源默认对象；`load_protocol` 32k 边界（32001 拒）；证据时点 15:00 边界（`15:00:00+08:00` 与 `07:00:00Z` 可用；`15:00:00.000001+08:00`/`07:00:01Z`/date-only 下一日才可用，7 条可见性完全一致）；锁：跨进程持锁时 Python 5.00 s / Rust 5.03 s 同报 `TimeoutError: Episode is busy`，持锁期间 `observe` 均可读，释放后双方均可推进；`attempts` 2499 可推进、2500 均 `Episode attempt limit reached`、2501 均 `Episode unavailable or invalid`；已完成状态上过期观察：双方先记 `rejected_stale` 再报 stale（不报 completed），状态文本规范化后完全一致。

## 仍未覆盖 / 风险（不要据此宣称等价）

- 安装态打包/资源路径（见 G10）；`DataClientProvider` 真实 AKShare/Tencent 取数、日历错误类文案、真实 agent 的 `EpisodeBridge` 循环、SSE/记忆/工具缓存；`episode create/run` 的 app 集成与 `store.create_run` 记录。
- `os.replace` 状态文件失败注入（`_save` 仍用 `qagent_paper::atomic_replace`，非本轮 export 的 `python_os_error` 路径）；50MB/2MB/32KB 上限的磁盘满/截断；50MB 状态拒绝文案未实跑。
- malformed-but-rehashed 状态 panic 面未改：`episode.rs` baseline `execution_dates[0]`（空列表）、`index-1`/`index-61` 下溢仍在；`_load` 不校验 `execution_dates ⊆ snapshot.dates`。正常路径不可达。
- `py_eq` 超大整数 vs 浮点（`10**23 == 1e23` Python False、Rust True）仍只影响 review/audit 不可变比较；`Decimal` 极端指数、`-0`、5 标的反事实、`rank_momentum` 并列/全负边界未穷举；`clean` 转义交互、surrogate 输入边界未测。
- 时间戳：仅 111 形态对照，未穷举 all `fromisoformat`（ordinal/非 ASCII 分隔/混合格式/极长偏移等）；`_when` >80 已列 G1；`_timestamp` 长度按字符 vs 字节一致。
- 锁：仅 2 进程 1 字节锁 + 5 s 超时；3+ 竞态、同进程重入、Unix `flock` 未跑；锁文件为目录/硬链接未测。
- `load_protocol` 目录 open 的 errno 差异（G7）只在 Windows 实测；Unix 文案分支未跑。

## 建议补的差分 case（按优先级）

1. `assess_timestamp_long80`：`_when` 用 >80 字符合法时间戳（G1）。
2. `timestamp_grammar_edges`：G2 表中 9 类（Z 分隔、多空白、basic 周日期、`T10+08:00`、空小数、偏移小数秒、`+08:60`、4 段偏移、`z+08:00`）。
3. `bridge_record_call_id`：None/0/false/数字/缺失 id（G3）；以及"经 `EpisodeBridge` 的 `run_research` 假模型"端到端（G4）。
4. `search_split_whitespace`（G5）、`search_casefold_residual`（`ϐ/ŉ/ΐ`，G6，按已知限制单独标注）。
5. `load_protocol_directory`、`export_quote_path`（G7）；`trajectory_list_positions_unsymbolized`（G8）；`projection_non_object_program`（G9）。

## 是否建议接线

- **`episode status` / `assess`**：**可保留并继续使用**。落盘轨迹路径不受 G1–G9 影响（时间/持仓/机会结构由引擎自产）；建议补一条"外部导入/手工构造轨迹"的 app 错误路径测试。
- **`episode export`**：成功路径与 `FileExistsError`/目标目录重命名类已对齐；**不要**把带重命名临时名、路径含 `'`/控制字符、只读 ACL 的失败文案当作逐字节等价（G7）；建议修 `python_os_error` 的 repr/errno 规则后宣称完成。
- **`episode create`**：先修 G2（至少 `Z` 分隔符与多空白误收）、G1（`_when` 上限）、G10（资源候选顺序/安装态验证）与 `load_default_protocol` 缺资源错误类；再补 `DataClientProvider` 真实取数/日历错误对照，之后可接。
- **`episode run` + `run_episode` + `EpisodeBridge`**：**仍不建议按现状接线**。先修 G4（统一 `ProgressCallback` 类型并让 `ClientSlot` 可下转，明确 `RunRequest.home` 已解析）与 G3（`call_id` 按 JSON 值保留），再用 `qagent-agent` + `run_research` + 假模型/离线 SSE 跑通一个完整 episode（含 review 轮）并加进差分；当前 306/306 的 ScriptedBackend 不经过真实 agent 边界，不能作为接线证据。

## 复审留档（临时，`%TEMP%`，非仓库文件）

- 探针 crate：`%TEMP%\ep-probe`（`time/casefold/isspace/load_protocol/load_default_*/resource_path/projection/assess/render/validate/decide/observe/review/trajectory/export/search/analyze/attach/set_opportunity/bridge_record`）。
- 复现脚本：`probe_time2.py`（111 时间形态）、`probe_boundaries.py` / `probe_remaining.py` / `probe_quote.py`（F1/F4/F10.4/资源/F5/F6/F7/G7）、`probe_unicode.py`（全码点 isspace/casefold）、`probe_cutoff_casefold.py`（证据时点+检索）、`probe_lock_state.py` / `probe_lock_tail.py`（跨进程锁/attempts/stale-on-completed）、`probe_qsplit.py`（G5/G9）、`probe_bridge.py`（G3）；`downcast_test.rs`/`cb_test.rs`（G4 类型编译验证）。
- 工作产物：`%TEMP%\probe3_work`（时点/检索 episode）、`%TEMP%\probe_lock_work`、`%TEMP%\probe2_work`、`%TEMP%\probe_quote_work`。
