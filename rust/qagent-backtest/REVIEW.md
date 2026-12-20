# 独立复审：`qagent-backtest` 与 `src/qagent/backtest.py` 的等价性

日期：2026-12-20。复审对象：`rust/qagent-backtest`（HEAD 工作树，未改任何实现/录制/fixtures/MAP；仅新增本文件）。方法：只读源码 + 用真实 Python 3.12.10、pandas 2.3.3、numpy 2.2.6、vectorbt 0.28.5、numba 0.61.2（`.venv`，离线）生成新输入，通过原 `qagent.backtest` 与真实 `vectorbt` 对照 `backtest-driver`；复用 `tests/differential.py` 的 oracle 与 `tests/make_fixtures.py` 的 case 格式。探针脚本在仓库外 `E:\Users\Desktop\qa\_review_bt_scratch`（`probe_*.py`），未写入 golden/录制，没有“改录制变绿”。基线复跑：`differential.py` 71 cases / 0 mismatches / 0 stale（与 PORT-NOTES 一致）。

## 结论

**不建议按现状作为“等价完成”接线。** 71/71 的录制只证明了“2 个 symbol、2 列、合法日线、极少数边界”的字节一致；把 `run_backtest` 允许的 8–20 个 symbol、`initial_cash=1`（合法 int）、小资金/高价、NaN 价格、`simulate` 直接调用、极端大数、周日期等真实合法输入放进来，存在多处可复现差异，其中 `min_size` 和 ≥8 列数值归约会让 `run_backtest` 正常路径也出错（不是仅内部 API 的边角）。若必须接 app/CLI，应带显式 known-diffs 列表逐项经用户批准（ADR-002），并先修下面 P0/P1。

## 可信范围（本轮实际验证）

- 基线 71/71 字节一致（simulate/run/split；store 与无 store 两种 snapshot hash；失败实验、重叠查看标记）。
- `run_backtest` 2 个 symbol：随机行情（随机 OHLC、极端跳变、负动量/全负、weekly/daily、top_k 1/2、lookback 20/60/120、cash 100000/100000.0/123456.789/1.0/10000、随机 attrs 含 unicode/控制字符/emoji/嵌套/大整数/布尔/null）共 80 例中 74 例字节一致；6 例不一致全部定位到下文的 `min_size`（5 例）与 float tie（1 例，同时触发 min_size）。
- 长面板：2 symbol、lookback=120、约 1250 个评估日（expected 1424 行）的 `run_backtest`（daily/weekly、store/no-store）字节一致；1200 行、1–2 列的 `simulate` 字节一致。≥8 列不一致（见 F3）。
- 参数/数据/错误：symbols 2..20/21、lookback/top_k/rebalance、cash 0/-5/0.0/NaN/±Inf/10**308/10**309/±10**400、start>end、常见非法日期及错误文本、calendar 7 种非法形状、history 缺失/重复/非单调/NaT/tz/非午夜/非法 OHLC/零量/NaN/缺列/多余列/错序、provider ValueError/TimeoutError/ArithmeticError/IndexError、失败记录 snapshot_id 前/后、多轮完成/失败/重叠/dedup 的 store 语义——均一致（例外见 F4/F8/F9）。
- `simulate`：2 列下的 0/负/极大 fee、NaN 目标行、row0 目标、部分成交、买卖同开盘、负权重/杠杆目标（>1）、1 列、~1200 行的浮点累加与 Neumaier `sum`/NumPy 均值——一致；例外见 F1–F7。
- 非数值：attrs 字符串转义与键排序、大整数、`-0.0`、`NaN/Infinity` 的 `allow_nan=False` 文本、`initial_cash` int/float 身份、日期常见形式（`2024-01-01`、`20240101`、`2024-W01-1`、`2024W011`、`0000-01-01` 的 “year 0 is out of range”）——一致；例外见 F5/F8。

## 发现（按严重度）

### F1 [P0/P1] `min_size` 默认值 1e-8 未移植，小单被 Python 拒绝但 Rust 成交（engine.rs:339-421）

