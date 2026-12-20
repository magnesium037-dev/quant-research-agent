# `rust/qagent-paper` 独立复审报告

复审对象：`rust/qagent-paper`（`src/qagent/paper.py` + `paper_runner.py` 的直接端口）。
复审时间：2026-12-20 18:39–19:40（Windows x64，离线）。本报告只新增本文件，未改源码、tests、fixtures、golden、MAP 或原 Python，未 commit/push。

## 0. 结论（是否建议接线）

**不建议把 `qagent-paper` 作为唯一实现/生产默认直接接线；可以保留已接线的本地状态路径（`list/status/step/export`）但必须保留 Python 回退，先修完 P0/P1 再扩大范围。`paper create`（真实数据源）与 `paper run`（真实 agent）继续走 Python。**

- 正常路径质量高：现有 147/147 差分与 golden 字节一致；本次新增的周末日历、跨年、1250 会话边界、现金/费用/40 位上下文/长小数、Python↔Rust 状态互读、跨进程锁等正常输入全部一致；Decimal 随机 fuzz 0 差异。
- 但本次发现两类会破坏真实互操作/状态的实质差异：
  1. **qagent-core 浮点格式化与 CPython 不一致会让状态 SHA-256 重算失败**：含并列最短表示浮点（如 `971153242725972.25`）的快照，Python 创建的 state 被 Rust 判为 `Paper session unavailable or invalid`，反向亦然（`list` 也漏掉）。复审期间另一 agent 正在修 `rust/qagent-core/src/pyjson.rs`；**修复后的工作树**已通过 37,691 个 f64 比对、tie 状态可互读，且 `cargo test` 33/33、差分 147/147、golden 一致；但 `rust/app/target/debug/qagent.exe` 仍是 18:50 旧构建，需重建并提交固定版本。
  2. **极端但合法的价格（如 1e308）产生非有限浮点**：Python 在 `_save(..., allow_nan=False)` 前失败且不落盘；Rust 把 `Infinity` 写进状态文件（非严格 JSON），返回成功，之后自己的 `_load` 也读不回来。必须改为与 Python 一样拒绝非有限值并保持状态不变。

## 1. 基线与复审期间的环境变化

- 复审起点：仓库 HEAD `3ff7ff4`；`rust/qagent-paper` 23 个非 target 文件；`PORT-NOTES.md` 声明未接 app，但 `rust/MAP.md` 与 `rust/app` 已实际接线（`paper list/status/export/create/step`；`run` 回退 Python）。
- 基线实测（18:44，旧二进制）：`cargo test --offline` **33 passed / 0 failed**；`tests/differential.py` **14 场景 / 147 行 / 147 字节一致 / 121 条断言 / golden 1,654,861 字节且一致**。
- **并发修改告警**：复审期间工作区有多个 crate 被其他 agent 并发修改（`rust/qagent-core/src/pyjson.rs` 于 18:51、18:55；`rust/qagent-data/src/time.rs` 等随后也有大改动，均未提交）。本报告所有差异均基于 **HEAD `3ff7ff4` / 旧构建**（`paper-driver.exe` 16:46、`qagent.exe` 18:50 及 19:00 前后的探针）；其中 R1（pyjson）在 19:35 用工作树修复重跑：`cargo test` **33/33**、重建 `paper-driver` 后差分 **147/147、golden 一致**；qagent-data `time.rs` 工作树已出现对 R4 各形态的修复，但本报告未用该修复重跑 `date_edges`。`qagent.exe` 未重建，仍是旧构建。**所有“工作树已修/未修”结论在提交前都应以重建后重跑为准。**
- 额外探针（均在仓库外 `E:\Users\Desktop\qa\paper-review-probe`；复用 `rust/qagent-paper/target` 构建探针二进制，未改源码）：
  - `fuzz_decimal.py`：7,200 组随机 Decimal 算术 + 800 转 float + 800 比较 + 1,200 组 parse，实测 9,412 用例。
  - `fuzz_repr.py`：37,691 个 f64 的 CPython `repr` 对照（旧/新格式化器）。
  - `compare_fixture.py` + `fixtures_probe1.json` / `fixtures_weekend.json` / `fixtures_cross_year.json` / `fixtures_session_bound.json`：新场景差分（不写 golden、不改仓库 fixtures）。
  - `price_probe.py`：Python 用任意合成价建状态，Python CLI 与 `rust/app` CLI 在副本上跑同一命令并比较 stdout/stderr/退出码/state 字节/export/文件列表。
  - `state_probe.py`：重哈希/手工 state 的互操作对照。
  - `create_interop.py` + `create_probe`：Rust 直接 `create_session` 创建状态，Python/旧 Rust app 读取。
  - `lock_probe.py` + `hold_py.py` + `lock_probe`：Python `_locked` 与 Rust OS 字节锁的跨进程互操作。
