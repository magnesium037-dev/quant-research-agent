# `qagent-episode` 独立复审

复审对象：`rust/qagent-episode`（`episode_runtime.py` + `episode.py` + `episode_runner.py` 直接端口，内嵌临时 `trajectory.py` 子集 + bridge/provider/runner）。
复审日期：2026-12-20。复审人未改任何源码、测试、fixture、MAP 或原 Python；本文件是唯一写入。
方法：逐行对照原 Python 与 Rust；用 `.venv\Scripts\python.exe`（`PYTHONPATH=src`，3.12.10，离线）与 Rust 公开 API/`episode-driver.exe` 在合成行情、合成状态、假后端上做新输入对照；未联网、未改录制。

## 结论

**不建议按现状接入或宣称 `episode create/run` 与 agent bridge。** 已接线的 `episode status/assess` 正常路径可保留；`episode export` 成功路径等价，但失败路径的错误类/文案不等价（F4）。
发现 1 个 P1 功能差异（复盘投影 110,000 上限按字节而非字符，中文长决策会被 Rust 提前拒绝）、2 个 P1/P2 输入校验与证据可得性差异（时间戳解析 5 种形态、仅 Rust 支持的 `QAGENT_EPISODE_SOURCES` 环境变量）、1 个已接线命令的错误路径差异（export），以及 5 项 P2/P3 公共 API/轨迹语义差异与若干接线缺口（F10）。259/259 基线与 30 组合成随机对照在已覆盖域内一致；上述差异都在录制/差分未覆盖的边界上。

## 可信范围（本次独立验证过的）

- `cargo test --offline`：**10 passed**（4 单测 + 5 `episode_test` + 1 golden；golden 10.09 s，259 行离线回放）。未重跑 Python↔Rust `differential.py` 全量（避免改写 `tests/.tmp` 以外无需动的地方）；用同一 `differential.py` 的 `run_python_case`/`run_rust`/`canonical_lines` 写了临时新 case 做对照。
- **核心撮合/账本/反事实随机对照：30 组、每组 2–10 个交易日、2 标的、随机 OHLCV+跳空+随机现金（100000/12345.67/1e6）、随机 6 动作与非法动作/权重/标的、随机 `tool_log` 与 `model_run`**：逐日比较 `decide_episode` 返回 JSON、状态文件文本（规范化 step UUID）、完成后 `review_episode`（4 个反事实、含周一动量）与 `episode_trajectory`——**0 差异**。覆盖了 28 位 Decimal 四则/quantize ROUND_DOWN/5bp 费用/先卖后买/现金上限/前收 sizing/跳空部分成交/`_mark` 峰值回撤/反事实/审计绑定/持仓锚点的正常及非法输入分支。
- 新 case 对照（见下）覆盖：证据时间戳 5 种边界、`QAGENT_EPISODE_SOURCES`、`opportunity` 控制空白、`initial_cash` 的 `Infinity/NaN/1e5/字符串`（一致）、`Straße` 大小写折叠、`export` 阻断/相对 home、`assess_episode` 列表持仓与时间戳、`render_episode` 缺省、`review_projection` 大小与缺省 content、`validate_decision` 控制空白。
- 代码阅读核对（未运行但逻辑逐条比对）：`_load`/失败顺序、stale→completed→validate 顺序、attempts 2500、`audit.pop("tool_log")`、`sample_origin`、`position_anchors`、`_review`/`review_projection`、`record_tool`/`finalize_context`/`render_run`、runner 的 own-row 归属与 partial/review 规则、bridge 字段顺序（`qagent-agent` 的 `serde_json` 已启用 `preserve_order`+`arbitrary_precision`，已核对）。
- 无实时联网：`DataClientProvider` 只做代码对照；无真实模型/SSE 工具循环。

## 新发现差异（按严重度）