原调用没有传 `min_size`，因此 vectorbt 使用 `vbt.settings.portfolio['min_size'] = 1e-8`（不是 0）。`buy_nb`/`sell_nb` 在部分成交后做 `is_less_nb(final_size, min_size)` / `is_less_nb(size_limit, min_size)`（容差 rel 1e-9、abs 1e-12）。Rust 在 engine.rs:369/398 只比较 `0.0`，于是 `~1e-12 < size < 1e-8` 的订单在 Python 是 Rejected(`MinSizeNotReached`，日志 `res_status_info=12`)，Rust 成交。注意这是**股数**阈值而非金额：极端价格下 `1e-11` 股 × `1e16` 元 ≈ 22 万元，会直接改变净值甚至把现金花到 0。
- 直接 `simulate` 复现（`probe_minimal.py` case 4）：close `[[1e10,10],[10,10]]`、open `[[10,10],[10,10]]`、targets `[[NaN,NaN],[.99,0]]`、cash 100、fee .0005 → 目标数量 `9.9e-9` 股。Python `order_count=0`、`final_equity=100.0`；Rust `order_count=1`、`final_equity=99.9999999999505`、`cost=4.95e-11`。
- 卖单复现（case 7）：3 行，close `[[9.9e9,10],[10,10],[10,10]]`，targets 第 3 行 `[5e-10,0]`（先买 1e-8 股再卖 5e-9 股）→ Python 1 单、final `99.99999999994999`；Rust 2 单、final `99.999999999925`。
- 小资金复现（case 6）：cash `1e-9`、target `.99`、price 10 → 部分成交 `~1e-10` 股；Python 无单、final `1e-9`；Rust 1 单、final `9.99505e-10`。`cash=1e-13` 之类 `size<=1e-12` 两者都 Ignored，可作为边界对照；`close0=9.9e9`（qty 恰为 1e-8）两者都成交，可用作容差边界（`9.900001e9` 因 abs_tol 1e-12 也成交）。
- `run_backtest` 复现：2 symbol，expected 第 21 行（首评估日前一交易日，matrix 行 20）close/open 设 `1e13`、其余 `10`，start 2024-01-01/end 2024-01-31/lookback 20/daily/cash 100000 → equal_weight 目标 `0.5*100000/1e13=5e-9` 股；Python equal_weight `orders=[]`、`order_count=0`、`cost=0`；Rust 买入 2 笔各 5e-9 股，`order_count=2`、`cost=5e-11`、`final_equity` 出现 `99999.99999999996`。store/无 store、weekly、10bp/0bp 都可触发。
- 随机 fuzz 中 6 例（`snap_8/27/29/58/70/72`）均触发 min_size（`snap_70` 同时是 F5 的 tie 例）：`snap_58`（cash=1.0）在 Python 正常完成，Rust 把 2024-01-30 的 `7.2e-19` 股 reject 单当成成交（当时 cash 0.0072、价 1e16），经 `add_nb` 归零后现金与持仓都为 0，final equity=0 → `ValueError: math domain error`（Python final 0.00721…）；`snap_72` Rust 多出 `2.194e-11` 股 × `1e16` 的成交，费用 109.72，full strategy equity 少约 109.7（Python 219548.36 vs Rust 219438.64）。场景已由 vectorbt `logs.records` 的 `res_status_info=12`（MinSizeNotReached）定位。
- 建议：engine 对 buy/sell 都按 `is_less_nb(size, 1e-8)`（常量 `MIN_SIZE`）在部分成交计算后、成交前拒绝；不要只比较 0。PORT-NOTES 把 “min/max size” 列为“未传参数”，但 default 实际生效，需改口径。

### F2 [P1] 报告口径 `fillna_close=True` 与 pandas `sum(skipna=True)` 未移植（simulate.rs:282-343；engine.rs:561-575）

`Portfolio.value()/asset_value()` 默认 `fillna_close=True`，对 close 做 `ffill().bfill()`；`simulate` 用原始 close 估值，于是 `equity/net_value/final_equity/total_return/annualized_return/max_drawdown/turnover` 以及 `target_quantities` 都受影响。另 `opening_value = float(cash + (holdings * opening).sum())` 是 pandas `.sum()`（默认 `skipna=True`），Rust `pairwise_sum` 遇 NaN 直接传播。
- 收盘 NaN 且持仓（`min_nan_close_held_2rows`）：2 行，close `[[10,10],[NaN,10]]`、open 全 10、targets `[[NaN,NaN],[.99,0]]`、cash 100、fee .0005。Python：最后 equity `99.9505`、final `99.9505`、total_return `-0.0004949999999999122`、max_dd `0.0004949999999999122`、turnover `0.9904902926948839`。Rust：daily equity `NaN`、final `NaN`、total_return `NaN`、annualized `null`、max_dd `0.0`、turnover `NaN`。
- 中间行 NaN 传播到其他列（原 case 49）：Rust `equity` NaN 使 `target_quantities` 的 b 列也成 NaN（Python 为 `0.0`）。
- 开盘 NaN（`min_nan_opening_2rows`）：open 第 2 行 `[NaN,10]`、targets 第 2 行 `[.99,0]`（无成交）→ Python `actual_open_weights {a:NaN, b:0.0}`；Rust `{a:NaN, b:NaN}`（opening_value 被 NaN 污染）。
- 建议：报告用 close 做 ffill+bfill；`opening_value` 的乘积求和跳过 NaN（等价 pandas sum skipna）；同时保持 `target_quantities` 用真实 close（0*eq/NaN=NaN 等语义对齐）。这是 direct `simulate` 的公开行为；`run_backtest` 的 validate_frame 会挡 NaN，所以只影响直接调用。