- 本报告未覆盖项见 §4；不要把 §2 的通过项外推为全量证明。

## 2. 复审验证过的可信范围（通过）

1. **现有 golden/differential**：14 场景 147 行逐字节一致；121 条原测试断言；`differential.py` 的 golden 由 Python 生成，Rust 侧无 Python 依赖。
2. **录制未覆盖的新输入（差分 0 差异）**：
   - 周末日历（214 个自然日，`weekly_schedule` 产生周五→周六配对；连续 8 步到周六执行 `rebalance`、随后周日/周一 `wait`，含状态与轨迹）。
   - 跨年周（2021-12-31 → 2022-01-03，含 60 日预热与 6 步推进）。
   - 会话数边界：1250 个交易日接受、1251 拒绝；`end == today` 排除今天、`end == today-1`、`start == today`；六年后界 2196 天通过该检查进入日历检查、2197 天报六年后界；`end < start`。
   - `initial_cash`：整数/浮点/布尔/null/`10**30`/`10**40`/`0.0`/`-0.0`/`1e-7`/`1e-320`；字符串 `"100000"`、`"100000.0"`、`"1e5"`、`" 100000 "`、`"1_000"`、`"+100"`、`".5"`、`"5."`、`"1__0"`、`"0_0.0_1"`、`"123.4500"`、`"1e9"`、`"1E+9"`、`"1e1000000000"` 等；状态文件字节与 `initial_cash` 指数保留一致。
   - `date` 常见非法/边界：`20240101`、`2024-1-1`、`2024-13-01`、`2024-00-01`、`2024-02-30`、`0000-01-01`、`2024-001`、`2024-01-01T00:00:00`、前后空格、`2024W1`、`2024011`；`0001-01-01`、`9999-12-31` 走日历/范围错误。
   - `paper_runner` 正常域：`steps` 0/151/`True`/`1.5`/`10**20`/`-1`/`"2"`/`None` 均在 I/O 前拒绝；无 status/无 reply 的 `StopIteration` 传播；`completed` 短路；`partial` 计数后停止；`before/after` 缺失/相等/变化、`last_step.advanced` 缺省/0/`"false"`、`generation` 缺省/错误 `run_id`、非字符串 `run_id` 等（正常形状与多数异常形状）行为一致；`status_calls` 计数一致。
   - `Decimal` 算术：2,500 组随机 `add/sub/mul/div`（prec 28/40）、1,200 组 `quantize(..., ROUND_DOWN)`（exp -12/-10/-2/0/2/-15）、800 组 `float()`、800 组比较，与真实 Python `decimal` **0 不一致**（含零符号、取消、指数对齐、进位、精确商 preferred exponent、半偶数舍入）。仅 `parse` 的指数下划线/超 i32 指数差异见 R3。
3. **任意合成价下的 Python 状态 → Rust 执行（CLI 级，0 差异）**：
   - 极小开盘价 1e-25 触发 40 位 `quantize` InvalidOperation → 双方 `failed` 行、候选丢弃、状态不变。
   - 小开盘价 1e-6（数量约 1e11，12 位小数）成交、费用、账户、后续步与状态字节一致。
   - 10 只标的各带 15–17 位有效数字长价、0.1/0.2/0.3 等，`initial_cash="123.4500"`：基准买入全部 10 只、费用求和、40 位上下文、`partial_or_unfilled`、状态字节与导出一致。
   - `initial_cash` 为 `"1.000000000000000000001e-9"`、`"1e9"`、`"123.4500"`：状态字符串、指数形式、后续成交一致。
   - 多步含 1/3、舍入边界价与回撤：一致。