### F1 [P1] `review_projection` 110,000 上限按字节而非字符，中文长决策提前被拒
- 位置：`src/runtime.rs:1114-1118`（`text.len() > 110_000`，UTF-8 字节）vs `src/qagent/episode_runtime.py:232`（`len(json.dumps(projected, ensure_ascii=False)) > 110_000`，**字符**）。
- 复现：单个 step 的 `reasoning_summary = "决策依据" * 12000`（48000 汉字），其余正常。Python：`review_projection` 成功，投影 **49,175 字符 / 145,183 字节**；Rust：`ValueError: 完整复盘超出单轮上下文预算，需要分段审阅；未截取成已完成复盘`。即 110,000 字符以内（约 36,667 个汉字以内）的复盘，Python 可审阅，Rust 报"超预算"。
- 影响：`episode_outcome` 工具（复盘轮）。项目真实决策是中文，pilot v2 单日决策约 5,877 字符；多日复盘很容易落在"字符 ≤110k、字节 >110k"区间。现有 `runtime_oversize_outcome` 用 ASCII `x*48000`×3，字符=字节，掩盖了该差异。
- 建议 case：`review_projection_utf8_boundary`（1 步中文决策，字符 49k / 字节 145k；再补一个字符 >110k 双方都拒、以及 110k 附近 +/-100 字节的边界）；修法：用 `text.chars().count()`。

### F2 [P1/P2] 证据/轨迹时间戳解析与 Python 不一致（5 形态，双向）
- 位置：`episode/src/time.rs:28-35`（`explicit_zone` 接受 `z`、`+`/`-`）、`82-94`（`parse_stamp` 调用 `qagent_data::PyDateTime::from_iso`），底层 `qagent-data/src/time.rs:178-238`（日期后缀 `±HH/Z` 被当作 naive 午夜并套 `+08:00`；`parse_time` 不接受时间与偏移间空格）。Python：`src/qagent/episode.py:122-133` `_timestamp`、`src/qagent/trajectory.py:148-158` `_when`。
- 实测（同一输入，`_timestamp` / `_when`）：
  | 输入 | Python `_timestamp` | Rust | Python `_when` | Rust |
  |---|---|---|---|---|
  | `2024-01-01T10:00:00z` | 拒绝（"Evidence requires an ISO date or timezone-aware timestamp"） | 接受（按 UTC） | None | 接受 |
  | `2024-01-01T10:00:00 +08:00` | 接受 | **拒绝** | 接受 | None |
  | `2024-01-01Z` | 拒绝 | 接受（+08:00 午夜） | None | 接受 |
  | `2024-01-01+08:00` | 拒绝 | 接受（+08:00 午夜） | None | 接受 |
  | `2024-01-01-05:00` | 拒绝 | 接受（05:00+08:00） | None | 接受 |
  （`+08`、`+0800`、`+08:00:00`、逗号小数、7/9 位小数截断、`2024-W01-1T...`、`T`/空格分隔、纯日期、naive 拒绝等 19 种其余形态一致。）
- 端到端复现：
  1) `create` 的 `sources=[{available_at:...}]`：`z`/`2024-04-01Z`/`2024-04-01+08:00` → Python `create_episode` 抛 `ValueError: Evidence requires an ISO date or timezone-aware timestamp`（不创建）；Rust 创建成功并出现在 `search` 结果（`2024-04-01Z` 被当成当日 00:00+08:00，而非日末，改变可得时点）。`"2024-04-01 10:00:00 +08:00"` 反向：Python 创建成功，Rust 创建失败。
  2) `trajectory.assess_episode`：step `as_of`、工具 `as_of`、evidence `available_at` 为 `2024-04-01T10:00:00z` 或 `2024-04-01Z` 时，Python `time_isolated=False` 并给 3 条缺口（决策时钟缺失/工具缺时钟/证据缺可得时间）；Rust `time_isolated=True`、无缺口。
- 影响：`--source-packet` 用户来源包（外部时间文本常见 `...Z`、带空格偏移）可能被 Python 拒绝而 Rust 接受，或反之被 Rust 误拒；跨语言读写同一 episode store 时，Rust 写入的上述时间戳会让 Python 的 `search/decide/assess` 行为不同。PORT-NOTES 已列"obscure fromisoformat forms"限制，但上述 5 种中 `... +08:00`、`z`、日期+偏移都是完整格式变体，且方向包含 Rust 误拒合法输入，不只是"少支持冷门形态"。
- 建议 case：`source_timestamp_forms`（5 种 × create+search）、`assess_timestamp_forms`（step/tool/evidence 各 1 种）；可复现脚本见复审留档 `%TEMP%\probe_time.py`、`%TEMP%\probe_cases.py`。