### F3 [P1] ≥8 列时 grouped 现金/资产归约：vectorbt 内 numba 是顺序加，Rust 用 NumPy pairwise（engine.rs:546,574）

`sum_grouped_nb` 在 `@njit` 内执行 `np.sum(a[:, from:to], axis=1)`；numba 0.61.2 的实际归约是从左到右顺序加（起始 `-0.0`），不是 NumPy 的 pairwise。Rust 在 `cash_flow_grouped` 与 `asset_value_grouped` 用了 `pairwise_sum`，8 列起产生 1 ulp 级差异。实测 `np.sum`/numba/顺序/pairwise 对 8–1024 长度：numba 与顺序 0 差异，NumPy 与顺序大量差异。
- `simulate` 最小复现（`min_8col_hold_2rows`）：8 列 s0..s7，close `[[10]*8,[10.1]*8]`、open `[[10]*8,[10]*8]`、targets `[[NaN]*8,[0.125]*8]`、cash 1000、fee .0005 → Python `final_equity=1009.4952523738131`，Rust `...8132`（cash/holdings 相同）。
- `run_backtest` 复现：8 symbol（510000..510007，线性 base `10+0.7i`、step `0.01*(i+1)`，calendar 2023-01-01..2024-06-01，2024-01-01..01-31，lookback 20，daily，cash 100000）：Python `equal_weight` `max_drawdown=0.0004997501249374148`，Rust `...5258`；store 路径 2024-01-01 的 equity `99950.02498750626` vs `99950.02498750624`，`net_value` 同步差 ulp。8/9/10/16/20 个 symbol 的 `probe_run1` 全部不一致；3/5/7 全部一致；差异只在 equal_weight（策略 top_k≤2 恒 <8 列），但 `run_backtest` 允许 2..20 个 symbol，属正常路径。
- 建议：`cash_flow_grouped`、`asset_value_grouped` 改为顺序累加（与 numba 一致）；`backtest.py` 外层 pandas/NumPy 的 `(holdings*opening).sum()`、`values[1:].mean()` 仍是 NumPy pairwise（长 2-symbol 已证明 pairwise 正确），不要一刀切全改顺序；两组归约需分开实现并各加 ≥8/≥128 列测试。`snapshot_id` 不受 F3 影响（只与输入有关）。

### F4 [P1] `initial_cash` 为 Python int 0/1 时 vectorbt 的 `InitCashMode` 语义未移植；且缺 `Attempt to go in long direction infinitely`（run.rs:500-508；engine.rs:340-350）

`from_orders`: `if isinstance(init_cash, int) and init_cash in InitCashMode`（成员 0=Auto、1=AutoAlign）→ `init_cash=inf`。于是 int 0/1 时 simulation 用 `∞` 现金：任何 row≥1 的正目标在 `buy_nb` 触发 `if isinf(size) and isinf(cash_limit): raise ValueError("Attempt to go in long direction infinitely")`；row0 因价格为 NaN 先被忽略；无正目标时无成交，报告用 auto 算出的 init=1.0。Rust 未实现该分支，也没有 inf/inf 守卫。
- `run_backtest(initial_cash=1)`（int，验证允许；`float 1.0` 正常）：`min_run_cash_int1_nostore/store` → Python 抛 `ValueError: Attempt to go in long direction infinitely`；store 下记录 failed 实验（`snapshot_id=f50cea6d...`，snapshot 已保存）后重抛。Rust 正常完成并返回 completed 结果/实验。任何有效行情都如此（equal_weight 第 1 行就正目标）。
- `simulate(initial_cash=1)` + 正目标（`min_cash_int1_target`）：Python 同上错误；Rust 完成（final 0.999505、1 单）。`initial_cash=0` int（Auto）无成交：Python final 1.0、total_return `Infinity`、turnover 0.0、max_dd 0；Rust `ZeroDivisionError: division by zero`；正目标时 Python `ValueError: Attempt...`，Rust `ZeroDivisionError`；负目标 Python 完成而 Rust 报除零。
- `simulate(initial_cash=Infinity)` + 正目标（`min_cash_inf_target`）：Python `Attempt to go in long direction infinitely`；Rust `cash cannot be NaN and must be greater than 0`（首单算出 NaN 现金后下一列触发）。`[0,.99]`、`[.99,0]`、`[.5,.5]` 均复现；无正目标时两者一致。
- 建议：在 `simulate`/`run_book` 保留 int/float 身份并复刻 InitCashMode（0/1→inf，无单时 init=1.0），并补 `isinf(size)&&isinf(cash_limit)` 守卫；`run_backtest` 的 `initial_cash=1` 应走同路径（含 store failed 记录）。