4. **真实状态互操作（正常域）**：
   - Rust `create_probe` 创建 `initial_cash=100000`、普通价格状态；Python CLI 与旧 Rust app 对 `status`/`list`/`step execute`/`status`/`export` 输出、退出码、state 字节、export 内容完全一致。
   - Python 创建的正常/极端运算状态（除 R1/R2 触发项）被 Rust 读取、步进后状态字节一致。
5. **跨进程锁（Windows，实际多进程）**：
   - Python 持锁 2s → Rust `paper step` 等待约 2.06s 后成功（`cursor=1`，`traj=1`）；Rust 持锁 2s → Python `paper step` 等待约 2.56s 后成功；锁协议双向可见。
   - 持锁 7s 时：Python 持锁 → Rust 与 Python waiter 均约 5s 后 `错误: TimeoutError`、退出 1、状态不变（`cursor=0`）；Rust 持锁 8s → Python waiter 6.72s 后 `错误: TimeoutError`、状态不变（含 Python 启动耗时；截止时间从 `_locked` 开始算）。
   - 混合并发（Python + Rust 各 step 一次）3 轮：均成功且 `completed_steps` 为 (1,2)，最终 `cursor=2`、`trajectory=2`；两个 Rust 进程并发 2 轮同样 (1,2)/`cursor=2`。原子写后无 `.tmp` 残留。
6. **provider 选源的水位**：`FixtureProvider` 下 akshare / tencent 的 10 次调用参数（symbol/start/end/adjust/source）、日历调用次数、`source` 字符串（`AKShare/fund_etf_hist_em`、`Tencent Finance/fqkline/hfqday` + `AKShare/tool_trade_date_hist_sina`）、metadata source、失败符号错误折叠均与 Python 一致；`qagent-data` 的 `SOURCE_HISTORY`/`SOURCE_TENCENT_HISTORY` 常量与 Python 相同。
7. **CLI 正常形状**：`paper status/list/step/export`（app 已声明形状）在正常状态上的 stdout/stderr/退出码/state/export 文件与 Python 一致；app 对未声明形状（多余位置参数、缩写、`--` 等）回退 Python argparse。`paper run` 由 app 留给 Python。

## 3. 确认差异（可复现；按严重度）

### R1（P0，互操作/状态摘要）浮点最短表示 tie 导致 snapshot SHA-256 不一致，状态不可互读

- 根因：HEAD `qagent-core::format_python_float` 用 `format!("{value:e}")` 取最短数字，对最短十进制并列值取错末位（CPython 取偶）。例：`971153242725972.25`，CPython `repr` 为 `971153242725972.2`，旧 Rust 为 `971153242725972.3`。
- 实测（旧二进制）：
  - Python 创建含该价的快照（序列化为 `.2`，摘要按 `.2` 计算）→ Rust `status/step/export` 均 `错误: Paper session unavailable or invalid`、退出 1，`paper list` 返回 `[]`；Python 正常 `status/step/export`，`step` 成交并推进。
  - Rust `create_probe`（旧格式化器语义）创建同价状态 → Python 读不了（摘要按 `.2` 重算，与存储摘要不符）。
  - 37,691 个 f64 随机/结构化对照：旧实现 7 个不一致（全部幅度 ≥ 9.6e13）：`-1274173902622717.2`（Rust `.3`）、`96522918098731.12`（`.13`）、`1015760201120241.2`、`171271563862778.12`、`-1123733762337138.2`、`1722935127840000.2`、`-2177230000000000.2`。
- 复核修复：工作树 18:55 版本（`serde_json` shortest + CPython 布局）在上述 37,691 值上 **0 不一致**；`create_probe` 用新库创建 tie 状态后 Python 可 `status/step/export`；旧 `qagent.exe` 因未重建仍失败。重建后的 `paper-driver` 上 147/147、golden 一致、`cargo test` 33/33。
- 影响：真实 ETF 价格通常远低于 1e14，生产频率低；但合成/注入价、未来高价标的、测试数据都会命中，且一旦命中即整份状态不可读（非单字段差异），违反直接端口与状态互读口径。
- 复现：`price_probe.py` 的 `tie_float`；`create_interop.py` 的 `tie`。建议 case：`paper_float_repr_tie_interop`（含 Python 建→Rust 读、Rust 建→Python 读、list/status/step/export），并在 qagent-core 修复提交后加入差分/单测；同时确认 `qagent.exe`、`paper-driver`、golden 全部用固定版本重建。