### F3 [P1/P2] 仅 Rust 读取 `QAGENT_EPISODE_SOURCES`，默认资料包随环境变量漂移
- 位置：`src/episode.rs:250-273`（`default_sources_path` 先读 `QAGENT_EPISODE_SOURCES`）；原 Python 全仓（`src/`、`tests/`、`docs/`）**无此变量**（已 grep 确认），`episode.py:136-143` 只读固定 `knowledge/episode_pilot_sources.json`。PORT-NOTES 将它写成已保留的 Python 语义，与事实不符。
- 复现：环境设 `QAGENT_EPISODE_SOURCES=<单来源 JSON>`，`create` 不传 `sources`（等价 `--source-packet` 缺省的默认资料包），`search query="" limit=8`：Python `source_ids=['sse_holidays_2024', ...]`；Rust `source_ids=['envonly']`。`snapshot` 与 `snapshot_id` 因此不同。
- 影响：任何用户/CI 环境中残留该变量时，`episode create` 与 Python 不等价且静默换证据包；差分未设该变量所以录不到。
- 建议：删除该环境变量分支（按原行为固定路径），或作为显式产品决策记录并同步文档/测试；差分增加"带该变量"的用例断言忽略。

### F4 [P1/P2] `export_episode` 失败路径错误类/文案不等价（`episode export` 已接 app）
- 位置：`src/runner.rs:207-228`（`create_dir_all`/`atomic_replace` 经 `PaperError::os_error` → `OSError`）；`src/qagent/episode_runner.py:66-78` + `memory._atomic_write` 抛原生 `FileExistsError`/`PermissionError`/`OSError`。
- 复现：home 下把 `episode_exports` 建为普通文件后 `export_episode`：
  - Python：`FileExistsError: [WinError 183] 当文件已存在时，无法创建该文件。: '<home>\\episode_exports'`
  - Rust：`OSError: 当文件已存在时，无法创建该文件。 (os error 183)`
  - CLI 口径（`src/qagent/cli.py:249` 用 `type(exc).__name__` 规则，app `rust/app/src/units/episode.rs:60-70` `error_detail` 对非 ValueError/FileNotFoundError 打类名）：Python 打印 `错误: FileExistsError`；Rust 打印 `错误: OSError`。权限错误在 Python 是 `PermissionError`，Rust 同样塌缩成 `OSError`。
- 影响：已接线 `episode export` 的失败分支不是"错误按原文"（ADR-002）；golden 只覆盖成功路径。
- 建议 case：`export_blocked`（在 home 预置同名文件/只读目录），至少断言错误类名；修法是把 `std::io::ErrorKind` 映射成 Python 的 `FileExistsError/PermissionError/OSError` 及平台原始文案（或由 app 层按 `io::ErrorKind` 还原类名）。

### F5 [P2] `_position` 对列表型持仓/缺字段行的 0 值语义不同（`trajectory` 公共 API）
- 位置：`src/trajectory.rs:158-217`；Python `src/qagent/trajectory.py:51-77`。Python 在 `positions` 为 list 且找不到该 symbol 时 `row={}` → `quantity=row.get("quantity", 0)=0` → `(0.0, None)`；`positions[symbol]` 为 dict 但缺 `quantity` 键时同样是 `(0.0, None)`。Rust 均返回 `(None, None)`。
- 复现（`assess_episode`）：
  - A：`portfolio_before={"positions":[{"symbol":"510300","quantity":100}],"actual_weights":{"510300":0.5}}`，decision `sell 159915 target 0`，`symbols=["510300","159915"]`。Python `decisions_valid=False`，缺口含 `步骤 s1 的公开决策契约不完整：action: no position to manage`；Rust `decisions_valid=True`，无该缺口。
  - B：`portfolio_before={"positions":{"510300":{"symbol":"510300","weight":0.5}}}`，decision `sell 510300 target 0`：同样 Python 拒绝、Rust 接受。
  - 同源：`final_position_flat` 用 `_position(...)[0]==0`；列表持仓缺某 symbol 时 Python 视为空仓平（True），Rust `None==0` 为 False。