### F5 [P1/P2] `qagent-core::format_python_float` 与 CPython repr 在 tie 处不一致 → snapshot_id/输出数字不同（json.rs:268-281 → qagent-core/pyjson.rs:106-172）

`format_python_float` 先取 Rust `{:e}` 的最短数字再重排；对同一 f64 存在两个等距最短十进制候选时，CPython 取偶/另一侧，Rust `{:e}` 取另一侧。例：f64 `971153242725972.25` → Python `repr=971153242725972.2`，Rust `971153242725972.3`。
- 直接输出复现（`min_float_tie_cash`）：`simulate` cash `971153242725972.2`、无成交 → Python `initial_cash/final_equity/cash = 971153242725972.2`；Rust 全为 `971153242725972.3`。
- snapshot hash 复现（`min_run_attrs_float_tie`）：2-symbol 标准用例，attrs `{"510300":{"x":971153242725972.2}}` → Python `snapshot_id=da00729b0cf53152162e9e6d5dc0f96f113601efa96efe9d9c8155aa07ae1851`；Rust `6e0d565a5e4e952177e5d4f83297510d3c9fa4f4ea383587bc3ae5e9c4af4922`；结果其余字段一致（store/no-store 同因）。随机 fuzz 的 `snap_70`（价格值中含该 tie）也出现 hash 不一致。
- 按同一 `format_python_float` 逻辑用独立 Rust `{:e}` 助手抽测：`uniform(1e14,1e16)` 30000 值中 **1103** 个不一致；`uniform(1e-4,1e4)`、`loguniform(1e-6,1e6)`、2/3/4 位小数价格各 30000 值 0 个不一致；随机 64-bit 值 29985 个中 6 个。即主要风险在 ~1e14–1e16 的 15–17 位有效数字。
- 影响：任何 15–17 位浮点（价格、成交量、attrs 数值、初始资金、计算结果）都会改变 `snapshot_id` 和 JSON 文本；真实 2–3 位 ETF 报价风险低，但这是确定性契约差异，且 `qagent-core` 被其他 crate 共用。建议在 `qagent-core` 修正 tie-breaking（或换与 CPython repr 同算法的实现），补上述范围 fuzz 的回归。

### F6 [P2] `max_drawdown` 对 NaN 的传播与 NumPy 不一致（simulate.rs:372-382）

Python 是 `(1 - values / np.maximum.accumulate(values)).max()`，`np.maximum.accumulate`/`.max()` 遇 NaN 传播为 NaN；Rust 手写循环用 `drawdown > max_drawdown`，NaN 比较为 false 被忽略。
- 复现（`min_overflow_maxdd`）：close `[[1e-11,10],[1e308,10]]`、open `[[1e-11,10],[1e-11,10]]`、targets `[[NaN,NaN],[.99,0]]`、cash 100、fee .0005（首日 close 10 附近，次日 `open=1e-11` 买入 ~9.9e12 股，close=1e308 → asset=inf）。Python `final_equity=Infinity`、`max_drawdown=NaN`；Rust `Infinity`、`max_drawdown=0.0`。3 行“中间溢出后回落”用例：Python `NaN`，Rust `1.0`。
- `run_backtest` 价格上限 1e308，需超长价格串才可能溢出；但 direct `simulate` 合法可复现。建议：equity 出现 NaN/±Inf 时按 NumPy 语义传播 drawdown NaN（至少 `any non-finite equity ⇒ NaN`，并保持 `maximum.accumulate` 的 NaN 传播）。

### F7 [P2] 零均值 turnover 的异常文本（simulate.rs:389-396）