### R2（P1，极端值/原子性/严格 JSON）非有限浮点被写入状态并返回成功

- 触发：帧数据全部有限且 `validate_frame` 接受，但某日开盘/收盘为 `1e308`；首步 `execute` 在正常价买入后，第二步 `hold` 在 1e308 开盘重估，`equity` 的 Decimal 为约 8.14e311，`float(Decimal)` 溢出为 `inf`。
- Python：`step_session` 在 `_account_view` 得到 `inf`，`_save` 的 `_encoded(..., allow_nan=False)` 抛 `ValueError("Out of range float values are not JSON compliant: inf")`；CLI 退出 1，stderr `错误: Out of range float values are not JSON compliant: inf`，状态文件保持第一步后内容（`cursor=1`），`status` 正常。
- Rust（旧 `qagent.exe`）：`paper step hold` 退出 0，stdout 输出含裸 `Infinity` 的 JSON；状态文件被写成 43,228 字节（Python 34,202），含 `Infinity` 且 `peak_equity` 为 `...E+311`；随后 `status/list/export` 全部 `错误: Paper session unavailable or invalid` / `[]`，状态已损坏且无法自读。
- 代码定位：`state.rs` 的 `account_view`/`public`/`step` 未拦截 `to_f64()` 非有限；`json.rs` 的 `format_python_float` 对非有限返回 `NaN`/`Infinity`，`_save`/`canonical` 不拒绝；`cli.rs::clean` 解析失败时 `unwrap_or_else(|_| value.clone())` 回退到未清理原值。
- 影响：只由极端但合法的合成价触发，不是常规行情；但会导致状态静默损坏与“Python 报错/不落盘 vs Rust 成功/落盘”的方向性差异。
- 复现：`price_probe.py` 的 `extreme_mark`。建议 case：`paper_extreme_equity_nonfinite`（要求：保存前拒绝非有限、错误文本与 Python 一致、状态不变、后续 status 正常；同时检查 `clean` 不回退泄露）。

### R3（P1，direct API 边界）`initial_cash` 字符串的 Decimal 指数形式

- Python `Decimal(str)` 接受指数下划线 `"1e_2"`→100、`"1e-2_0"`→1E-20；也接受超出 i32 的指数 `"1e999999999999"`、`"1e-999999999999"`、`"0e999999999999"` 等（构造成功，随后范围判断/状态字符串）。
- Rust `Dec::parse`：指数部分 `parse::<i32>()` 且不跳过下划线 → `Expected a finite number`。
- 实测 `cash_edges`：op28 `"1e999999999999"`、op29 `"1e-999999999999"`、op36 `"1e_2"`、op38 `"1e-2_0"` 不一致；`"0e999999999999"` 同理（parse 探针 8 例）。
- 影响：CLI 的 `--initial-cash` 经 `float` 传入，不会命中；但 `CashValue::Str` 是公开类型且 driver 支持，属 direct API 边界；修复成本低（指数解析容忍 `_`，或明确拒绝并记录 typed 边界）。
- 建议 case：`initial_cash_string_exponent_forms`。

### R4（P1/P2，日期解析，依赖 `qagent-data::parse_py_date`）ISO 周日期/边界文本不一致

> **基线说明**：以下为 HEAD/旧构建实测。复审期间工作树 `rust/qagent-data/src/time.rs` 已被并发修改：新实现已加入 7 字符周日期、`YYYYWww`、weekday 1..=7、年 10000 的 `year ... is out of range` 文本与跨年周计算，看起来针对本表各形态做了修复；**但本报告未用该工作树重跑 `date_edges`**，提交前应重建 driver 后复跑并把这组 case 固化。若已修，R4 可降为“已修待复核”；若未采纳，保留为 P1。

实测 `date_edges`：