- 影响：`trajectory.py` 文档化的 `assess_episode`/`validate_decision` 公共契约（含 list 持仓、dict 行）不等价；本引擎持久化状态持仓恒为 `{symbol: "数量"}` 字符串 dict，故 `episode assess` 读自身轨迹与运行时 `validate_decision(portfolio=initial.account)` 不受影响，属于公共 API/外部轨迹边界。
- 建议：Rust `position()` 在 list 未命中与 dict 行缺 `quantity` 时返回 `(Some(0.0), ...)`；差分加 `trajectory_list_positions` 用例（A/B + 列表缺 symbol 的 final flat）。

### F6 [P3] `render_episode` 缺 `opportunity` 键时输出 `null` 而非 `{}`
- 位置：`src/trajectory.rs:1232`（`unwrap_or(&Json::Null)`）vs `trajectory.py:396`（`trajectory.get("opportunity", {})`）。`result`/`program_result` 的缺省两处都是 `{}`，仅 opportunity 不一致。
- 复现：`{"episode_id":"e"*32,"sample_origin":"synthetic_test","steps":[]}` → Python "## 机会发现\n\n{}\n"；Rust "## 机会发现\n\nnull\n"。持久化 episode 轨迹恒有 `opportunity`，仅外部/半成品轨迹触发。建议改 `Object([])` 并加 render 缺省用例。

### F7 [P3] `review_projection` 引用来源缺 `content` 且无 `facts` 时默认 `{}` 而非 `""`
- 位置：`src/runtime.rs:1020-1024`（`unwrap_or_else(empty_object)`）vs `episode_runtime.py:218-219`（`source.get("content", "")`）。
- 复现：step `evidence=[{"source_id":"cit","title":"t","url":"u","available_at":"..."}]`、decision `evidence_ids=["cit"]` → cited_sources 中 Python `"content": ""`，Rust `"content": {}`。本引擎 `_source_snapshot` 恒补 `content`，持久化路径不触发；仅公共 `review_projection` 输入。建议默认改为 `Json::Str("")`。

### F8 [P3] Python `str.strip()` 与 Rust `trim()` 的空白字符集差异（U+001C–U+001F）
- 位置：`src/trajectory.rs:81`、`src/episode.rs:155/163/1098`（`trim`）；Python `trajectory.py:27`、`episode.py:185-187/457`。
- 复现：`reasoning_summary="\u001c"` 或 `hypothesis="\u001c"`：Python `validate_decision` 报 "expected nonempty text…"；Rust 接受并原样返回。`create_episode(opportunity={"event":"\u001c","hypothesis":"h"})`：Python 报 `Opportunity requires an event, trigger or observation`；Rust 创建成功。`U+0085`/`U+00A0` 两边一致（均空白）。模型正常输出不会用这些控制符，属严格契约边界；若要等价需按 Python `str.isspace()` 集合裁剪或显式记录为 typed boundary。建议 case：`control_whitespace_opportunity_decision`。

### F9 [P2，已声明] 检索用 `to_lowercase` 而非 `casefold`
- 位置：`src/episode.rs:996-998` vs `episode.py:434`；PORT-NOTES 已声明。实测来源 `title="Straße"`、`content="die Straße ist lang"`，`search query="STRASSE"` 或 `"ss"`：Python 命中 1 条，Rust 0 条（`ß` 不折叠为 `ss`）。只影响检索召回，不影响证据可得时点/白名单。建议要么实现最小 `casefold`（至少 `ß→ss`、`İ` 等），要么在差分加 `search_casefold` 并明确保留为 known-limit（不得写成 259/259 等价域外的"完整等价"）。