Python `sum(()) / float(values[1:].mean())` 是 `int 0 / 0.0` → `ZeroDivisionError: float division by zero`；有成交时也是 float / 0.0，同为 “float division by zero”。Rust 在无单时返回 `"division by zero"`。
- 复现（`min_cash_float0_nan_target`）：`simulate(..., initial_cash=0.0, targets 全 NaN)` → Python `ZeroDivisionError: float division by zero`；Rust `ZeroDivisionError: division by zero`（class 同、message 异）。建议统一为 `float division by zero`。

### F8 [P2] 日期解析 `qagent_data::time::parse_py_date` 与 Python 3.12 `date.fromisoformat` 不一致（time.rs:392-462，运行路径 start/end）

- 仅周格式（Python 接受、Rust 拒绝）：`2024-W01`、`2024W01`（默认周一）。`min_run_weekonly_start`：Python 正常完成（`parameters.start` 保留原串，expected 自 2024-01-01 起，snapshot_id 与“2024-01-01”一致）；Rust `ValueError: Invalid isoformat string: '2024-W01'`，未取 calendar/history。`2020-W53` 同类（Python 解析为 2020-12-28 后走 calendar 覆盖错误；Rust invalid）。
- 周内序号 8/9（Python 拒绝、Rust 接受）：`time.rs:449` 用 `(1..=9)`；`2024-W01-8` 被 Rust 解析成 2024-01-08、`2024-W01-9` → 2024-01-09。`min_run_weekday8_2024-01-08/09`（为对应真实日期准备 history）：Python `Invalid isoformat string: '2024-W01-8'`；Rust 完成整个回测、`holdout_start` 为对应日期。`2024-W01-0` 两侧都拒绝。
- 9999 年周日期：Python 接受 `9999-W52-5`（=9999-12-31，后续 `start must not exceed end`）；Rust 因 `Date::new(year+1, 1, 4)`（10000 年）失败而报 `Invalid isoformat string`。`9999-W52-6/7`：Python `ValueError: year 10000 is out of range`，Rust `Invalid isoformat string`。
- 建议：week-only 形式默认 weekday=1；weekday 限制 1..=7；year=9999 时用不构造 next year 的周数算法，并对越界年返回 Python 的 `year 10000 is out of range`。该修复落在 `qagent-data`，影响所有复用 `parse_py_date` 的 crate；`run_backtest` 的 `start/end` 是直接入口。

### F9 [P2/边界] provider/store 错误的 `str(exc)` 类别差异与动态类型边界（run.rs:143-158、416-465；driver/接线层）

- `BacktestError{class,message}` 不能表达 `str(exc)` 因异常类不同的包装：provider 抛 `KeyError("x")` 时 Python `str(exc)="'x'"`（带引号），Rust 透传 `x`；我们的差分 4 个 KeyError 用例（calendar/history × store/no-store）均只差这一对引号。`ValueError/TimeoutError/ArithmeticError/IndexError` 已对齐。生产 `data.py` 只抛 ValueError/TimeoutError，风险主要在自定义 `BacktestProvider`/`ExperimentStore`；接线时需规定错误适配（或对 `KeyError` 做 `repr(args)` 格式化）。
- 动态类型是 Rust typed API 的固有边界：非 list symbols、非 str 代码、`bool`/`float` 的 lookback/top_k、`bool` 的 initial_cash（Python 因 `type(True) is not int` 报 “Invalid rebalance or initial cash”，若接线把 JSON `true` 转成 `PyNumber::Float(1.0)` 会错走 1.0 路径）、非 str rebalance、超出 i64 的整数、`BaseException`（Python 不记录失败实验，Rust 捕获所有错误）——差分 driver 无法表达，需在 CLI/agent 参数层做类型校验与错误文本映射。
- 其它未闭环边界：`History` 非 DataFrame（Python 先在 `dict(frame.attrs)` 抛 AttributeError；crate 用 `FrameInput::NotDataFrame` 但 attrs 分离，driver 未表达）；重复列名/非数组对齐；空/形状不一致矩阵（crate 有 typed guard，Python 为 pandas 对齐或 numba TypingError）；`run_id=None`/不存在的 run 的 SQLite 错误；真实 `rust-store` 的 `record_experiment` 在完成运行后失败；`KeyboardInterrupt`。

## 未覆盖 / 残余盲区