| 输入 | Python 3.12 `date.fromisoformat` + `paper` | Rust `parse_py_date` + `paper` |
|---|---|---|
| `2024-W01`、`2024W01`（7 字符周日期） | 接受（周一）→ `Dates must use YYYY-MM-DD` | `Invalid isoformat string: '2024-W01'` |
| `2026-W01-1`（周 1 跨到上一年 2025-12-29） | 接受 → `Dates must use YYYY-MM-DD` | `Invalid isoformat string`（`date.year() != year` 误拒） |
| `2019-W01-1`、`2025-W01-1` 同类 | 接受 | 拒绝 |
| `2024-W01-9` | `Invalid isoformat string: '2024-W01-9'` | `parse_week_date` 允许 weekday 1..=9，算出日期 → `Dates must use YYYY-MM-DD` |
| `9999-W52-7` | `year 10000 is out of range` | `Invalid isoformat string: '9999-W52-7'` |
| `9999-W52-1` | 接受 → `Dates must use YYYY-MM-DD` | `Invalid isoformat string`（`next_jan4` 年 10000 失败） |

- 影响：真实数据源日期通常为 `YYYY-MM-DD`；但 `start`/`end` 是 CLI/API 公开输入，错误文本精确性属 ADR-002；修复在 `qagent-data` 的 `time.rs` 更合适（7 字符周、跨年周、weekday=9、年 10000 边界）。
- 建议 case：`paper_date_iso_week_forms`（覆盖上表 6 类 + 已有 `20240101` 等）。

### R5（P2，runner 的 mock/typed 边界）异常 mock 形状行为分叉

`runner_edges` 实测（真实 `status_session`/`run_research` 不会产生这些形状）：

- `observation: null` / `[]`：Python 抛 `AttributeError: 'NoneType'/'list' object has no attribute 'get'`；Rust 把缺失当“未变化”，返回 `partial` 结果。
- `last_step: [1]`：Python `AttributeError: 'list' object has no attribute 'get'`；Rust 视为无 `advanced`/`generation`，计 1 步。
- `generation.run_id` 为数字（`5`）且 reply `run_id` 为 `5`：Python `5 == 5` 判为本人推进；Rust `ResearchReply.run_id: String` 在 driver 被强制成 `""`，判为未推进；`generation.run_id` 为 `"5"` 时相反。
- reply 缺 `status` 或 `statuses` 缺字段：Python `KeyError`；Rust 取默认 `""` 继续。
- 影响：`RunnerBackend` 的 typed `ResearchReply`/`status_session -> Json` 契约使真实后端不会产生这些；但差分 driver 直接把任意 JSON 当 status/reply，属于未约定的 mock 域。建议：明确 `RunnerBackend` 的 typed 约束并记录为 typed 边界（或在 ScriptedBackend/driver 拒绝非对象/非字符串字段），不要把这类 case 直接录进 golden 而不决定语义。

### R6（P2，Windows `list_sessions` 扩展名大小写）

- Python `folder.glob("*.json")` 在 Windows 上大小写不敏感，匹配 `<32hex>.JSON`；`path.stem` 仍为小写 hex，`_load` 通过，列表包含该会话。
- Rust `list_state_files` 用 `name.ends_with(".json")`（大小写敏感）跳过；`status`/`export` 因 Windows 文件系统大小写不敏感仍可读同一文件。
- 实测 `dot_json_ext`：Python `list` 返回该会话，Rust `list` 返回 `[]`。
- 建议：扩展名比较用 `eq_ignore_ascii_case`（或按平台规则）；case `paper_list_uppercase_extension`。

### R7（P2，重哈希/手工状态互操作）Rust `_load` 比 Python 严格，多处“Python 成功/Rust unavailable”或重写丢失字段

以下均为手工改 state 并重算 `snapshot_id`（`state_probe.py`）；正常 `create_session` 不产生这些形状，`PORT-NOTES` 已声明为 typed 载入边界，但若要与旧 Python 状态、手工修复/迁移状态互操作，需要决策：