### F10 接线/适配缺口（不是单点代码差异，但直接影响"是否建议接线"）
1. **Runner 丢失 `client`/`model`/`on_progress` 透传**：Python `episode_runner.py:24-36,45,55` 把 `client/model/on_progress/stream` 全部传给 `run_research`；Rust `RunOptions`/`RunRequest`（`runner.rs:44-51`）没有 `client/model`，`on_progress` 只用于 `episode_decision` 回调（`runner.rs:127-144`），不会传给后端。`episode run --stream` 的 agent 逐工具进度事件会丢失，且显式 `client`/`model` 只能靠 app 闭包另行捕获（接口未表达）。建议给 `RunRequest` 增加 `model: Option<String>`/回调，或明确由 app adapter 持有并文档化；`episode run` 接线前补对照。
2. **`DataClientProvider.clock` 未使用**：`provider.rs:124-133` 存了 `clock` 但两个方法都不用；`create_episode` 的 `options.clock` 另传。生产同用 `SystemClock` 无害，但确定性测试/固定时钟接线必须两处同源，否则 `_today()`/`created_at`（由 options.clock）与 provider 取数时钟可能不一致。
3. **默认资料包与协议文件的部署路径**：`episode.rs:250-273` 依赖 `CARGO_MANIFEST_DIR` 相对路径或 cwd 的 `src/qagent/knowledge/episode_pilot_sources.json`；纯 Rust 安装包没有源码树时默认 `episode create` 会报"archive unavailable"，除非设置 `QAGENT_EPISODE_SOURCES`（又引入 F3 差异）。协议 `load_protocol` 由 app 传路径，同样需把 `expert_protocol.json` 随包或走稳定资源定位。接线前必须定资源解析策略并加安装态测试。
4. **`load_protocol` 与 `expert._read_json` 不等价**（`runtime.rs:1236-1245` vs `expert.py:17-28,72-79`）：文件缺失时 Python 抛 `FileNotFoundError`（`get_trading_framework` 未包），Rust 报 `ValueError: 研究资料不是有效 UTF-8 JSON`；Rust 未校验 `schema_version == 1` 及 dict 形态（Python 报 `研究资料版本无效`）。协议静态正常时无影响，但 `make_context` 接线的错误路径不等价。另：`make_context` 的 `home` 需与 Python `store.home` 同为 `QAGENT_HOME` 解析后的绝对路径（`cli.py:214`），app 若传未解析路径会让 `context["home"]` 与后续路径不同。
5. **未接线范围**：`rust/app/src/units/episode.rs` 只接 `status/export/assess`；`create/run`、`run_episode`、agent `EpisodeBridge` 尚未接。bridge 的字段顺序/类型保留依赖 `qagent-agent` 的 `serde_json` `preserve_order`+`arbitrary_precision`（已核对两 feature 均已开启，✓）；但 `bridge::*` 尚未被真实 agent 循环运行验证（见未覆盖）。

## 未覆盖 / 风险清单（不要据此宣称等价）