- **非重叠 holdout**：fixture provider 对每个 symbol 返回固定 frame，无法在保持 expected 历史不变的前提下改变 holdout 末尾；本轮只验证了重叠、失败不计数、重复 run 与 dedup；非重叠分支只做了代码审读（`status='completed' AND holdout_start<=end AND holdout_end>=start` 与 MemoryStore 一致）。建议给 driver/用例加“按 run 覆盖 history 或 calendar”的能力后再补。
- **8–20 symbol 的长面板**：短 panel 已证不一致（F3）；长 panel × 多 symbol 未单独跑。>20 symbol 的 `run_backtest` 仅验证 21 会报错。
- **`simulate` 形状边界**：>21 列只测到 21 列（F3 已覆盖机制）；numba 顺序归约对 8–1024 列抽测成立；128+ 列与 NumPy pairwise 的差异对 run 不可达。
- **真实数据/网络**：未访问 AKShare/腾讯/日历/真实 ETF；无 alpha 或真实数据结论。真实 `fetched_at` 进 snapshot hash 的非确定性是原行为，不是移植差异。
- **Decimal/取整**：`backtest.py` 全为 float64 + int（无 Decimal/quantize/整手取整）；本轮覆盖 int/float 身份、big int、浮点取整；没有 Decimal 路径可对照。
- **默认参数路径**：driver 要求显式传全部 run 参数；`BacktestRequest::new()` 默认 `60/2/weekly/100000 int` 与源码一致，且 `backtest_test.rs` 有覆盖，但未通过差分 driver 验证缺省调用。
- **CLI/agent/app 接线**：未审（不在本次只读范围；工作树中 `rust/app` 已有他人改动，未触碰/未依赖）。无 rust-anything gate，未 wire。

## 建议补充的 case（按现有 fixtures schema；均已在探针中复现）

1. `sim_min_size_buy_9_9e_9`、`sim_min_size_sell_5e_9`、`sim_tiny_cash_1e_9`、`sim_min_size_boundary_1e_8`（close0=9.9e9 应成交；1e10 应拒绝）；`run_min_size_prev_close_1e13`（2 symbol，expected[20] 价 1e13）。
2. `sim_nan_close_held_2rows`、`sim_nan_close_final_held`、`sim_nan_close_mid_other_cols`（含 target_quantities 对比）、`sim_nan_opening_2rows`。
3. `run_symbols_8_nostore/store`、`run_symbols_9/10/16/20`（short panel 即可）、`sim_8col_hold_2rows`、`sim_21col_equal_weight`。
4. `run_cash_int1_nostore/store`、`sim_cash_int1_target`、`sim_cash_int0_no_orders`、`sim_cash_inf_target`。
5. `sim_overflow_maxdd`、`sim_overflow_mid_then_recover`、`sim_final_zero_math_domain`、`sim_cash_float0_nan_target`。
6. `run_weekonly_start`（2024-W01 / 2024W01 / 2020-W53）、`run_weekday8/9_start`（配对应真实日期 history）、`run_week9999_*`（9999-W52-5/6/7）。
7. `run_attrs_float_tie`：attrs 含 `971153242725972.2`（断言 snapshot_id 两边分别等于 da00729b… / 6e0d565a…）；并补 1e14–1e16 tie 的 float formatter 单测。
8. 可选：provider `KeyError` 二例（明确记录为 known boundary 或修适配层）；`history` 非 DataFrame/`run_id` 缺失等记录为边界测试。

上述 case 可直接从 `E:\Users\Desktop\qa\_review_bt_scratch\probe_sim.py`、`probe_more.py`、`probe_minimal.py`、`probe_run1.py`、`probe_edge2.py`、`probe_snapshot.py` 提取；未写入仓库，避免改录制。

## 是否建议接线

- **不建议当前即宣称等价并 `app wire`。** 先修 P0/P1：F1（min_size）、F2（fillna_close/skipna）、F3（≥8 列归约）、F4（int 0/1 InitCashMode + inf/inf 守卫）、F5（qagent-core float repr tie）、F6（NaN max_drawdown）、F7（除零文本）、F8（日期解析）；再补上表 case 并在真实 8–20 symbol/长面板上跑差分。
- 若业务急于接线：只能带**显式 known-diffs**（逐项用户确认，ADR-002），并把 F1/F3/F4/F5 标为阻断，或限制入口（拒绝 initial_cash=1、禁止 <8 symbol、禁止 NaN/小单等）——这不是“等价”，不建议作为最终状态。接线时还需补 CLI/agent 的参数类型/错误文本映射、真实 `rust-store` 的 `ExperimentStore` 适配与新用例。