| 手工 state | Python CLI | Rust CLI / state |
|---|---|---|
| 快照价格行 4 列（删 Volume） | `status/step` 成功（4 列 bars，`_execute` 仍可用 Open/Close） | `unavailable or invalid` |
| 快照价格行 6 列（多 1 列） | 成功（`zip` 截断为 5 列） | `unavailable or invalid` |
| 快照价格为整数 token（重哈希） | 成功；bars/轨迹输出 `12`，state 保留整数 | 可载入，但输出 `12.0`，`input`/`revealed_bars` 与 state 字节不同 |
| `initial_cash` 为数字 `100000` / `account.cash` 为数字 | `_decimal` 接受，成功 | `unavailable or invalid` |
| `trajectory` 含非对象行（`[1]`） | 成功（`last_step=1`）；`step` 也可用 | `unavailable or invalid` |
| 缺 `snapshot.source` | `_load` 通过，`_public` 抛 `KeyError` → CLI `错误: KeyError` | `unavailable or invalid` |
| 顶层额外 key / `account.positions` 额外 key | 成功；`step` 后原样保留额外字段 | 成功；`step` 重写 state 时**丢弃**额外字段 |
| `version` 为 `true` / `1.0` | 接受；`step` 后保留 `true`/`1.0` | 接受；`step` 后改写成 `1` |
| `trajectory` 行额外 key / `snapshot` 额外 key | 保留 | 保留（无差异） |

- 建议：至少修 §R6 与“整数价格输出为整数/保留未知顶层字段”这类无损项；严格拒绝畸形快照可以保留（避免回显未来数据），但应在文档与 MAP 中明确“不接受重哈希畸形 state”，并把这组 case 作为契约测试；不建议为追求绿色放松 digest/形状检查。

### R8（P2，`qagent-paper::cli` 直接入口的 argparse 差异；当前被 app 的回退屏蔽）

- `cli::parse_paper_args` 对多余位置参数（`paper status <id> extra`、`paper create ... extra`）忽略并成功，Python argparse 退出 2；错误文本不是 argparse usage；`parse_int_arg` 接受 `1_0`/空白等而 app 的 `validate` 只声明规范整数；`status -` 被 app 声明并进入 Rust（与 Python 的 ID 校验一致）。
- 当前 `rust/app` 对未声明形状返回 `None` 回退 Python，因此今天线上不暴露；若日后把 `qagent-paper::cli` 当完整前门，会重现。建议保留 app 的“只声明窄形状 + 回退”策略，或另行移植 argparse 行为并补 CLI 差分。
- 另：`clean` 在密钥含 `\`/`"` 等导致序列化转义时，Python `clean()` 会 `json.dumps` 后替换出非法 JSON 并抛 `JSONDecodeError`，Rust `Json::parse(...).unwrap_or_else(|_| value.clone())` 回退为**未脱敏**原值（潜在泄露）；未做真实 env 实测，建议补 `clean_secret_backslash` 用例并改为失败时报错而非回退原值。

### R9（P1/R2，继承自 `qagent-data` 的生产数据源风险；`paper create` 不应视为已验证）

`DataClientProvider` 把日历/历史直接委托给 `qagent-data`（其 `REVIEW.md` 已列出 P0/P1）。在 paper 层：
- 历史数据异常大多被 `create_session` 折叠为 `"{symbol}: paper history unavailable, incomplete, or invalid; no session created"`，所以“两侧都失败”的差异（D1/D2/D3/D10 等）在 paper 可见面消失；但**一边成功一边失败**或**取到的值不同**仍会造成 paper 级分叉：D16 `"1_0"` 文本（Python `to_numeric`→NaN→provider 报错→paper 符号错误；Rust 解析成 10.0→可能成功建会话）、D16 ragged 行（Python 可能成功、Rust 失败）、D11/Tencent 行/顺序/数值差异等。
- 日历错误不经符号折叠，直接冒泡到 CLI：`qagent-data` 的 D10（类名 ValueError vs KeyError）、D14/D15（日期/非归一化日历）及网络层（代理、TLS、超时、重定向）会改变 paper 的错误文本或成败；qagent-data 的 `SOURCE_*` 字符串与 Python 一致，正常 provider 元数据无差异。
- 本次离线未做真实 AKShare/Tencent 在线探测，也未做 `DataClient` 的 scripted 端到端；结论：在 qagent-data 的 P0 修复与在线探测前，`paper create` 继续保留 Python 回退，不要宣称生产数据层已验证。