- `DataClientProvider` 真实 AKShare/Tencent 取数、日历错误类/文案、分页/重试/异常映射；默认资料包在"安装态二进制"的解析；`QAGENT_EPISODE_SOURCES` 仅做了存在性对照。
- 锁：`Episode is busy` 5 s 超时、跨进程持有（`LockFileEx`/`flock`）未跑；只验证了进程内两线程/差分并发（Rust 另有进程内 Mutex 门，Python 无，跨进程语义靠 OS 锁）；锁文件为目录/硬链接等异常形态未对照。
- `os.replace` 失败注入（状态/导出原子替换失败后的回滚与临时文件清理）；50MB/2MB/32KB 上限的磁盘满/截断边界；`_load` 在超大数字/非 UTF-8/重复键 JSON 下的行为。
- 畸形但重算摘要的状态：`_load` 不校验 `execution_dates ⊆ snapshot.dates` 等语义；**Rust 存在 panic 面**（如 `review_episode` 对 `execution_dates=[]` 的已完成状态：`episode.rs` 基线 `execution_dates[0]` 越界；`initial_index` 为 0 时 `dates[index-1]` usize 下溢；`index-61` 同理），Python 是 `IndexError`/负下标回绕。正常引擎写出的状态不可达，属 PORT-NOTES 已声明的"malformed-but-rehashed"边界，但 panic 比 Python 异常更不可接受，建议 `_load` 校验或改用 `checked_sub`。
- Decimal 未穷举：仅 30 组随机 + 既有 259 场景；未覆盖 28 位有效数字舍入边界、恰好 1e-12 份额边界、极端 exponent（如 `valid` 价格 1e±20）、`-0`、多至 5 标的的反事实；`rank_momentum` 并列/全负/单标的/`top_k` 极大等边界。
- `py_eq` 在超大整数 vs 浮点上的精度：`10**23 == 1e23` Python 为 False（不相等），Rust 把 int 解析成 f64 后为 True；只影响 `save_episode_review`/`attach_episode_audit` 的不可变比较（如模型或工具账本里出现 >2^53 的整数与对应浮点），极边缘；`True==1` 等已覆盖。
- 真实 agent/SSE/记忆/工具缓存/`run_research` 错误包装；`episode run --stream` 的进度事件；`episode create` 的 `store.create_run` 记录（app 未接线）；真实模型/真实行情端到端一律未验证。
- 未跑全量 `differential.py` 以复核 259/259 与 golden stale=0（只跑了 Rust golden 测试与自定义 case）；MAP/PORT-NOTES 的 259/259 数字未被我独立复算。

## 建议补的差分 case（优先级顺序）

1. `review_projection_utf8_boundary`：中文 1-step 投影 49k 字符/145k 字节（F1）；再加 110k 字符边界两侧。
2. `source_timestamp_forms` + `assess_timestamp_forms`：F2 表中 5 形态（create+search、step/tool/evidence 各一）。
3. `default_archive_env_ignore`：带 `QAGENT_EPISODE_SOURCES` 运行，断言与无变量结果一致（F3）。
4. `export_blocked`：`episode_exports` 为普通文件/只读目录，断言错误类名与消息（F4）。
5. `trajectory_list_positions`：F5 的 A/B 与列表持仓 final flat。
6. `control_whitespace`（F8）、`render_missing_opportunity`（F6）、`projection_missing_content`（F7）。
7. `search_casefold`（F9，作为 known-limit 或修复验收）。

## 是否建议接线

- **`episode status` / `episode assess`**：**可保留现有接线**。落盘轨迹的持仓恒为字符串 dict、时间戳来自自身快照/引擎日期，F2/F5–F8 在正常路径不可达；`status` 无时间解析。建议补一条"损坏轨迹/外部导入轨迹"的 app 级错误路径测试。
- **`episode export`**：成功路径已对齐（相对/绝对 home 路径实测一致），但 **F4 未修前不要宣称失败路径按原文**；建议修 `io::Error` 类映射后再视为完成接线。
- **`episode create`**：**先修 F2（时间戳校验/可得时点）与 F3（环境变量）**；再补安装态资料包路径与 provider 真适配/日历错误对照；之后才接 app。当前 `create` 仍走 Python 回退是安全的。
- **`episode run` + `run_episode` + agent bridge**：**不建议按现状接线**。先修 F1（否则中文长复盘直接失败）、补 `client/model/on_progress` 透传（F10.1）并用真实 agent 循环（假模型+离线 SSE/工具）做一次端到端对照，再决定接线；在此之前保持 Python 回退，不要用录制脚本循环替代真实 agent 验证。

## 复审留档（临时，位于 `%TEMP%`，非仓库文件）

- `C:\Users\29185\AppData\Local\Temp\ep-probe\`：仅依赖 `qagent-episode` 路径、直接调用公开 API 的探针（`time/assess/render/validate/projection/decide/observe/review/trajectory/export/search/analyze/attach/set_opportunity`）。
- `%TEMP%\probe_time.py`、`probe_traj.py`、`probe_cases.py`、`probe_misc.py`、`fuzz_episode.py`：上表各复现脚本；`fuzz_episode.py` 的 `1..31` 30 组随机对照 0 差异，差异留存目录 `%TEMP%\fuzz_work\`。