## 4. 未覆盖 / 不可信声明

- 真实网络：`get_history`/`get_tencent_history`/`get_calendar` 的真实 HTTP、AKShare 包行为、代理/CA/重定向/超时/GBK/响应大小；`DataClientProvider` 仅做构造与常量核对，没有真实 DataClient 端到端（仅 `FixtureProvider` 与 `qagent-data REVIEW` 交叉引用）。
- 真实 agent：`paper run` 的真实 `run_research`、工具循环、SSE、`RunnerBackend` 真实状态/错误传播；app 当前 `paper run` 回退 Python。仅验证了 ScriptedBackend 与真实状态结构下的 runner 逻辑（runner_test + 本报告 runner_edges）。
- `paper create` 成功路径的 CLI/run history：`paper create` 离线无法走真实数据源；`cli_test.rs` 覆盖了 fixture 注入下的 create 成功/失败，但本报告未独立复现成功 create 的完整 CLI+SQLite 行对照；失败 create 的 run history 只在 crate 测试中覆盖。
- 文件系统/存储边界：权限拒绝、只读目录、磁盘满、`rename` 失败、50 MB 上限边界、UTF-8 BOM/非法 UTF-8、symlink/目录穿越、`~` home（direct API 与 CLI 的 expanduser 差异）、非 UTF-8 文件名、锁文件是目录等。
- 锁：仅 Windows 跨进程实测 + crate 内线程测试；Unix `flock` 分支未运行；`TimeoutError` 的 5s 精确边界受 Python 启动时间影响（实测 Rust holder 8s→Python 6.72s timeout，非差异；Python holder 7s 时若 Python 启动慢可能在释放后成功）。
- Decimal/数值：fuzz 仅覆盖随机指数 -20..20、系数 ≤42 位、prec 28/40；未覆盖次正规数、指数接近 i32/Emax、极长系数、除零/Overflow trap 组合、`quantize` precision 溢出以外的所有 invalid 情形；未做状态文件 fuzz/模糊测试。
- 性能/资源：未测 1250 步大状态、50MB 状态读写耗时/内存、长轨迹/大 limit 2,000。
- 修复状态：qagent-core `pyjson.rs` 的并发修复尚未提交；需由 lead 决定是否采纳并重建所有二进制、补 golden/单测；本报告未替其改文件。

## 5. 建议与建议 case

优先级：

1. **采纳/提交 qagent-core 浮点修复并重建**（`qagent.exe`、`paper-driver`、golden 回归）；把 tie 价格的 Python↔Rust 状态互读加入差分/契约测试。若不采纳，则 qagent-paper 不能宣称状态互操作。
2. **修非有限值**：在 `_save`/输出前拒绝 `NaN`/`Infinity`（至少 `load_state`→`step` 路径），失败文本对齐 Python 的 `Out of range float values are not JSON compliant: inf/nan`，并且不改变 state；保留 `clean` 不回退未脱敏值。补 `paper_extreme_equity_nonfinite`。
3. **复核 `parse_py_date`**：工作树 `qagent-data/src/time.rs` 已出现对 R4 各形态的修复（7 字符周、跨年周 1、weekday 1..=7、年 10000 错误文本）；用重建的 `paper-driver` 重跑 `date_edges`，通过则把 case 固化并降级 R4，未通过则交回 qagent-data owner。
4. **决定重哈希/手工状态契约**：推荐保留“结构不合法即 unavailable”，但修正无损差异（大小写扩展名、整数快照价格输出、保留未知顶层/额外字段）；至少把 §R7 表格变成文档化 case，避免未来再被当成“漏移植”或“随手改绿”。
5. **CLI**：继续依赖 `rust/app` 的窄形状声明 + Python 回退；若最终 lift 到纯 Rust 前门，再移植 argparse 行为与 CLI 差分（含多余参数、`--limit`/`--steps` 形态、错误文本）。
6. **`paper create`/`paper run`**：保留 Python 回退，直到 qagent-data 的 P0 修复与在线探测完成、真实 agent 适配器接线并验证；不要用本次离线差分给生产数据源背书。

建议新增 case（差分/单测，按优先级）：

- `paper_float_repr_tie_interop`（R1：`971153242725972.25` 等 7 个 tie 值；双向 state/list/status/step/export）
- `paper_extreme_equity_nonfinite`（R2：1e308 开盘；保存前拒绝、状态不变）
- `paper_date_iso_week_forms`（R4：7 字符周、跨年周 1、weekday 9、9999 边界）
- `initial_cash_string_exponent_forms`（R3：`"1e_2"`/`"1e-2_0"`/`"1e999999999999"`/`"0e999999999999"`）
- `paper_list_uppercase_extension`（R6）
- `paper_state_rehashed_contract`（R7：int 价格、row4/row6、numeric cash、traj 非对象、extra keys、version true/1.0、missing source）
- `paper_runner_mock_shape_contract`（R5：null/[] observation、list last_step、非字符串 run_id、缺 status）
- `clean_secret_backslash`（R8：env 密钥含 `\`/`"` 时脱敏失败处理）
- `paper_lock_cross_process`（Windows 互锁/5s 超时/混合并发；Unix 另行在 CI 跑）

## 6. 复现入口

仓库内（不联网）：

```powershell
$repo = 'E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022'
& 'F:\环境\rust\cargo\bin\cargo.exe' test --offline --manifest-path "$repo\rust\qagent-paper\Cargo.toml"
$env:PYTHONPATH = "$repo\src"; Set-Location $repo
& "$repo\.venv\Scripts\python.exe" rust\qagent-paper\tests\differential.py
```

本复审探针（仓库外，`E:\Users\Desktop\qa\paper-review-probe`）：

- `fuzz_decimal.py`：Decimal/parse/f64 对照（随机种子 20261220）。
- `fuzz_repr.py`：37,691 个 f64 的旧/新格式化器对照。
- `compare_fixture.py <fixture>`：`fixtures_probe1.json`（date/cash/runner 边界）、`fixtures_weekend.json`、`fixtures_cross_year.json`、`fixtures_session_bound.json`；用现成 `paper-driver`，不写 golden。
- `price_probe.py`：`tie_float`、`extreme_mark`、`tiny_open`、`small_open`、`long_prices`、`cash_tiny`、`cash_1e9`、`cash_frac`、`rounding` 的 Python CLI vs Rust app CLI 对照（工作目录 `tmp_price/`）。
- `state_probe.py`：`int_prices`、`row4`、`row6`、`initial_cash_int`、`account_cash_int`、`extra_top`、`traj_nonobject`、`traj_extra_key`、`version_true`、`version_float`、`positions_extra`、`missing_source`、`snapshot_extra`、`dot_json_ext`（`tmp_state/`）。
- `create_interop.py` + `src/bin/create_probe.rs`：Rust `create_session` 创建状态的双向互读（`tmp_create2/`）。
- `lock_probe.py` + `hold_py.py` + `src/bin/lock_probe.rs`：跨进程锁（`tmp_lock/`）。
- 说明：探针二进制复用了 `rust/qagent-paper/target` 作为 target-dir，因此该 target 目录下额外出现了 `paper-probe.exe` / `create_probe.exe` / `lock_probe.exe`（构建产物，不是源码改动）；复审期间 `paper-driver.exe` 已用修复后的 qagent-core 重建。所有 `tmp_*` 目录与复制出的 home 均为临时数据，可删除。

## 7. 给 lead 的最小行动清单

1. 确认/提交 `qagent-core` 浮点修复；重建 `rust/app` 的 `qagent.exe` 与 `paper-driver`，重跑 33 测试 + 147/147 + golden + tie 互读 case。
2. 修 R2 非有限值（保存前拒绝、状态不变、`clean` 不回退原值）。
3. 把 R4 的 `parse_py_date` 修复交给 qagent-data owner（或明确 paper 层映射）；补 case。
4. 保留 `rust/app` 对 `paper` 的窄声明 + Python 回退；`paper create`/`paper run` 在 qagent-data/agent 适配器完成前不要切生产默认。
5. 在 MAP 登记 qagent-paper 状态为“已接线本地路径 + 上述 P0/P1 修复后复核”，并注明本报告未覆盖的真实网络/真实 agent/Unix 锁范围。
