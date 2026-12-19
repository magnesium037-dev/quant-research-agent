# qagent 回测/模拟/策略部分 Rust 重写依赖调研

> 日期：2026-12-19。仓库：`E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022`，分支 `feat/rust-port`。
> 本轮只读 `src/qagent/`、`tests/`、`docs/`、`pyproject.toml`，并运行现有 Python 单测；未改源码、未提交、未构建 Rust 原型。
> 证据标记：**[源码]** 直接读自本仓库；**[本地验证]** 本轮在本机 `.venv`（Python 3.12.10 / pandas 2.3.3 / numpy 2.2.6 / vectorbt 0.28.5）实际运行；**[元数据]** crates.io / 上游 README 本轮抓取；**[推断]** 基于源码的工程判断，未运行；**[未验证]** 本轮没核实，落地前需复核。

---

## 0. 结论摘要

1. **vectorbt 只出现在 `backtest.py` 的 `simulate()`**（全文仅 1 处 `import vectorbt`、1 处 `vbt.Portfolio.from_orders`）[源码]。`planning.py`、`paper.py`、`paper_data.py`、`episode.py`、`trajectory.py` 全部是标准库 + pandas/Decimal，不依赖 vectorbt。[源码]
2. vectorbt 在这里承担的是一个**固定规则、单现金池、小数单位、先卖后买、次日开盘撮合、按前收盘权益定目标**的日频账本，外加 `value()/cash()/assets()/orders.records` 结果读取。[源码] 这可以在 Rust 里用**显式账本循环**重写，不需要引入任何回测框架。
3. `paper.py` / `episode.py` 的撮合与手续费是 **Python `Decimal`**（`FEE = 0.0005`、`UNIT = 1e-12`、`ROUND_DOWN`、`ROUND_CEILING`）[源码]，Rust 侧首选 `rust_decimal`（1.x）；但需注意 `rust_decimal` 约 28–29 位有效数字 [元数据]，而 `paper.step_session` 在 `localcontext(prec=40)` 下执行，`episode` 与 paper 的基准反事实则在默认 `prec=28` 下执行 [源码][本地验证]。这是精度等价的头号风险。
4. **快照哈希（`snapshot_id`）/ 计划哈希（`plan_id`）是跨语言互操作的关键约束**：它们是对 `json.dumps(..., ensure_ascii=False, sort_keys=True, separators=(",",":"), allow_nan=False)` 的 SHA-256 [源码]。Rust 侧要读写 Python 已落盘的 `QAGENT_HOME/paper|episodes/*.json` 与 SQLite 快照，就必须保证规范化字节完全一致；本轮没有验证 `serde_json` 的浮点文本格式与 Python 逐字节一致 [未验证]，因此建议先做 golden 字节测试，或让 Rust 只在新格式/新会话上写、旧数据只读。
5. 推荐把内核拆成 `strategy`（纯信号）、`backtest`（f64 账本 + 报告）、`ledger`（Decimal 账本，供 paper/episode 共用）、`planning`（人工清单）、`episode`（时间隔离/决策/账本）、`trajectory`（契约/验收/渲染）。**Rust 标准逻辑足够**；`chrono` 处理日期/时区，`rust_decimal` 处理资金与份额，`serde/serde_json + sha2` 处理快照与哈希，`uuid` 处理 32 位 hex ID。`polars` / `ndarray` 仅在需要 CSV/DataFrame/向量化分析时加分，不是内核必需。
6. `rand` **不参与任何回测/模拟/策略计算**；审计里只有 `uuid.uuid4().hex` 与 `hashlib.sha256` [源码]。`rand` 仅用于测试生成合成行情/模糊测试。
7. 本轮实测：`tests.test_backtest + test_strategy + test_planning + test_paper_data` 28 项 5.255 s；`tests.test_paper + test_paper_provenance + test_episode + test_trajectory` 56 项 3.084 s [本地验证]。这是 Python 测试耗时，**不是 Rust 基准**；本文不对 Rust 性能编造数字。

---

## 1. 源码核实：各模块职责与行为

### 1.1 模块边界

| 文件 | 行数 | 职责 | 是否用 vectorbt / pandas / Decimal |
| --- | ---: | --- | --- |
| `strategy.py` | 87 | 固定策略：`etf_momentum_60_2_weekly`、rank、周历、帧校验 | 无 vectorbt；pandas/numpy 仅作输入形状与校验 [源码] |
| `backtest.py` | 150 | 参数网格、70/30 切分、vectorbt 模拟、0/5/10bp 敏感性、等权/现金基准、快照与实验落档 | vectorbt + pandas/numpy；**浮点**（无 Decimal）[源码] |
| `planning.py` | 297 | 人工调仓清单（100 份整数手、最低佣金、可卖量、条件卖出资金、报价时效），只估算不成交 | 无 vectorbt；`Decimal` + 标准库 [源码] |
| `paper.py` | 499 | 固定十 ETF 虚拟盘：逐日 execute/hold、快照、Decimal 撮合、基准、轨迹、锁、原子写 | 无 vectorbt；`Decimal` + pandas 读入 [源码] |
| `paper_data.py` | 55 | 腾讯 fqkline `hfqday` 解析适配器，显式 hfq、无回退 | 无 vectorbt；pandas [源码] |
| `episode.py` | 723 | 1–5 标的、66 日预热、模型选择动作/目标权重、Decimal 撮合、指标、证据、四项反事实、审计 | 无 vectorbt；`Decimal` + pandas 读入 [源码] |
| `trajectory.py` | 431 | 公开决策契约、结构完整性验收、报告渲染；不撮合、不取数 | 无 vectorbt；纯标准库 [源码] |
| `store.py` | 324 | 快照 SHA-256、实验记录、留出区间重叠标记 | 无 vectorbt；标准库 `hashlib/json/sqlite3` [源码] |

`pyproject.toml` 约束：`vectorbt>=0.28,<0.29`、`pandas>=2.2,<3`、`numpy==2.2.6`、`numba==0.61.2`、`scipy==1.15.3` 等 [源码]。`docs/DEVELOPMENT.md` 记录 vectorbt 0.28.5 与本机 numpy/plotly 兼容性约束 [文档]。

### 1.2 `strategy.py` 的确定性规则

- 常量：`STRATEGY_ID="etf_momentum_60_2_weekly"`、`STRATEGY_VERSION=1`、`UNIVERSE_VERSION=1`、`LOOKBACK=60`、`TOP_K=2`、`REBALANCE="weekly"`、`INVESTED_WEIGHT=.99` [源码 L4-10]。
- `weekly_schedule(calendar)`：相邻交易日 `(day, next_day)` 中 `day.to_period("W-FRI") != next_day.to_period("W-FRI")` 的对，即“本周最后一个交易日 → 下周第一个交易日” [源码 L22-26]。
- `rank_momentum(momentum, top_k)`：按 `(-score, symbol)` 排序（分数降序、代码升序破同分）；`rank <= top_k and score > 0` 才占槽，权重 `0.99 / top_k`；所有未入选/非正动量/空槽权重 `0.0`（留现金）；返回完整 `ranks`（`symbol/rank/score/eligible/target_weight`）[源码 L29-44]。
- `rotation_targets(close, calendar, lookback, top_k, rebalance)`：`momentum = close/close.shift(lookback) - 1`；对 `i in [lookback, len(close)-2]`，要求 `next_day == close.index[i+1]`（价格日期必须跟随交易日历），`weekly` 且 `day` 与 `next_day` 同 `W-FRI` 周则跳过；否则把 `rank_momentum(momentum.iloc[i])` 的权重写到 `targets[i+1]` [源码 L47-65]。**信号用第 i 日收盘，执行在第 i+1 日**；target 矩阵其余位置为 `NaN`（无指令）；第 0 行恒为 `NaN`。
- `validate_frame(frame, expected, symbol)`：要求 `DatetimeIndex`、无 NaN/重复、单调递增、无 tz；索引必须**严格等于** `expected`；必须含 `Open/High/Low/Close/Volume`；转 float 后必须全有限且 `> 0`（成交量也要求 >0）；`High` 不得低于 `Open/Close/Low` 最大值，`Low` 不得高于 `Open/Close/High` 最小值 [源码 L68-87]。
- 日历校验 `validate_calendar`：非空、无 NaN、无重复、单调、无 tz、全部为午夜（`calendar.equals(calendar.normalize())`）[源码 L13-19][源码 backtest L89-92]。

**周界语义（本地验证）**：用 pandas 2.3.3 对 `bdate_range('2024-01-01','2024-01-12')` 去掉 `2024-01-05` 实测，`2024-01-04` 属于 `2023-12-30/2024-01-05`，`2024-01-08` 属于 `2024-01-06/2024-01-12`；对周一至周五的交易日，`W-FRI` 与 ISO 周 `isocalendar()[:2]` 分组一致；周末日期不一致（周六 `2024-01-06` 属于 `W-FRI` 的 `2024-01-06/2024-01-12`，ISO 为 `(2024,1)`）。A 股交易日历不含周末，但**注入 fixture 若含周末，Rust 必须照抄 pandas `W-FRI` 规则而不能直接用 ISO 周**。`episode._baseline` 用的是 `date.isocalendar()[:2]` [源码 episode L651-653]，`strategy/paper` 用 `to_period("W-FRI")`；在周一至周五日历上两者等价，这属于“实现不同、结果相同”，移植时不要误以为完全同源。

### 1.3 `backtest.py`

**参数网格（写死）**[源码 L69-82]：`symbols` 必须是 2..20 个互不相同的六位数字代码；`lookback` 必须是**精确 int**且 ∈ `(20, 60, 120)`；`top_k` 精确 int ∈ `(1, 2)`；`rebalance ∈ ("daily","weekly")`；`initial_cash` 类型为 `int/float`、有限、`> 0`（`bool` 因 `type(True) is bool` 被拒）。缺省 `lookback=60, top_k=2, rebalance="weekly", initial_cash=100000`，`adjust` 固定 `"hfq"`，`template="momentum_rotation"`。

**日历与数据窗口**[源码 L83-104]：

- `first, last = date.fromisoformat(start/end)`；`first > last` 报错。
- `yesterday = now(UTC+8).date() - 1 day`；`last = min(last, yesterday)`（**排除今天**）。
- 日历必须覆盖 `first..last`，且 `calendar[-1] > last`（保证有“下一次会话”）；还必须通过 `validate_calendar` 的形状校验，否则 `ValueError("Trading calendar does not cover requested range and next session")`。
- `evaluation = calendar[(>=first) & (<=last)]`；`len(evaluation) < 4` → `ValueError("Need at least four completed evaluation sessions")`。
- `pos = calendar.get_loc(evaluation[0])`；`pos < lookback + 1` → `ValueError("Trading calendar has insufficient warmup")`。
- `expected = calendar[pos - lookback - 1 : calendar.get_loc(evaluation[-1]) + 1]`（含热身与下一会话边界；长度 = `lookback + 1 + len(evaluation)`）。
- 标的按 `sorted(symbols)` 顺序取数；每个都必须通过 `validate_frame(frame, expected, symbol)`；任何缺日/多日/零量/非法 OHLC → 明确失败，**不取交集、不缩池、不跳过**。

**快照与哈希**[源码 L107-112]：`payload = {"source":"AKShare/fund_etf_hist_em","adjust":"hfq","metadata":...,"calendar":[...],"prices":{sym:{"dates":[...],"columns":[...],"values": to_numpy().tolist()}}}`；有 `store` 时 `store.save_snapshot(payload)`（返回 SHA-256），无 `store` 时对 `json.dumps(payload, ensure_ascii=False, sort_keys=True, allow_nan=False)` 求 SHA-256。**注意两条路径的序列化参数不同**：`store.save_snapshot` 内部用 `_json` = `json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",",":"), allow_nan=False)`（紧凑、无空格）[源码 store.py `_json`，本轮已读]；而 `backtest.py` 无 store 的直接哈希用 `json.dumps` **默认 separators（带 `", "` 与 `": "` 空格）** [源码 L111-112]。因此**同一 payload 走 store 与不走 store 的 `snapshot_id` 不同**；Rust 若复算需按对应路径选对分隔符，落地时逐字节测试。

**70/30 切分与三段**[源码 L114-124]：

```python
split = int(len(evaluation) * .7)
periods = {"full": evaluation, "development": evaluation[:split], "holdout": evaluation[split:]}
```

- `split` 是 **`int(len * 0.7)` 的截断**（不是 `floor(len*7/10)`；Rust 若用整数除法会在某些长度上偏差，建议用相同 f64 表达式 `((n as f64) * 0.7) as usize` 并做 4..1250 长度对照，[推断]）。
- 每段：`previous = calendar[calendar.get_loc(days[0]) - 1]`；`dates = [previous, *days]`；`prices=close.loc[dates]`、`opens=opening.loc[dates]`、`weights=targets.loc[dates].copy()`；**`weights.iloc[0] = NaN`**（前一行仅估值，不成交）；`benchmark` 全 `NaN`，仅 `benchmark.iloc[1] = 1.0 / len(symbols)`（首日等权，此后无指令 = 买入持有）。
- 每段独立以 `initial_cash` 现金开始；策略首日只按 `targets.loc[days[0]]` 决定是否调仓，若首日无信号/非调仓日则持币等待，**不回溯补交易**。
- 三段都从各自 `days[0]` 的前一交易日预热；这也是 `test_public_run_splits_snapshots_and_repeat_holdout` 中 `target_quantities` 以全市场快照的“前一日收盘”计算的原因 [源码 tests/test_backtest.py L80-89]。

**成本敏感性**[源码 L126-136]：`for bps in (5, 0, 10)`；每个 `bps` 下计算 `("strategy", weights)` 与 `("equal_weight", benchmark)` 两次 `simulate(prices, opens, allocation, initial_cash, bps/10000)`；`bps == 5` 时把指标与逐日明细写入 `summary[name][label]` / `details[name][label]`；`pair["return_difference"] = strategy.total_return - equal_weight.total_return`；`sensitivity[str(bps)] = pair`；`summary[name]["cost_sensitivity_bps"]` 的键插入顺序是 `"5","0","10"`（**不是排序后的 "0","5","10"**，[源码]；JSON 消费若依赖键序需注意）；`summary[name]["return_difference"]` 取 `sensitivity["5"]`。另有 `summary[name]["cash"] = {"initial_cash": initial_cash, "final_equity": initial_cash, "total_return": 0.0, "annualized_return": 0.0, "max_drawdown": 0.0, "cost": 0.0}`（**不模拟现金基准，仅占位**）[源码 L137-138]。

**`simulate(close, opening, targets, initial_cash, fee)`**[源码 L22-66]：

```python
vbt.Portfolio.from_orders(
    close, size=targets, price=opening, size_type="targetpercent",
    val_price=-np.inf, init_cash=initial_cash, cash_sharing=True,
    group_by=True, call_seq="auto", update_value=False,
    direction="longonly", allow_partial=True, fees=fee, log=True, freq="1D")
```

vectorbt 0.28.5 源码注释核实 [本地验证：`vectorbt/portfolio/base.py` L1688-1702]：
- `val_price`：`-np.inf` 元素替换为“最新估值价（前一行 close，或 `ffill_val_price` 下已知的最新估值价）”；`np.inf` 才用当前订单价；**用于把目标价值换算为目标数量**。因此 `-np.inf` = 按前收盘估值/定量，与 qagent 注释、测试一致。
- `call_seq="auto"`：动态重排调用，按订单价值计算并排序，**先卖后买**以释放资金 [本地验证 base.py L1737-1739]；同时源码警告：`SizeType.Percent` + `auto` 时，订单价值只能近似估算，可能得到**非最优调用序列** [本地验证 base.py L1649-1653]。**结论**：qagent 的订单记录顺序依赖 vectorbt 的近似排序，而不是严格的“按代码顺序卖完再买”；Rust 若要求订单顺序逐条一致，需要复刻其排序规则（本轮未核实 `sort_call_seq_nb` 的精确排序键）[未验证]，否则对照测试应按 `(date, side, symbol)` 归一化排序。
- `allow_partial=True`：允许部分成交 [本地验证 base.py L1680-1683]；现金不足时的具体截断公式本轮未读 `from_orders` 实现，[未验证]。
- `update_value=False`、`cash_sharing=True, group_by=True`、`direction="longonly"`：qagent 注释与测试表现为“单一现金池、只做多、按上一收盘权益同一分母定量、不因先成交的买单改变后续目标” [源码 L25-29, 43-47]；`update_value` 的 vectorbt 内部精确语义本轮未逐项核对 [未验证]。
- 返回读取：`equity = portfolio.value()`、`cash = portfolio.cash()`、`holdings = portfolio.assets()`（测试表明 `holdings` 即持仓**数量**：`holdings.iloc[i] * opening.iloc[i]` 与 `target*equity_prev/close_prev` 比较）[源码 L31-33, 43-47]；`orders = portfolio.orders.records.itertuples()` 字段 `idx/col/side/size/price/fees`，`side == 0` → `"buy"`，其余 `"sell"` [源码 L37-40]。
- 约束检查：`(cash < -1e-7).any() or (holdings < -1e-7).any().any()` → `ArithmeticError("Portfolio violated long-only/shared-cash constraints")` [源码 L34-35]。
- 逐日明细 `days`（从 `i=1` 到 `len(close)-1`）字段 [源码 L42-54]：`date`（`close.index[i].date().isoformat()`）、`equity`、`net_value = equity/initial_cash`、`cash`、`holdings`（dict，代码→数量）、`target_weights`（该行 `target` 任一分量非 NaN 时的 dict，否则 `None`）、`target_quantities = target * equity[i-1] / close[i-1]`（同条件）、`actual_open_weights = holdings[i]*opening[i] / opening_value`，其中 `opening_value = cash[i] + Σ(holdings[i]*opening[i])`（`opening` 为当日开盘价）、`partial_or_unfilled = bool(target.notna().any() and not np.allclose(holdings[i], quantities, atol=1e-8, rtol=1e-8))` [源码 L42-54]。
- 汇总字段 [源码 L55-65]：`initial_cash`；`final_equity = equity[-1]`；`total_return = equity[-1]/initial_cash - 1`；`annualized_return = expm1(ln(equity[-1]/initial_cash) * 252/(len(equity)-1))`，当 `annual_log >= 700` 时为 `None`；`max_drawdown = max(1 - equity/cummax(equity))`（对整段 equity 向量，含首日）；`turnover = Σ(order.quantity * order.price) / mean(equity[1:])`（**订单名义额绝对值之和 / 评价期日均权益**，首日不计入均值分母；与 paper/episode 的“/ 初始现金”不同）；`turnover_definition = "sum absolute traded notional / mean daily equity"`；`cost = Σ(order.fees)`；`order_count = len(orders)`；`partial_days = Σ(d["partial_or_unfilled"] for d in days)` [源码 L55-65]。
  - 注意 `turnover` 的分母是 `values[1:].mean()`；若评价期仅 4 天（3 个 daily 行？`close` 含预热共 5 行 → `values` 5 行 → `values[1:]` 4 行）需保持一致；[推断] 若 Rust 用 `mean(all equity)` 或 `mean(excluding first)` 会不一致，对照测试必须覆盖。
- `run_backtest` 异常处理：任何异常都先 `store.record_experiment(run_id, params, snapshot_id, {"status":"failed","error":str(exc),"parameters":params,"snapshot_id":snapshot_id})`（若 `store` 存在），再 `raise` [源码 L146-150]；快照未形成时 `snapshot_id=None` 可接受。`store.record_experiment` 对 completed 实验要求 `holdout_start/holdout_end` 且 `snapshot_id` 非空；`holdout_previously_viewed` 由“此前是否有 completed 实验的留出区间与本次重叠”决定（`WHERE status='completed' AND holdout_start<=end AND holdout_end>=start`），与参数、快照哈希无关 [源码 store.py L210-232]。
- 成功结果顶层 [源码 L139-142]：`status: "completed"`, `parameters`（含 `symbols` 原始顺序、`start/end` 原始字符串、`lookback/top_k/rebalance/initial_cash/template="momentum_rotation"/adjust="hfq"`）, `snapshot_id`, `holdout_start`/`holdout_end`（holdout 段首末日期）, `summary`, `details`, `limitations`（4 条固定文本，见 L14-19）, `holdout_previously_viewed`（落档后由 store 覆盖）。`details` 只含 `strategy` 与 `equal_weight` 的 `{daily, orders}`（5bp 档）。

**年化/回撤/换手口径差异**（移植必须保留）[源码]：
- backtest：`annualized_return` 用 252/(len(values)-1)，`max_drawdown` 基于整个三段窗口的 equity 累计峰值，`turnover` 分母为评价期日均权益。
- paper/episode：无年化字段；`turnover` 定义为 `累计绝对成交名义额 / initial_cash` [源码 paper L298-299, episode L294-295]；`max_drawdown` 只在每个执行日按 `opening.Close` 盯市更新，`peak_equity` 初始为 initial_cash，`max_drawdown = max(已有, 1 - equity/peak)` [源码 paper L410-415, episode L540-544]。

### 1.4 `planning.py`（人工调仓清单）

- 常量 `LOT=100`、`MARKET_TZ=UTC+8`；默认 `fee_bps=5`、`min_fee=5`（**估算假设，不是券商事实**）[源码 L10, 50, 142]。
- `validate_portfolio`：只接受 `cash/positions/fee_bps/min_fee/as_of`；`positions` 最多 20 项，每项必须恰好 `symbol/quantity/available_quantity`；六位代码不重复；`quantity/available` 必须是 int 且 `0 <= available <= quantity <= 1e10`；`cash` 等通过 `_number`（`type in (float,int)`、有限、`0..maximum`；`Decimal(str(value))`）；`as_of` 必须为带时区的 ISO 时间；输出 `positions` 按 `symbol` 排序 [源码 L17-51]。
- `_fee(notional, rate, minimum)`：`max(notional*rate, minimum).quantize(Decimal("0.01"), ROUND_CEILING)`；`notional == 0` 时返回 `Decimal(0)` [源码 L61-62]。即**最低佣金 + 向上取整到分**，空成交不收最低费。
- `build_plan(allocation, portfolio=None, quotes=None, now=None)` [源码 L92-209]：
  - `now = (now or _now()).astimezone(MARKET_TZ)`；`allocation` 原样取 10 个字段（strategy_id/version、universe_version、price_basis、signal_date、execution_date、next_execution_date、snapshot_id、source）写入 plan。
  - `allocation["status"] != "success"` → 立即返回 `status="data_blocked", action="data_blocked", reason="固定池信号数据不完整，暂不能形成策略方案。"`，不校验权重、不取报价 [源码 L100-102]。
  - 权重校验：非空、键六位代码、权重为有限 `int/float`、`0 <= w <= 1`、`sum <= 1 + 1e-9`，否则 `ValueError("非法目标权重")` [源码 L103-106]。
  - `due = action == "rebalance" and execution_date == now.date().isoformat()`；`status/action/reason`：到调仓日 → `allocation_ready / rebalance / "本次为策略调仓日。"`，否则 `allocation_ready / wait / "未到策略调仓日，等待下次执行；不按盘中变化临时换仓。"` [源码 L107-109]。
  - 到调仓日且 `(now.hour, now.minute) >= (15, 0)` → `status="expired", action="wait", reason=...`，早返回（即使无 portfolio）[源码 L110-112]。
  - `portfolio is None` → `allocation_ready` + warning `"已有目标权重；计算份额差额需要 /portfolio 输入现金和持仓。"`，`orders=[]` [源码 L113-115]。
  - 校验 portfolio 后：`managed = positions ∩ weights`；`unmanaged_positions = positions - weights`（池外持仓不卖出、不计入策略权益）。`stamp = as_of 转 MARKET_TZ`；若 `stamp.date() != now.date()` 或 `stamp > now + 60s` → `needs_input`（`"请更新当日现金、持仓及可卖份额；旧持仓仅供查看。"`）[源码 L118-125]。
  - `not due` → 直接返回（仍保留 `allocation_ready` + portfolio，不取报价）[源码 L126-127]。
  - 待处理 `symbols = sorted({w>0 的目标} ∪ {managed 中有持仓的代码})`；`_prices(quotes, symbols, now)`：
    - 每标的从 `quotes["data"]` 找 `symbol` 行；`price = _number(latest_price)`、`stamp=fromisoformat(quote_time)`；要求 `price > 0`、`stamp.tzinfo` 非空、且（`recent=True` 时）`stamp.astimezone(MARKET_TZ).date() == now.date()`；`age = now - stamp`；拒绝 `age < -60`（未来超过 60s）以及（`recent=True` 时）`age >= 300`（超过 5 分钟）。任一出错 → 收集错误文案 `"{symbol} 缺少当日五分钟内的有效实价"`（或 `recent=False` 的“非未来且带来源时间”）[源码 L65-82]。
    - 有错误 → `status="quotes_blocked", action="data_blocked"`, `orders=[]`，`warnings` 追加错误，**保留 target_weights** [源码 L129-133]。
  - `rate = Decimal(str(fee_bps))/10000`、`minimum = Decimal(str(min_fee))`；`cash = Decimal(str(cash))`；`equity = cash + Σ price*managed.quantity`（只算受管持仓）；`equity <= 0` → `needs_input`（“本策略可用权益为零…”）[源码 L134-139]。
  - `reserve = equity * (max(0, 1 - sum(weights)))`（留出现金比例）；`current[s]` 取 managed 数量（缺省 0）；`desired[s] = int(equity * w / price / LOT) * LOT`（按参考价、向下取整手数；`int()` 截断）[源码 L144-149]。
  - **先卖后买**：遍历 `symbols`（升序），`difference = current − desired`；`difference <= 0` 跳过；`amount = min(difference, available_quantity)`；若 `amount != current`（即不是全清）则 `amount = amount // LOT * LOT`（零股只在全部清仓时出现）；`amount < difference` 记为限制 `"{s} 可卖量或交易单位限制，未能全部减至目标"`；`value = price * amount`；`fee = _fee(value, rate, minimum)`；若 `fee > value` → 限制 `"{s} 卖出金额不足估算费用，未生成该项"` 并跳过；否则 `cash += value - fee`、`current -= amount`，订单 `{"symbol","side":"sell","quantity":amount,"reference_price":float(price),"estimated_fee":float(fee),"depends_on_sales":[]}` [源码 L150-170]。
  - `plan["cash_after_conditional_sales"] = float(cash)` [源码 L170]。
  - **条件买入**（依赖卖出完成后的现金，**不把卖出款当已结算现金承诺，但预算按条件卖出后现金计算**）：买入顺序 `sorted(symbols, key=lambda s: (rank.get(s,100), s))`，`rank` 取 `allocation["data"]` 的 `rank`（缺省 100）；`difference = max(0, desired − current) // LOT * LOT`；`budget = max(0, cash - reserve)`；二分查找最大整数手数 `low ∈ [0, difference//LOT]` 满足 `price*middle*LOT + _fee(price*middle*LOT, rate, minimum) <= budget`；`amount = low*LOT`；`amount < difference` → 限制 `"{s} 费用、现金或现金保留比例限制，买入量低于理论目标"`；若有量，`value=price*amount`、`fee=_fee(value)`、`cash -= value+fee`、`current += amount`，订单 `depends_on_sales = list(sales)`（所有卖出代码）[源码 L171-194]。
  - 最终 `cash < 0` 或任一 `current < 0` → `ArithmeticError("计划违反现金或只做多约束")`；`rows` 每标的：`current_quantity`（原始受管数量）、`target_weight`、`target_quantity`（desired）、`planned_quantity`、`difference = planned − original`、`reference_price` [源码 L195-201]。
  - 结束：`status="plan_ready"`，`action = "rebalance" if orders else "hold"`；`estimated_cash_after`、`estimated_fees = Σ estimated_fee`；`valid_until = min(各报价 quote_time + 5min, now + 5min, 当日 15:00)` 的 ISO 字符串；`warnings` 追加限制项与固定提示；`execution_status="not_executed"`；`_identity(plan)` 计算 `plan_id`（`plan` 去掉 `plan_id` 后以 `ensure_ascii=False, sort_keys=True, separators=(",",":"), allow_nan=False` 编码 + SHA-256）[源码 L202-209, 85-89]。
- `plan_rebalance(portfolio=None, allocation=None, now=None)`：未给 allocation 时调用 `data.get_etf_allocation(now=now)`；仅当 portfolio 非空、allocation success 且 action=rebalance 时才请求 `data.get_quotes(symbols)`；`ValueError/TimeoutError` → `quotes={"data":[],"warnings":[str(exc)]}`；最后 `build_plan`；若 allocation 含 `_snapshot` 则透传到 plan（`persist_plan` 再存入 store 并替换为 `snapshot_id`）[源码 L212-238]。
- `review_plan(store, run_id, now=None)`：取 run 的 `result["action_plans"][-1]`；无 `reference_prices` → `{"status":"no_reference", ...}`；否则 `data.get_quotes(sorted(references))`，`_prices(..., recent=False)`（只要求非未来、带时区、正价，不要求当日）；对每个报价，若 `quote_time <= 原 quote_time` → 记入 errors；`price_change = latest/old - 1`；`status = "success" if len(rows)==len(references) else "partial"`；返回 `run_id/plan_id/original_action/data/warnings/source/fetched_at/note`，**不含 return/费用/成交推断** [源码 L269-297]。`note` 明确“仅比较原方案后的标的价格，未计费用、分红或交易；未确认的清单不代表真实持仓或收益。”

### 1.5 `paper.py` 与 `paper_data.py`

**固定池**：`SYMBOLS = tuple(sorted(ETF_UNIVERSE))` = `("159915","510300","510500","511260","512480","512880","513100","513500","518880","588000")` [源码 data.py L17-22, paper.py L31]（顺序即字典序；同分破同分按此顺序）。`FEE = Decimal("0.0005")`（5bp 单边，**每笔成交**）；`UNIT = Decimal("0.000000000001")`（1e-12 数量精度）；`MAX_SESSIONS=1250`、`MAX_ATTEMPTS=2500`、`MAX_SUMMARY=600`、`MAX_TRACE_LIMIT=2000` [源码 L25-35]。

**创建会话 `create_session`**[源码 L165-252]：
- `start/end` 必须是精确 `YYYY-MM-DD`（`date.fromisoformat` 后 `isoformat()` 回比）；`history_source ∈ {"akshare","tencent"}`；`first > last` 或跨度 `> 366*6` 天 → 错误；`last = min(requested_last, today-1)`，若 `last < first` → 错误（今天始终排除）；`cash = _decimal(initial_cash)`，`0 < cash <= 1e9`。
- `days = validate_calendar(get_calendar() if calendar is None else calendar)`；`days[0] > first` 或 `days[-1] <= last` → 错误（必须覆盖区间与下一会话）；`evaluation = days[first..last]`；`1 <= len(evaluation) <= 1250` 否则错误。
- `first_pos = days.get_loc(evaluation[0])`；`prior_schedule = [(s,e) in weekly_schedule(days) if e <= evaluation[0]]`；要求 `first_pos >= 1` 且 `prior_schedule` 非空；`warmup_pos = days.get_loc(prior_schedule[-1][0]) - LOOKBACK`；`warmup_pos < 0` → `"Insufficient 60-session weekly signal warmup"`；`final_pos = days.get_loc(evaluation[-1])`；`expected = days[warmup_pos : final_pos+1]`（= 之前最后一次周信号日往前 60 个会话，到评价段末日）。
- `histories` 若非 None，必须是 dict 且键集合**恰好等于 10 个 SYMBOLS**；否则 `"Injected histories must cover the fixed ten ETF universe"`。
- 逐个 symbol：未注入时按 `history_source` 选 `get_history`（akshare）或 `get_tencent_history`（tencent），传 `expected[0]..expected[-1]`、`adjust="hfq"`；注入时要求 DataFrame+DatetimeIndex 并按 `expected` 范围切片；`frame.attrs["adjust"]` 必须为 `"hfq"`；`validate_frame(frame, expected, symbol)`；任一步失败都统一 `ValueError(f"{symbol}: paper history unavailable, incomplete, or invalid; no session created")`，**不泄露 provider 原始异常文本**（防泄漏未来价）[源码 L217-235]。
- `snapshot = {strategy_id, strategy_version, universe_version, price_basis:"hfq", source, metadata:{symbol:{source,adjust:"hfq"}}, dates: expected dates, calendar: days[warmup_pos : final_pos+2]（比 dates 多一个“下一会话”，用于周计划）, columns, prices: 每 symbol 的 5 列数值数组}`；`snapshot_id = _digest(snapshot)`（即 `json.dumps(...,ensure_ascii=False,sort_keys=True,separators=(",",":"),allow_nan=False)` 的 SHA-256）[源码 L236-247, 49-55]。
- `state = {version:1, session_id: uuid4().hex, snapshot, snapshot_id, initial_cash: str(cash), evaluation_dates: [...], cursor:0, account: _new_account(cash), benchmark: _new_account(cash), trajectory: []}`；`_folder(home, create=True)` + 文件锁 + `_save`（临时文件 + fsync + `os.replace`）；返回 `_public(state)` [源码 L243-252]。

**账户模型**：`_new_account(cash) = {"cash": str(cash), "positions": {s:"0" for s in SYMBOLS}, "fees":"0", "notional":"0", "peak_equity": str(cash), "max_drawdown":"0"}` [源码 L160-162]。**金额/份额/费用全部存字符串**，读入经 `_decimal(str)`。

**时间与目标**：
- `_as_of(state)`：`cursor>0` → `evaluation_dates[cursor-1]`；否则 `snapshot.dates` 中 `evaluation_dates[0]` 的前一个日期 [源码 L261-266]。
- `_target(state, observed, execution)`：用 `snapshot.calendar` 建 `weekly_schedule`；取满足 `signal <= observed` 且 `execution_date <= (execution or observed)` 的最后一个 `(s,e)`；从 `snapshot.prices` 取 signal 日收盘与 `signal - LOOKBACK` 日收盘：`momentum[s] = close[signal]/close[signal-60] - 1`（Decimal 除后再 float）；`rank_momentum(momentum, TOP_K=2)`；`action = "rebalance" if execution == scheduled else "wait"`；`cash_weight = float(Decimal(1) - Σ weights)`；返回 `signal_date/execution_date/target_weights/cash_weight/rankings` [源码 L269-285]。`execution` 为 `None`（已完成）时 action 恒 `wait`。
- `_observation(state)`：`observed=_as_of`、`execution = evaluation_dates[cursor]`（若未完成）、`snapshot.dates.index(observed)` 前 5 个会话（含当日）的 bars、`price_basis:"hfq"`、`program_target` [源码 L303-315]。
- `_public(state)` [源码 L318-335]：`status = completed/active`、`snapshot_id/source/strategy.../fee_bps=5/initial_cash`、`start=evaluation_dates[0]`、`training_cutoff=evaluation_dates[0]`、`completed_steps=cursor`、`planned_steps=len(evaluation_dates)`、`attempt_count=len(trajectory)`、`observation`、`account`、`benchmark`、`benchmark_definition="equal-weight buy-and-hold from first execution, same fees and prior-close sizing"`、`cash_benchmark_net_value=1.0`、`last_step`（最近一条轨迹，deepcopy）、`limitations` 5 条 [源码 L36-42]。
- 账户视图 `_account_view(state, account, day)`：用当日 `Close` 盯市：`equity = cash + Σ qty*close`；`net_value=equity/initial`、`total_return=equity/initial-1`、`fees`、`max_drawdown`、`turnover = notional/initial`、`turnover_definition="cumulative absolute traded notional / initial cash"`、`actual_weights = value/equity`（equity 为 0 时 0；实际 equity 恒 >0 除非初始现金 0 已被禁）[源码 L288-300]。

**`step_session` 流程**[源码 L418-499]：
- 参数：`action` 只接受 `"execute"/"hold"`；`decision_summary` 非 str 或 >600 字 → 无效（仍落盘 rejected）；`case_ids` 为 None 或 ≤10 个 `[A-Za-z0-9_-]{1,80}`；`audit_context` 可信入口：恰好 `run_id/model/protocol_id/prompt_version`，前三个为 1..200 字符且无控制字符，`prompt_version` 为 `>=1` 的 int；`expected_as_of` 必须匹配 `YYYY-MM-DD` [源码 L425-439]。
- 锁内 `_load`，`attempt_count >= 2500` → 错误；`expected_as_of != _as_of(state)` → 追加 `{"attempt": n+1, "step": cursor+1, "as_of": expected_as_of, "action":"invalid", "outcome":"rejected_stale", "advanced":False, "decision_summary":"", "case_ids":[], "fills":[], "generation":..., "error":"Paper session changed after observation; start a new research run"}`，`_save` 后 `raise ValueError(...)`（不返回新账户/行情）[源码 L442-452]。
- `before = {"observation": _observation(state), "account": _account_view(...)}`；`row` 初始含 `attempt/step/as_of/action(input 非 execute/hold 时记 "invalid")/decision_summary/case_ids/input/generation/outcome:"rejected"/fills/advanced:False` [源码 L453-460]。
- 无效参数 → `row["error"] = "Require execute/hold, a public summary of at most 600 characters, and at most 10 case IDs"`；已完成 → `outcome="rejected_completed"` + error；均不推进 [源码 L461-464]。
- 否则 `candidate = deepcopy(state)`，`with localcontext(prec=40)` [源码 L466-469]：
  - `execution = evaluation_dates[cursor]`；`previous = _bars(as_of)`、`opening = _bars(execution)`；`target = before.observation.program_target`。
  - `action == "execute" and target.action == "rebalance"` → `result = _execute(candidate.account, previous, opening, target.target_weights)`，`outcome="executed"`；否则 `outcome = "held" if action=="hold" else "no_rebalance"`（**execute 但当日非调仓日 → no_rebalance、无成交**）[源码 L473-478]。
  - `if candidate["cursor"] == 0`：`benchmark_weights = {s: Decimal(1)/len(SYMBOLS)}`（每个 0.1），`_execute(candidate.benchmark, previous, opening, benchmark_weights)`（**无论 action 是 execute 还是 hold 都建立基准首日仓位**）[源码 L479-481]。
  - `_mark(candidate.account, opening)`、`_mark(candidate.benchmark, opening)`（用执行日开盘的 `Close` 盯市）；`cursor += 1`；`row` 写入 `advanced=True, execution_date, fills=result.orders, target_quantities, fees, partial_or_unfilled, revealed_bars（execution 日 10 标的 5 列）, output={account:..., benchmark:...}` [源码 L482-490]。
  - 任何异常（含 `ArithmeticError`）：`row.update(outcome="failed", advanced=False, error="Paper execution failed; state did not advance", fills=[])`，删除 `execution_date/target_quantities/fees/partial_or_unfilled/revealed_bars/output`，**candidate 整体丢弃**，state 不推进；异常文本不暴露 [源码 L492-496]。
- 最后 `state["trajectory"].append(row)`，`_save(path, state)`，返回 `_public(state)` [源码 L497-499]。

**`_execute(account, previous, opening, weights)`（paper）**[源码 L371-407]：
1. `cash = _decimal(account.cash)`；`positions = {s:_decimal(account.positions[s])}`；
2. `equity = cash + Σ positions[s] * previous[s].Close`（**前收盘权益**）；
3. `desired[s] = (_decimal(weights[s]) * equity / previous[s].Close).quantize(UNIT, ROUND_DOWN)`（**按前收盘价定量**；1e-12 截断；只做多，权重为 0 时 desired=0）；
4. **顺序：`for side in ("sell","buy"): for symbol in SYMBOLS:`**（先全部卖出，再按固定池字典序买入）；
   - `delta = desired[symbol] - positions[symbol]`；卖时 `delta >= 0` 跳过，买时 `delta <= 0` 跳过；
   - `price = opening[symbol].Open`；
   - 卖：`quantity = (-delta).quantize(UNIT, ROUND_DOWN)`（即 desired 已是 1e-12 网格，卖全部差额）；
   - 买：`quantity = min(delta, cash / price / (1 + FEE)).quantize(UNIT, ROUND_DOWN)`（**现金/价格/(1+5bp) 上限**；不足则部分成交；`quantity <= 0` 跳过）；
   - `amount = quantity * price`；`cost = amount * FEE`；卖：`positions -= quantity; cash += amount - cost`；买：`positions += quantity; cash -= amount + cost`；`fees += cost`；`notional += amount`；订单 `{symbol, side, quantity: float, price: float, fees: float}` [源码 L379-399]；
5. `cash < 0` 或任一 `positions < 0` → `ArithmeticError("Paper account constraint violated")`；
6. 写回 `account`：`cash= str(cash)`、`positions={s:str(q)}`、`fees=str(_decimal(account.fees)+fees)`、`notional=str(_decimal(account.notional)+notional)`；
7. 返回 `{orders, target_quantities:{s:float(desired)}, partial_or_unfilled: any(positions[s] != desired[s]), fees: float(fees)}` [源码 L400-407]。

**盯市 `_mark(account, bars)`**：`equity = cash + Σ qty*bars[s].Close`；`peak = max(peak_equity, equity)`；`peak_equity=str(peak)`；`max_drawdown=str(max(max_drawdown, 1 - equity/peak))` [源码 L410-415]。

**状态校验 `_load`** [源码 L144-157]：文件 ≤ 50MB；`state["version"]==1`、`session_id==path.stem`、`_digest(snapshot)==snapshot_id`、`cursor` 为 int 且 `0 <= cursor <= len(evaluation_dates)`、`len(trajectory) <= 2500`；否则统一 `ValueError("Paper session unavailable or invalid")`，不泄露内容。`_path` 会话 ID 必须 32 位小写 hex，路径 resolve 后必须仍在 `paper/` 目录；`list_sessions` 忽略符号链接/非法文件名/坏文件，返回最多 100 条；`get_trajectory(limit)` 限制 1..2000 [源码 L80-87, 343-368]。

**`paper_data._parse_history`** [源码 L10-34]：七字段（`Date,Open,Close,High,Low,Volume`，注意腾讯列序是 Open,Close,High,Low，不是 OHLC）→ 重排为 `Open,High,Low,Close,Volume`；`rows` 非空 list 且 ≤640、每行恰 6 元素；index 必须无重复/无 NaN/无 tz/全为午夜、落在 `[start,end]`；全有限且 >0；OHLC 合法性；按 index 排序；`attrs` 写入 `source="Tencent Finance/web.ifzq.gtimg.cn/hfqday", fetched_at, adjust="hfq", symbol, limitation`。`get_tencent_history`：`adjust` 必须 `"hfq"`；market 前缀 `"sh"` if symbol starts with `"5"` else `"sz"`；单次 5s 请求、无重试、无回退、响应 ≤2,000,000 字节；任何非 ValueError 异常统一 `ValueError(f"Tencent hfq history failed ({type(exc).__name__})")`；ValueError 统一 `"Tencent hfq history unavailable or invalid"` [源码 L37-55]。

### 1.6 `episode.py`（时间隔离的模型交易 episode）

**常量与范围**：`VERSION=1`、`FEE=Decimal("0.0005")`、`UNIT=Decimal("0.000000000001")`、`MARKET_TZ=UTC+8`、`COLUMNS=("Open","High","Low","Close","Volume")`、`ACTIONS=("buy","increase","reduce","sell","hold","wait")`；`LIMITATIONS` 5 条；`MAX attempts=2500`、单文件 ≤50MB [源码 L24-36, 108, 117]。

**`create_episode`**[源码 L197-269]：
- 默认 `symbols=["510300"]`；必须 1..5 个互不相同的 `[15]\d{5}`；`histories` 若给出，键集合必须**恰好**等于 `symbols`；`history_source ∈ {"tencent","akshare"}`，默认 `"tencent"`。
- `start/end` 精确 `YYYY-MM-DD`；`first > last` 或 `last >= today` 或跨度 > 6 年 → 错误（**要求已完成历史日，today 排除**）。
- `cash = _decimal(initial_cash)`，`0 < cash <= 1e9`。
- 日历覆盖检查同 paper；`evaluation = days[first..last]`；`1 <= len(evaluation) <= 1250`；`first_pos = days.get_loc(evaluation[0])`，要求 `first_pos >= 66`（否则 `"Insufficient 66-session warmup"`）；`expected = days[first_pos-66 : final_pos+1]`。
- 逐 symbol：provider 或注入 frame；要求 DataFrame/DatetimeIndex；`attrs["adjust"]` 默认当 `histories` 注入时为 `"hfq"`，否则必须显式 `"hfq"`（`attrs.get("adjust", "hfq" if histories is not None else None) == "hfq"`）；按 `expected` 切片；`validate_frame`；`prices[s] = checked.to_numpy().tolist()`；`metadata[s] = {source≤200, adjust:"hfq", fetched_at≤80}`；任何失败 → `ValueError(f"{symbol}: episode hfq history unavailable, incomplete, or invalid; no episode created")`，不泄露原因 [源码 L236-252]。
- `synthetic = histories is not None and any(meta.source 小写含 "synthetic" 或 "fixture")`；`snapshot = {dates, symbols, prices, columns, metadata, price_basis:"hfq", sources: _source_snapshot(sources), source: "injected_synthetic" if synthetic else history_source}`；`snapshot_id = _digest(snapshot)`；`episode_id=uuid4().hex`；`state` 另含 `execution_dates`（evaluation dates）、`cursor:0`、`initial_cash:str(cash)`、`account:_new_account(cash, symbols)`、`steps:[]`、`attempts:[]`、`sample_origin: "synthetic_test" if synthetic else "historical_reconstruction"`、`opportunity:_opportunity(opportunity)`、`opportunity_locked: opportunity is not None`、`created_at: now(UTC).isoformat()` [源码 L253-265]。
- `_source_snapshot(sources)`：`sources=None` 时读 `knowledge/episode_pilot_sources.json`（不存在则错误，测试必须显式 `sources=[]`）；≤2MB、≤500 条；每行 dict；`source_id`（或 `id`）字符串去空白、≤150、唯一；`title` 字符串；`available_at` 通过 `_timestamp`（10 字符日期 → 当日 23:59:59.999999 +08:00；否则必须带时区的 ISO，`Z` 替换为 `+00:00`；≤80 字符）；无 `content` 时由 `facts` 中 `statement` 用 `\n` 拼接；`content` ≤50000；总 JSON ≤2MB [源码 L122-170]。

**时间隔离**：
- `_as_of(state)`：`cursor>0` → `execution_dates[cursor-1]`；否则 `snapshot.dates[65]`（第 66 个预热日 = 首个执行日前一交易日）[源码 L272-274]。
- `_available(state, as_of=None)`：`cutoff = 当日 15:00 +08:00`；返回 `sources` 中 `_timestamp(available_at) <= cutoff` 的 deepcopy；即**当日收盘后发布的资料在当日不可见**（日期精度资料按当日 23:59:59 保守处理，故当天不可见，次日才可见）[源码 L298-300]；注意与 `trajectory._when` 的日期精度处理一致（均按日末 +08:00）[源码 trajectory L148-158]。
- `_metrics(state, symbol, as_of=None)`（用截至 `as_of` 的该标的所有 bars；prec 默认 28 的 Decimal 运算后转 float）[源码 L303-325]：
  - `price = current close`；
  - `return_{1,5,20,60}d = current / closes[-count-1] - 1`；
  - `ma_{5,20,60}d = mean(closes[-count:])`（Decimal 求和 / count）；
  - `volatility_20d_annualized`：取最近 20 个日收益（`closes[i]/closes[i-1]-1`，i 从 len-20 到 len-1，即 20 个数），均值、样本方差 `Σ(r-mean)^2/19`、`sqrt * sqrt(252)`；
  - `max_drawdown_20d`：从 `closes[-20]` 起（peak 包含首日）逐日更新 peak=max(peak, close)、drawdown=max(drawdown, 1 - close/peak)；
  - `volume_ratio_vs_previous_20d = 最后一日 volume / mean(rows[-21:-1] 的成交量)`（前 20 日均量，不含当日）；
  - `distance_from_20d_high = current / max(rows[-20:] 的 High) - 1`。
- `_metric_refs`：每 symbol 的每个 metric 名：`metric:{symbol}:{day}:{name}`；再加 6 个组合指标：`metric:portfolio:{day}:{equity|exposure|pnl|fees|max_drawdown|turnover}` [源码 L328-333]。
- `analyze_episode`：`symbol` 必须在 universe；`lookback` 1..120；返回截至 `as_of` 最近 `lookback` 根 bars（最多 121）、`metrics`、`metric_refs`、`account`、`source`、`limitations` [源码 L412-426]。
- `search_episode_evidence`：`query` ≤500、`limit` 1..10；`visible=_available`；`tokens=query.casefold().split()`；有 token 时保留 `json.dumps(row, ensure_ascii=False).casefold()` 包含任一 token 的行；排序 `key=(_timestamp(available_at), source_id), reverse=True`；返回 `sources/items`（各取前 limit）、`source_ids`、`scope` [源码 L429-440]。

**决策契约（episode 层）`_validate_decision`**[源码 L443-504]：
- `decision` 必须 dict 且 JSON ≤30000 字节；`action ∈ ACTIONS`；`symbol` 非 None 时必须在 universe；`reasoning_summary` 去空白后 1..3000；`hypothesis` ≤1000（str）；`alternatives` 3..6 个 dict，每个 `action ∈ ACTIONS`、`reason` 1..1500；`risk_plan`、`management` 必须是 dict；`risk_plan.max_loss_pct` 若存在须 `0..100`（Decimal）；`uncertainties` ≤20 个 str 且各 ≤1000；`evidence_ids` ≤10、唯一、属于当时 `_available` 的 source_id；`metric_refs` ≤20、唯一、属于当时 `_metric_refs(state)` [源码 L443-480]。
- `hold/wait`：`target_weight` 必须为 None；`buy/increase/reduce/sell`：`symbol` 必须非 None；`target_weight` 为 Decimal 且 `0..0.6`；用 `_as_of` 收盘价算 `equity` 与 `actual = qty*close/equity`；语义：
  - `buy`：当前数量必须为 0 且 `weight > 0`；
  - `increase`：当前数量 >0 且 `weight > actual`；
  - `reduce`：当前数量 >0 且 `weight < actual`；
  - `sell`：当前数量 >0 且 `weight == 0`（必须精确 0）；
  否则抛错。`result["target_weight"] = float(weight)` [源码 L481-503]。
- 注意：`episode._validate_decision` 对 `risk_plan`/`management` 只查类型，不查内部键；`trajectory.validate_decision` 另有更严格的键集合/动作语义，二者是**两道不同的门**，都要保留 [源码 episode L443-504, trajectory L80-145]。

**`_execute(account, previous, opening, targets)`（episode）**[源码 L507-537]，与 paper 的差异：
- 仅对 `targets` 中显式给出的 symbol 计算新目标：`desired = dict(positions)`（先复制现有持仓）；对 `(symbol, weight)`：`desired[symbol] = (weight*equity/previous[symbol].Close).quantize(UNIT, ROUND_DOWN)`；其余 symbol 数量保持不变（不因未给出目标而清仓）；
- 遍历 `for side in ("sell","buy"): for symbol in positions:`（**positions 的键序 = 创建账户时 symbols 列表顺序**，不是排序；`_new_account(cash, symbols)` 按传入 symbols 顺序建 dict；episode 不做 `sorted`，与 paper 的字典序固定池不同）[源码 L173-175, 516-520]；
- 卖：`quantity = (-delta).quantize(UNIT, ROUND_DOWN)`；买：`quantity = min(delta, cash/price/(1+FEE)).quantize(UNIT, ROUND_DOWN)`；`amount = quantity*price`、`fee = amount*FEE`；更新仓位与现金（卖加 `amount-fee`，买减 `amount+fee`）；`fees/notional` 累加；`fills` 元素 `{symbol, side, quantity:float, price:float, notional:float, fees:float, price_basis:"hfq"}` [源码 L521-531]；
- 约束 `cash < 0 or any(q < 0)` → `ArithmeticError("Episode account constraint violated")`；写回字符串；返回 `{fills, fees:float, target_quantities:{s:float(desired)}, partial_or_unfilled: any(positions[s] != desired[s])}` [源码 L532-537]。
- **不设 `localcontext(prec=40)`**：在 `decide_episode` → `_execute` 链中，所有 Decimal 除法/乘法按 Python 默认 context `prec=28` 执行 [源码 L586-590；本地验证 `getcontext().prec == 28`]；`_baseline` 同理。只有 `paper.step_session` 的 `_execute`/基准首日 `_execute` 在 `prec=40` 内；`paper._baseline` 不存在（paper 无 `_baseline`）[源码 paper L466-481]。**移植时 paper 与 episode 的除法精度按不同上下文处理，或统一用足够高精度后做 1e-12 截断并做 tie 测试。**

**`decide_episode`**[源码 L573-609]：
- 锁内 `_load`；`len(attempts) >= 2500` → 错误；`expected_as_of != _as_of` → 追加 `{"status":"rejected_stale","expected_as_of":str(... )[:80],"run_id":...(100)}`，`_persist` 后 `raise ValueError("Stale episode observation; no action executed or later prices returned")`；`cursor >= len(execution_dates)` → `"Episode is completed"`。
- 校验决策后：`day=_as_of`、`execution=execution_dates[cursor]`；`before=_account_view(state, account, day)`；`targets = {} if hold/wait else {symbol: weight}`；`result=_execute(account, _bars(day), _bars(execution), targets)`；`_mark(account, _bars(execution))`；`after=_account_view(account, execution)`；`available={source_id: source for s in _available(state, day)}`；`metric_data=_metric_values(state, day, before)`（指标绑定“决策前”的账户组合值）；`tool_log = audit.pop("tool_log", [])`；`row` 含 `step_id:uuid4().hex, as_of, execution_date, advanced:True, decision, portfolio_before, portfolio_after, fills, fees, execution, tools, evidence(list), metrics(dict), metric_refs, generation, snapshot_id, engine_version, audit_attached:bool`；`steps.append(row)`、`attempts.append({"status":"executed","step_id","as_of"})`、`cursor += 1`、`_persist`；返回 `{**_observe(state), "step": row, "last_step": row, "advanced": True}` [源码 L573-609]。
- `_persist`：先 `json.dumps(state, ensure_ascii=False, allow_nan=False)` 若 >50MB → `ValueError("Episode storage limit reached; state was not advanced")`；再 `_save`（同 paper 的临时文件+fsync+replace）。异常（如 `os.replace` 失败）不会推进；测试用 patch 验证重启后仍为 0 步 [源码 L115-119, tests/test_episode.py L186-195]。
- `_observe(state)` [源码 L377-391]：`episode_id/status/as_of/snapshot_id/symbols/sample_origin/price_basis:"hfq"/fee_bps:5/opportunity/steps_completed/account/metric_refs（只含 metric:portfolio:*）/last_decision/last_steps（最近 3 条 _recent_step）/position_anchors/next_session_date/lifecycle_open/limitations`。
- `_recent_step(row)` 只投影 `{step_id, as_of, execution_date, decision, portfolio_before, portfolio_after, fills, generation}`，**不递归带 tools** [源码 L344-347]。
- `_position_anchors` [源码 L350-374]：从已落盘 steps 推导：只考虑 `execution_date <= current_day`；每 step 每 symbol，`after==0` → 移除锚点；若 `before==0` 且 `decision.action=="buy"` 且 `decision.symbol==symbol` 且该 step 有该 symbol 的 `buy` 且 `quantity>0` 的 fill → `anchors[symbol]=_recent_step(row)`；最终只返回“当前账户持仓 >0 且有锚点”的 symbols。注入到 opportunity 的 `position_anchors` 被忽略 [源码 L361-374；tests L361-382]。
- `sample_origin`：`_sample_origin`：state `sample_origin=="synthetic_test"` → synthetic_test；else 若 `steps` 非空且所有 `row["generation"].get("model_run") is True` → `model_run`；否则 `historical_reconstruction`（缺步骤/任一非 True 均退回 historical_reconstruction）[源码 L336-341]。
- `attach_episode_audit(home, id, step_id, tool_log)`：`tool_log` 为 list ≤100，追加/不可变幂等；`audit_attached` 已 True 且新值不同 → `"Episode tool audit is immutable"`；返回 `{episode_id, step_id, audit_hash:_digest(checked), tool_count}` [源码 L612-632]。
- `_validate_decision` 之前的 `expected_as_of` 检查在锁内完成；并发写只有观察值一致的才可能推进一次（`test_concurrent_writers_can_advance_a_frozen_observation_only_once`）[源码 tests/test_episode.py L172-184]。

**四项反事实 `_baseline`**[源码 L635-669]：
- 名称/规则：`cash`（全现金，`total_return=0`）；`buy_hold_50pct`（第 0 个执行日以 50% 权重买 `symbols[0]`；之后无指令）；`delayed_3_sessions_50pct`（第 3 个执行日以 50% 权重买 `symbols[0]`）；`fixed_momentum_60_2_weekly`（每个执行日检查 `previous_day` 与 `day` 的 ISO 周 `(year, week)` 是否不同；不同则用 `closes[index-1]/closes[index-61]-1` 算 momentum，`rank_momentum(momentum, 2)` → 每槽 0.495；否则空 targets）[源码 L635-657]。
- 每个 baseline 从全新 `_new_account(initial_cash, symbols)` 开始，每个执行日 `previous_day = dates[index-1]`、`day = dates[index]`；`_execute(account, _bars(previous_day), _bars(day), targets)`；`_mark`；`records.append({"date": day, "account": _account_view(state, account, day), "fills": fills})`；`metrics = _account_view(state, account, execution_dates[-1])`；最终 `{id, metrics, daily, assumptions:{fee_bps:5, quantity_basis:"previous_close_equity", fill:"next_session_open", initial_weight:.5|None, symbol:symbols[0]|None, slots:2|None, slot_weight:.495|None, universe_scope:"declared episode symbols; this is not the original full ten-ETF universe", universe: symbols, delay_sessions:3|0, no_automatic_liquidation:True}}` [源码 L657-669]。
- `_review(state)`：`cursor != len(execution_dates)` → `ValueError("Result and counterfactual review requires a completed episode")`；`final = _account_view(...)`；`baselines = [_baseline 四项]`；每项加 `excess_return_vs_episode = baseline.total_return - final.total_return`；返回 `{episode_id, status:"completed", summary:final, lifecycle_open, counterfactuals, counterfactual_design:"pre-registered deterministic comparisons; not causal estimates", lifecycle_note:"Remaining positions are marked at the final close; no model exit is inferred or forced.", limitations}` [源码 L672-683]；`review_episode` 若有 `public_review` 也带回 [源码 L686-691]。
- `save_episode_review`：要求完成；`state["public_review"]` 已存在且不同 → `"Saved public review is immutable"`；存 `{"review": review, "generation": audit_context}`；返回 `review_hash=_digest(checked)` [源码 L694-707]。
- `episode_trajectory`：`opportunity` 合并 `symbols/initial_as_of(snapshot.dates[65])/price_basis/initial_cash`；`steps` 完整 deepcopy；`result`；`review`；`review_generation`；`program_result = _review(state) if completed else None`；`limitations` [源码 L710-723]。

**`episode_runner`/`paper_runner`/`episode_runtime`**：编排层（逐日调用 agent、预算 150 步、只计本 run 推进、失败保留已执行步），不在本次回测内核范围，但 `run_episode`/`run_session` 的计数与停止语义已由 tests 覆盖；Rust 若只移植内核，这些可留在 Python 或作为上层。

### 1.7 `trajectory.py`（契约/验收/渲染）

**`validate_decision(decision, *, symbols, evidence_ids, metric_refs, portfolio=None)`**[源码 L80-145]：
- 严格键集合 `_DECISION_KEYS` 恰好 11 个：`action, symbol, target_weight, reasoning_summary, hypothesis, evidence_ids, metric_refs, alternatives, risk_plan, management, uncertainties`；未知/缺失键 → `ValueError`（模型不能提供 quantity/price/cash/fills/private_reasoning 等）[源码 L16-17, 87-88]。
- `action ∈ ACTIONS` 且 `symbol ∈ symbols`；`target_weight` 为 None 或 `0..0.6` 的有限 `int/float`（`bool` 拒绝）；`buy/increase` 权重必须 >0；`sell` 权重必须 ==0；若 portfolio 可解析出 quantity（支持 dict positions、list of dict、或数值）：`increase/reduce/sell/hold` 要求 quantity>0；`buy/wait` 要求 quantity==0；`increase` 权重必须 > current_weight；`reduce` 必须 < current_weight；`hold/wait` 若 weight 非 None 必须与 current_weight 差 ≤1e-9；否则拒绝 [源码 L89-114]。
- 文本与引用：`reasoning_summary` 非空去空白 ≤3000；`hypothesis` ≤1000；`evidence_ids` ≤10、去重、全部属于入参 allowed；`metric_refs` ≤20、去重、全部属于 allowed；`alternatives` 3..6 个，每个严格 `{action, reason}`，action 不重复且合法，reason 1..1000；`risk_plan` 严格键 `{invalidation, exit_conditions, review_triggers}` + 可选 `max_loss_pct`（0..100）；`exit_conditions`/`review_triggers` 接受 str（归一为 `[str]`）或 1..10 个非空文本；`management` 严格 `{what_changed, prior_thesis_status, why_action_now}`，`prior_thesis_status ∈ ("new","supported","weakened","invalidated","unchanged")`；`uncertainties` ≤10 个非空文本 [源码 L115-145, 13-14]。
- 返回 deepcopy 并归一化后的对象，**不修改入参** [源码 L88, tests L67-75]。

**`assess_episode(trajectory, review=None)`**[源码 L230-382]：
- `steps` ≤2000；按 `_when(row.as_of)` 检查严格递增；逐 step 重新 `validate_decision`（allowed symbols 来源 = trajectory.symbols + 各 step decision.symbol；allowed evidence/metrics = 该 step 的 evidence/metrics 条目 ID）；`tools` 中须有 `status ∈ ("success","ok","completed")`、`name` 字符串、`call_id` 真值、且含 `result` 的成功调用；每个成功工具 `as_of` 必须存在且 `<= step.as_of`；每个 evidence ref 必须能在该 step 的 evidence 条目中找到且其 `available_at/as_of/published_at <= step.as_of`，且 `_contains(tool.result, ref)`；每个 metric ref 不仅要在 metrics 条目里，还要 `value` 与工具原返回中绑定值一致（`_metric_values` 在工具 result 中递归查找，depth ≤15；支持 `{ref: {...value...}}`、`{metric_ref: ref, value: ...}`、`{metric_refs:[ref], metrics:{...}}` 三种紧凑形式）；entry/position_managed/exit/final_position_flat 的判定规则见源码 L319-354；任一 step 有 `portfolio_after` 且 symbols 集合存在时检查所有 symbol 的 `_position(final_portfolio, s)[0] == 0`；`exit_filled = exited and final_position_flat`；`position_managed` 需要 `entry_time` 之后某时点 `before_quantity` 非零且 action ∈ hold/increase/reduce [源码 L320-341]。
- `review_recorded` = 有 explanation 字段（summary/thesis_outcome/decision_errors/analysis/lessons/outcome 任一非空）；`counterfactual_recorded` = review 里有 counterfactuals/counterfactual/benchmarks 非空，或 `program_result.counterfactuals` 非空 [源码 L212-217, 351-353]。
- 分类：lifecycle 全通过 → `closed_trade_episode`；否则全 `wait` 且未入场 → `declined_opportunity`；有入场 → `open_trade_episode`；否则 `incomplete_episode`。`complete = origin ∈ ORIGINS && base_keys 全通过 && (lifecycle || declined_opportunity)`；`countable_model_episode = complete && lifecycle && origin=="model_run" && generation_recorded`；`domain_quality_review.status = "pending_human"`（恒不自动通过）；`gaps` 去重列表；输出 `research_chain_complete/structurally_complete/lifecycle_complete` 同值等 [源码 L354-382]。
- `render_episode`：纯格式化（中文 Markdown，数字、真实工具调用、前后账户、成交、结果、反事实、`## 事后结果` 之后才放 ex-post 内容；末尾“完整性验收”+gaps）；不计算新事实 [源码 L385-431]。

### 1.8 缺失/失败/阻断语义总表

| 场景 | 行为（均 [源码]） |
| --- | --- |
| backtest 任一标的历史缺日/多日/零量/非正/非有限/非法 OHLC | `ValueError`，不取交集不缩池；失败实验仍 `record_experiment(status=failed,error=snapshot_id?)` 后 re-raise |
| backtest 日历不覆盖区间+下一会话 / 热身不足 / 评价会话 <4 | `ValueError`（`"calendar"`/`"warmup"`/`"Need at least four..."`）；失败落档 |
| backtest 今天的数据 | 排除：`last = min(last, yesterday)` |
| backtest 留出重复查看 | `holdout_previously_viewed` 由已完成实验的 `[holdout_start,holdout_end]` 重叠决定；随结果落档 |
| planning allocation 非 success | `status=data_blocked, action=data_blocked`，`orders=[]`，不取报价 |
| planning 目标权重非法 | `ValueError("非法目标权重")` |
| planning 报价缺失/过期/未来/无效 | `status=quotes_blocked, action=data_blocked`，`orders=[]`，保留 `target_weights` 与 `warnings` |
| planning portfolio 缺失 | `allocation_ready`，`orders=[]`，warning 提示输入 `/portfolio` |
| planning portfolio 旧或未来（`as_of` 不是今天或 > now+60s） | `needs_input`，`orders=[]` |
| planning 到调仓日 15:00 后 | `status=expired, action=wait`，`orders=[]`；即使无 portfolio 也如此 |
| planning 池外持仓 | 保留 `unmanaged_positions`，不卖出、不计入 `equity` |
| planning 可卖量不足/非整手 | 全清允许零股；部分卖出按 100 份向下取整；限制写入 `warnings`，不生成超额卖单 |
| planning 费用/现金不足 | 买单按 100 份二分预算、不低于 0 现金；费用高于卖出额则不生成卖单；均写限制提示 |
| planning 成交 | **从不产生成交**：`execution_status="not_executed"`，只估算；`review_plan` 仅比价，不推断成交/收益 |
| paper 创建：任一固定池缺日/非法/hfq 不符/日历/热身不足/跨度/现金非法 | `ValueError`（`paper history unavailable...`/`warmup`/`calendar`）；不创建会话文件；provider 原文不泄露 |
| paper 今天 | 排除；`last <= today-1` |
| paper 决策观察过期 | 追加 `rejected_stale` 轨迹；`ValueError("Paper session changed after observation; start a new research run")`；不返回新账户/行情 |
| paper 非法 action/summary/case_ids | 追加 `rejected` 记录，不推进 |
| paper 已完成后再 step | `rejected_completed`，不推进 |
| paper 执行异常 | 候选账户丢弃，state 不推进；轨迹 `failed`，不写未来字段；错误文本通用 |
| paper 状态文件被篡改/哈希不符/超 50MB/ID 非法 | 统一 `ValueError("Paper session unavailable or invalid")`；不泄露内容 |
| paper 成交 | Decimal 实际撮合；不足现金的部分买单 `partial_or_unfilled=True`，无负现金/负持仓；跳空可改变实际权重 |
| paper 基准 | 首执行日按 10×0.1 权重撮合（同费用、同前收盘定量）；逐日按开盘 Close 盯市；`cash_benchmark_net_value=1.0` |
| episode 创建：任一 symbol 缺日/非法/复权不符/日历/66 日热身不足/范围/现金非法 | `ValueError`（`"...incomplete..."`/`"warmup"`/`"calendar"`）；不创建目录/文件；provider 原文不泄露 |
| episode 注入 histories 未恰好覆盖显式 symbols | `ValueError("Injected histories must exactly cover the explicit symbols")` |
| episode 决策 stale | 追加 `rejected_stale` attempt；`ValueError("Stale episode observation; no action executed or later prices returned")`；不推进、不返回后续价 |
| episode 决策非法（字段/权重/动作语义/引用未知/证据不可得） | `ValueError`；不推进、不留 step（attempts 不增加，除 stale 外） |
| episode 已完成/attempt 超 2500 | `ValueError` |
| episode 保存失败（`os.replace` 等） | 异常传播但状态不推进（临时文件清理）；重启后 cursor/account 保持 |
| episode 复盘前/完后 | 未完成调用 `review_episode`/`save_episode_review` → `ValueError("...completed...")`；已完成允许；复盘不可变（`immutable`） |
| episode 到期仍有持仓 | 不自动平仓；`lifecycle_open=True`；结果按最后收盘盯市；样本类型 `open_trade_episode` |
| trajectory 决策含 quantity/price/cash/fills 等 | 严格键检查 → `ValueError` |
| trajectory 引用未观察来源/指标、指标值被改写、工具缺失、成交时间不晚于决策 | 相应 check 置 False 并进 `gaps`，不自动通过 |
| trajectory 采样来源 | `model_run` 需所有 step generation.model_run True；否则 `historical_reconstruction`；注入 fixture 含 synthetic/fixture → `synthetic_test`；质量恒 `pending_human` |

---

## 2. Rust 复制路径与 crate 调研

### 2.1 vectorbt 的职责能否用 Rust 标准逻辑重写

**可以。** vectorbt 在 qagent 中只做以下事，全部可以用一个显式账本循环表达：

1. 把 `targets`（行×列权重，`NaN` 表示无指令）通过 `val_price=-inf` 解释为：目标数量 = 目标权重 × **前收盘权益** / **前收盘价**；`equity` 前收盘 = `cash + Σ holdings*close`（`equity.iloc[i-1]`）。
2. 在每行同一开盘价 `opening.iloc[i]` 上，按 `call_seq="auto"` 先卖后买：卖单释放现金，买单受共享现金与费用约束（`allow_partial=True` 可部分成交）；所有列共享一个现金池（`cash_sharing=True, group_by=True`）。
3. `fees=fee` 按订单名义额比例收取；`direction="longonly"` 禁止做空；`log=True` 记录订单。
4. 逐日 `equity = cash + Σ holdings*close` 盯市（`value()`），`cash()`、`assets()`（数量）输出；行内更新由 `update_value=False` 控制（**语义未逐项核对**，但 qagent 测试与注释要求“同一前收盘权益分母”）。
5. 订单记录 `(idx, col, side, size, price, fees)` 用于生成 `details.orders` 与汇总。

**建议**：Rust 内核直接实现“显式账本循环”，不要尝试复刻 vectorbt 的通用订单引擎；所有“份额单位”保持 f64（与 Python 一致），不要引入 Decimal 到 backtest，否则与 vectorbt 浮点行为/测试（`assertAlmostEqual`、`np.allclose(atol=rtol=1e-8)`）不一致。

伪代码（与源码/测试对齐，[推断] 步骤，不涉及 vectorbt 内部近似排序）：

```rust
// 输入: dates[0] = 预热日(前收盘), dates[1..] = 评价日; target[i][s] ∈ {None(无指令), Some(w)}
// 注意: 第 0 行无指令; 第 i>=1 行以 close[i-1] 定量、以 open[i] 成交、以 close[i] 盯市
let mut cash = initial_cash;
let mut qty = vec![0.0; S];
for i in 1..n {
    let prev_close = &close[i-1];
    let prev_equity = cash + (0..S).map(|s| qty[s] * prev_close[s]).sum::<f64>();
    // 同一权益分母: 所有目标基于 prev_equity/prev_close
    let desired: Vec<f64> = (0..S).map(|s| match target[i][s] {
        Some(w) => w * prev_equity / prev_close[s],
        None => qty[s], // 无指令: 保持数量
    }).collect();
    // 先卖: 只在 target 有指令的行对需要减少的标的卖出 (全差额)
    for s in 0..S {
        if target[i][s].is_some() && desired[s] + eps < qty[s] {
            let q = qty[s] - desired[s]; // 允许浮点; 具体是否截断/取整需对齐 vectorbt
            let price = open[i][s];
            let fee = q * price * fee_rate;
            qty[s] -= q;
            cash += q * price - fee;
            record_order(date[i], s, Sell, q, price, fee);
        }
    }
    // 再买: 按固定顺序; 现金不足时部分成交
    for s in 0..S {
        if target[i][s].is_some() && desired[s] > qty[s] {
            let price = open[i][s];
            let want = desired[s] - qty[s];
            let affordable = cash / price / (1.0 + fee_rate); // 此式来自 paper/episode; vectorbt 精确式待核对
            let q = want.min(affordable);
            if q > 0.0 {
                let amount = q * price; let fee = amount * fee_rate;
                qty[s] += q;
                cash -= amount + fee;
                record_order(date[i], s, Buy, q, price, fee);
            }
        }
    }
    // 盯市 & 明细
    let equity = cash + (0..S).map(|s| qty[s] * close[i][s]).sum::<f64>();
    // partial = any target non-null && !allclose(qty, target*prev_equity/prev_close, atol=1e-8, rtol=1e-8)
}
```

> `partial_or_unfilled` 的语义（[源码 backtest.py L44-54]，本轮已用 Python 实跑 `test_shared_cash_next_open_sell_before_buy_and_cost` 的输入 [本地验证]）：`partial = target.notna().any() and not np.allclose(holdings, quantities, atol=1e-8, rtol=1e-8)`，`quantities = target * equity[i-1] / close[i-1]`。qagent 自己生成的 `rotation_targets` 与等权 benchmark 在“有指令的行”会把**所有列**写成数值（未选中为 0.0），所以 `target.notna().any()` 的行不含 NaN；实测该用例 3 个 daily 行的 `partial_or_unfilled` 全为 `False`，`orders` 为 `[buy a, sell a, buy b, sell b]`，day2 的 `target_quantities = {'a':0.0,'b':9.8950995}` [本地验证]。**仅当调用方直接给 `simulate` 传“部分列 NaN”的行时**，NaN 才会让 `np.allclose` 为 False（此时 `target_quantities` 会含 NaN，且 `run_backtest` 的 `allow_nan=False` 哈希/落档会出问题）；Rust 应保留 `Option<f64>` 或等价的 NaN 语义并拒绝部分 NaN 的外部输入，或与 Python 一样按 NaN 规则处理——不要自行把 NaN 当“保持当前仓位”。**这是最容易“看起来对、数值不一致”的地方；落地前把 `target_quantities`、`partial_or_unfilled`、`orders` 逐行写进 golden。**
- 订单数量是否与 vectorbt 完全一致（是否对 f64 做最小单位截断、`allow_partial` 截断式）本轮未核对 vectorbt 源码 → 在 Rust 原型前先用 Python 打印 `orders.records` 与 `daily` 的完整浮点值作为 golden，按同样输入对齐到 `<1e-9` 或逐位；若不能逐位一致，记录差异并明确“允许的数值误差”。
- `call_seq="auto"` 近似排序可能让订单记录顺序与“卖完再买”不同 → 测试里 `test_backtest` 期望 `["buy","sell","buy","sell"]`：day1 买 a；day2 目标 a=0、b=.99 → 卖 a、买 b；day3 目标 a=0、b=0 → 卖 b；day4 全 NaN 无单。这个用例恰好与“按列先卖后买”一致。**若 Rust 显式先卖后买也得到同一序列，则该测试通过；但更大规模/多标的的记录顺序需以 Python golden 为准或按 `(date, side, symbol)` 归一化。**

### 2.2 crate 调研（一手元数据）

| crate | 已核实版本/日期 | 关键事实（本轮抓取） | 在 qagent 重写中的角色 |
| --- | --- | --- | --- |
| `polars` | **0.55.2**（2026-08-06），MIT [crates.io](https://crates.io/crates/polars) | features 含 `lazy`、`temporal`、`csv`、`json`、`dtype-decimal`、`ndarray`、`streaming`、`sql`；默认 features 含 `docs, zip_with, csv, polars-parquet, temporal, fmt, dtype-slim`；edition 2024（crate 元数据） | 可选：CSV/DataFrame/向量化分析、与 pandas 数据交换；**不建议作为账本/Decimal 撮合核心**。它可替代 pandas 读入与校验、聚合/排序；仅做 10 标的×千日的小面板时，`Vec<Bar>`/`ndarray` 更轻。具体 `Decimal` dtype 精度与 API 未验证 [未验证] |
| `rust_decimal` | **1.43.0**（2026-09-02），MIT；MSRV 1.67.1 [crates.io](https://crates.io/crates/rust_decimal) | 96-bit 尾数 + scale/sign；README 明确“最多约 28 个十进制有效数字（部分 29 位）”；默认 features `serde,std`；可用 `macros`、`maths`、`rand`、`ndarray`、`serde-str`/`serde-with-str`、`serde-with-arbitrary-precision` 等；默认 serde 以**字符串**序列化，`serde-float` 才变数字；README 推荐超大精度改看 `bigdecimal`/`decimal-rs`；master README 已预告 2.0 alpha 不稳定，稳定线为 1.x | **paper/episode 资金、份额、费用首选**；与 Python `Decimal(str)` 的字符串互转天然合适。风险：28–29 位 vs paper 的 40 位 context（见 §4） |
| `ndarray` | **0.17.2**（2026-01-10），MIT OR Apache-2.0，MSRV 1.64 | features：`std`（默认）、`rayon`、`serde`、`blas`、`matrixmultiply-threading`；元数据描述 n 维数组/切片视图 | 可选：价格面板 `Array2<f64>`、收益/回撤/滚动窗口的向量化；对 2..20 标的×千日，`Vec<Vec<f64>>` 也够；不是必需依赖 |
| `chrono` | **0.4.46**（2026-12-10），MIT OR Apache-2.0，MSRV 1.62.0 [crates.io](https://crates.io/crates/chrono) | 默认 features：`clock, std, oldtime, wasmbind`；`NaiveDate`/`DateTime`/`FixedOffset`/解析/ISO 周等日期时间能力（具体方法 API 本轮未逐项核 docs.rs）[未验证] | **日期/时间首选**；qagent 全部市场时间为固定 UTC+8（`timezone(timedelta(hours=8))`），不需 IANA 时区库；可用 `FixedOffset::east_opt(8*3600)`；带任意 offset 的 ISO 解析需覆盖 `Z`、`+08:00`、小数秒等（Python `fromisoformat` 3.12 的接受面比 RFC3339 宽，[未验证] 对照） |
| `rand` | **0.10.5**（2026-12-09），MIT OR Apache-2.0，MSRV 1.85，edition 2024 [crates.io](https://crates.io/crates/rand) | 默认 features：`std, std_rng, sys_rng, thread_rng`；另有 `chacha`、`serde`、`simd_support` | **内核不需要**；仅测试合成行情/模糊测试。注意 0.10 与 0.9 API 不同，且 `uuid` 自带 RNG 不依赖显式 `rand` |
| `bigdecimal` / `decimal-rs` | 版本未核实 [未验证] | 由 `rust_decimal` README 推荐用于超过 ~28–29 位的场景（不可作为版本/API 证据） | 仅当必须逐位复现 paper 的 `prec=40` 除法且无法用 1e-12 截断证明等价时评估 |
| `serde` / `serde_json` / `sha2` / `uuid` / `thiserror` | 版本未核实 [未验证]（`cargo add` 解析后再定稿） | 常规 Rust 生态；`uuid` v4 对应 `uuid4().hex`；`sha2` 做 SHA-256 | 快照/轨迹/方案 JSON、`_digest`、`plan_id`、`episode_id`/`session_id`、错误类型 |

**结论**：`chrono` + `rust_decimal` + `serde/serde_json/sha2` + `uuid`（+ 可选 `thiserror`）足够；`ndarray`/`polars` 是可选；不需要 `rand`、`chrono-tz`、回测框架。若未来要处理 6 年以上/更大面板或 CSV 数据源，`polars` 的价值才明显，但它的编译依赖和 Decimal 语义会引入新的等价面（**不建议把 Decimal 账本放进 polars**）。

### 2.3 不建议引入的东西

- **Rust 回测框架（如 `bt`/`barter` 等，本轮未核实其版本与维护状态）**：qagent 的规则是固定参数网格 + 特定 vectorbt 参数语义 + 审计/快照/失败落档，不是通用策略框架；引入框架反而要重学其订单/现金/费用语义，且难以保证与现有 56+28 项测试一致 [推断]。
- **`chrono-tz`**：qagent 只用固定 UTC+8，没有夏令时；`FixedOffset` 足够 [源码]；若出现用户传入其他时区时间戳，只需按 offset 解析并 `astimezone` 到 +08:00，不需要时区数据库。
- **在 backtest 内核用 Decimal**：backtest 是 vectorbt 浮点语义；改为 Decimal 会让数值与 Python 结果、`np.allclose` 判定、年化/回撤出现偏差。**只有 paper/episode/planning 的账本用 Decimal** [源码]。

---

## 3. 推荐的回测内核边界

### 3.1 模块划分（建议一个 workspace，多个 crate 或一个 crate 多模块）

```
qagent-core/
  strategy.rs      // 常量、Calendar、Bar/Frame 校验、rank_momentum、weekly_schedule、rotation_targets
  backtest.rs      // run_backtest 编排：校验、快照、70/30、0/5/10bp、策略/等权/现金、Metrics、落档接口
  simulate.rs      // 显式账本（f64）：SimInput -> SimOutput（对应 backtest.simulate）
  planning.rs      // build_plan / validate_portfolio / _prices / review_plan / render_plan
  ledger.rs        // Decimal 账本（paper/episode 共用）：Account, Fill, execute(...)
  paper.rs         // create/status/step/list/get_trajectory，持久化/锁/摘要
  episode.rs       // create/observe/analyze/search/decide/review/anchor，66 预热、指标、反事实
  trajectory.rs    // validate_decision / assess_episode / render_episode（serde_json::Value 为主）
  canonical.rs     // Python 兼容的 canonical JSON + SHA-256（Phase 1 需字节对齐）
  provider.rs      // 数据接口 trait：Calendar/History/Quotes；测试用 Fake，生产用 akshare/tencent 适配
  store.rs         // 快照/实验/留出重叠；可先用 SQLite（rusqlite 未核实）或由 Python 侧托管
  error.rs         // 统一错误枚举 + 对外安全消息映射
```

**数据源边界**：`get_calendar/get_history/get_quotes` 在 Python 中通过 `akshare`/`urllib` 实现 [源码 data.py]。Rust 复制时把这些做成 trait（`CalendarProvider`, `HistoryProvider`, `QuoteProvider`），内核只接受已校验的 `Calendar`/`Frame`/`Quote`；测试与迁移期注入 Fake（与 Python tests patch 的 `get_calendar/get_history` 等价）。`paper_data` 的腾讯解析可单独成 `tencent_hfq.rs`（纯 JSON→Frame），不依赖网络。

### 3.2 输入数据结构（建议）

```rust
// 与 Python 的“已校验”对象一一对应；校验函数保留在构造器/validate_* 中
pub struct Bar { pub date: NaiveDate, pub open: f64, pub high: f64, pub low: f64, pub close: f64, pub volume: f64 }
pub struct Frame { pub symbol: String, pub bars: Vec<Bar>, pub source: String, pub adjust: String, pub fetched_at: Option<String> } // 列顺序固定 OHLCV; 日期严格等于 expected
pub struct Calendar(pub Vec<NaiveDate>); // 已校验: 非空/无重复/递增/无tz/午夜

pub struct BacktestRequest {
    pub symbols: Vec<String>,      // 2..20, 六位; 落档保留原始顺序
    pub start: String, pub end: String, // 保留原始字符串进 parameters (Python 行为); 解析用 NaiveDate
    pub lookback: u32,             // 20|60|120, 精确整数
    pub top_k: u32,                // 1|2
    pub rebalance: Rebalance,      // Daily | Weekly
    pub initial_cash: f64,         // 有限 >0; 落档保持 int/float 语义? JSON number 统一 f64 即可(需核对 100000 与 100000.0 的落档/哈希影响)
}
pub enum Rebalance { Daily, Weekly }

pub struct TargetRow { pub weights: Option<Vec<f64>> } // None = 全 NaN/无指令; Some 内元素 0.0 或 .99/top_k
pub struct SimInput {
    pub dates: Vec<NaiveDate>,     // len = E+1: [previous, *evaluation]
    pub symbols: Vec<String>,      // 列顺序 = sorted(symbols) for backtest
    pub close: Vec<Vec<f64>>,      // [date_idx][col]
    pub open: Vec<Vec<f64>>,
    pub targets: Vec<TargetRow>,   // row 0 = None; 其余由 rotation_targets/benchmark 生成
    pub initial_cash: f64,
    pub fee_rate: f64,             // bps/10000: 0.0/0.0005/0.001
}
```

- 注意 `targets` 在 Python 是 `float` 矩阵，标注“无指令”用整行 `NaN`；Rust 用 `Option<Vec<f64>>`（`None` = 整行无指令）更安全。qagent 自己生成的 `rotation_targets` 与 benchmark 在“有指令的行”会填满所有列（未选中为 0.0），所以正常路径不存在“部分列 NaN”；`target.notna().any()` 为真时 `target_weights`/`target_quantities` 输出该行所有列的 dict，为假时输出 `None` [源码 backtest L51-53]。**仅当外部直接调用 `simulate` 传入部分列 NaN 时**才需 `NaN` 参与 `allclose` 的规则（见 §2.1 警示）：推荐在公开入口拒绝部分 NaN 的目标行，或按 Python 完全一致的 NaN 规则处理并用 golden 验证。输出的 `details` 不要包含裸 NaN（Python `json.dumps(..., allow_nan=False)` 会拒绝；`run_backtest` 结果中没有 NaN dict 值）。Rust 内部若用 `f64` 表示目标，请确保 `None` 行不会以 `NaN` 进入最终 JSON。
- `float` 序列化：`f64::to_string` / `serde_json` vs Python `repr(float)` 可能不同（尤其整数型 float、极大/极小指数、`-0.0`）[未验证]；若 `snapshot_id`、`plan_id` 或落盘 JSON 需与 Python 字节一致，必须用同一套规范化字符串规则（见 §4）。

### 3.3 输出数据结构（建议）

```rust
pub struct BacktestResult {
    pub status: String,                  // "completed"
    pub parameters: Parameters,          // 原样字段
    pub snapshot_id: Option<String>,     // 64 hex; 失败可为 None
    pub holdout_start: String, pub holdout_end: String,
    pub summary: BTreeMap<String, PeriodSummary>, // full/development/holdout; 注意键序若需字节一致: Python 是 full, development, holdout 插入序
    pub details: BTreeMap<String, PeriodDetail>,  // 仅 strategy/equal_weight 的 5bp 逐日与订单
    pub limitations: Vec<String>,        // 4 条固定文本
    pub holdout_previously_viewed: bool, // 由 store 覆盖
}

pub struct Metrics {
    pub initial_cash: f64, pub final_equity: f64, pub total_return: f64,
    pub annualized_return: Option<f64>, // ln 收益 *252/(n-1), expm1; >=700 -> None
    pub max_drawdown: f64,              // 1 - equity/cummax(equity) 最大值 (含首日)
    pub turnover: f64,                  // Σ|qty*price| / mean(equity[1..])
    pub turnover_definition: &'static str, // "sum absolute traded notional / mean daily equity"
    pub cost: f64, pub order_count: usize, pub partial_days: usize,
}
pub struct Day {
    pub date: String,                  // ISO YYYY-MM-DD
    pub equity: f64, pub net_value: f64, pub cash: f64,
    pub holdings: BTreeMap<String, f64>,
    pub target_weights: Option<BTreeMap<String, f64>>,
    pub target_quantities: Option<BTreeMap<String, f64>>,
    pub actual_open_weights: BTreeMap<String, f64>,
    pub partial_or_unfilled: bool,
}
pub struct Order { pub date: String, pub symbol: String, pub side: Side /*Buy|Sell*/, pub quantity: f64, pub price: f64, pub fees: f64 }
pub struct PeriodDetail { pub daily: Vec<Day>, pub orders: Vec<Order> }
pub struct PeriodSummary {
    pub start: String, pub end: String,
    pub strategy: Metrics, pub equal_weight: Metrics,
    pub cash: CashPlaceholder,          // 0 return 占位, 不模拟
    pub cost_sensitivity_bps: CostSensitivity, // 键 "0","5","10"; 若按 Python 字节序需 "5","0","10" 插入序
    pub return_difference: f64,         // 5bp 的 strategy - equal
}
```

- 与 Python 对齐的字段名/类型：`summary` 中每个 period 的 `strategy`/`equal_weight`/`cash`/`cost_sensitivity_bps`/`return_difference`/`start`/`end`；`cost_sensitivity_bps["5"]` 等包含 `strategy`/`equal_weight`/`return_difference`。`cash` 占位字段名与 6 个全 0 值要保留，避免消费方破坏 [源码 L137-138]。
- 如果 Rust 结果要回写到 Python SQLite 的 experiments 表，`result` JSON 的字段顺序/浮点格式需与 Python 一致或至少能被 `json.loads` 后数值一致；`record_experiment` 只检查 `status`、`holdout_start/end`、`snapshot_id` [源码 store L210-232]，不校验其他字段，因此**写入侧格式要求低于快照哈希**；但若与 Python 共享同一 SQLite，列 `params/result` 是 TEXT，序列化文本必须能被 Python 解析（数值等价即可）。

### 3.4 错误类型（建议）

```rust
pub enum Error {
    InvalidParameters(String),     // 消息尽量保留 Python 原文: "Specify 2..20 distinct six-digit ETF codes", "Invalid momentum parameters", ...
    InvalidCalendar(String),       // "Trading calendar does not cover requested range and next session", "Invalid trading calendar"
    InsufficientWarmup(String),    // "...insufficient warmup" / "Insufficient 66-session warmup"
    TooFewSessions(String),        // "Need at least four completed evaluation sessions"
    InvalidFrame { symbol: String, reason: String }, // "{symbol}: missing or unexpected trading dates / insufficient warmup" 等
    HistoryUnavailable { symbol: String, kind: &'static str }, // paper/episode: 安全消息, 不回显 provider 原文
    ConstraintViolation(String),   // ArithmeticError 对应: 负现金/负持仓 (对外文本 maybe 映射为 Generic)
    StorageInvalid(String),        // "Paper session unavailable or invalid" / "Episode unavailable or invalid"
    StaleObservation(&'static str),// paper: "Paper session changed after observation; start a new research run"; episode: "Stale episode observation; no action executed or later prices returned"
    Completed(&'static str),       // "Paper session is completed; no further step is available" / "Episode is completed" / review before completed
    Immutable(&'static str),       // "Saved public review is immutable" / "Episode tool audit is immutable"
    AttemptLimit(&'static str),    // "Paper session audit attempt limit reached" / "Episode attempt limit reached"
    StorageLimit(&'static str),    // "Episode storage limit reached; state was not advanced"
    NotFound(String),              // "Paper session unavailable or invalid" / "Episode unavailable or invalid"
    Provider(String),              // 只输出安全类型名, 不含 URL/异常正文
    Io(std::io::Error),            // 映射到受控消息; 对 paper/episode 的 _save/_load 需要保留 atomic 语义
}
```

- 现有测试大量用 `assertRaisesRegex` 匹配消息片段（如 `"warmup"`, `"calendar"`, `"history unavailable"`, `"unavailable or invalid"`, `"Stale"`, `"completed"`, `"immutable"`, `"before"`, `"hypothesis"`, `"metric_refs"`, `"evidence_ids"`, `"exactly"`, `"incomplete"`, `"ID"`, `"changed after observation"`）[源码 tests]，Rust 对外错误文本应**尽量保留这些关键词**，否则移植测试断言要改。
- **失败语义**：`run_backtest` 的 store 落档必须在 re-raise 之前完成；Rust 用 trait `ExperimentStore`（`save_snapshot` + `record_experiment`）保持顺序；测试用内存 Fake 验证“失败也落档且 snapshot_id 可为空”。
- **不泄露未来价**：provider 错误只允许安全文案；`step_session`/`decide_episode` 失败行不写 `revealed_bars/output/execution_date`；stale 分支不返回新的账户/行情 [源码]；Rust 错误类型不应把原始响应体挂到 `Display`。

### 3.5 paper/episode 账本边界（建议共用 `ledger.rs`，但保留两套入口/精度差异）

```rust
pub struct Account { pub cash: Decimal, pub positions: BTreeMap<String, Decimal>, pub fees: Decimal, pub notional: Decimal, pub peak_equity: Decimal, pub max_drawdown: Decimal }
pub struct Fill { pub symbol: String, pub side: Side, pub quantity: Decimal, pub price: Decimal, pub notional: Decimal, pub fees: Decimal, pub price_basis: Option<&'static str> }
// paper: weights 长度 = 10 固定池, 顺序=SYMBOLS, size at prev close; 所有标的都可调整
// episode: targets 仅含显式 symbol; 其他仓位数量保持不变; 顺序=创建时 symbols 顺序
pub fn execute_paper(account: &mut Account, previous: &Bars, opening: &Bars, weights: &BTreeMap<String, Decimal>, fee: Decimal) -> Result<ExecResult, ArithmeticError>;
pub fn execute_episode(account: &mut Account, previous: &Bars, opening: &Bars, targets: &BTreeMap<String, Decimal>, fee: Decimal) -> Result<ExecResult, ArithmeticError>;
```

- `FEE=0.0005`、`UNIT=1e-12`、`ROUND_DOWN`（数量）、`ROUND_CEILING` 到分（planning 费用）是**不同场景的不同取整**：paper/episode 的费用是 `amount * FEE` 不取整到分；planning 的 `_fee` 才取整到分并设最低 5 元 [源码 paper L388-389, planning L61-62]。不要混用。
- paper 的 `order` 字段 `{symbol, side, quantity, price, fees}`（无 `notional`、无 `price_basis`）；episode 的 `fill` 字段 `{symbol, side, quantity, price, notional, fees, price_basis:"hfq"}` [源码 paper L398-399, episode L530-531]。字段差异要保留。
- paper `partial_or_unfilled = any(positions[s] != desired[s])`（Decimal 精确不等）；episode 同（`positions` 是 `desired` 的复制，未选中的符号相等）[源码 L407, L537]。
- paper 基准：首执行日 `_execute(benchmark, prev, open, {s: Decimal(1)/10})`；注意 `Decimal(1)/len(SYMBOLS)` 在 prec 40 下是 `0.1` 精确（10 的倒数在十进制有限），但若未来固定池数量非 10，要按同一 Python 上下文计算。
- episode 未选中的仓位保持固定；`sell` 只能通过 `target_weight=0` 触发；`hold/wait` 不产生任何成交；到期不强平 [源码]。
- **Decimal 除法**：数量 `(weight*equity/close).quantize(1e-12, ROUND_DOWN)`；paper 买入上限 `cash/price/(1+FEE)`（**先除 price，再除 1+FEE**，除法顺序影响舍入；Rust 要按相同顺序，且相同精度或更高）[源码 paper L385, episode L522]。`equity = cash + Σ pos*prev.close` 的求和顺序：`SYMBOLS`/`positions` 字典序；Decimal 加法精确（无精度损失，只要总位数 < 28；见 §4），所以顺序不影响加法；但乘法/除法受精度影响。
- 若要**完全避免 Decimal 精度差异**：可用 `i128`/大整数定点（`1e12` 为单位）实现“精确十进制除法+向下截断”；但 Python paper 的 40 位上下文在极端情况下会“先四舍五入到 40 位再 quantize”，与精确 floor 存在边界差（[推断]，见 §4）。先做 golden 对照再决定，不要默认等价。

### 3.6 与 Python 交互/持久化的边界建议（迁移期）

- **Phase 1（并行对照，推荐）**：Rust 只做纯函数内核（strategy/rotation/simulate/planning/ledger/metrics/assess），输入输出用 JSON；Python 仍负责持久化、锁、CLI、模型编排。用同一组合成 fixture 批量跑 Python 与 Rust，比较数值（浮点容差、Decimal 精确字符串）和关键结构。
- **Phase 2（替换读取/写入）**：
  - 若 Rust 写 `QAGENT_HOME/paper|episodes/*.json` 且 Python 仍需读，必须满足 `_load` 的校验：`_digest(snapshot)==snapshot_id`；因此 Rust 的 canonical JSON+SHA-256 必须与 Python 字节一致，且 `state["version"]==1`、字段类型（`cursor` int、`len(trajectory)<=2500` 等）一致。
  - 建议给状态文件加 `format_version`/`writer` 新字段或新后缀（如 `.v2.json`）**双写**，避免旧 Python 版本读到不认识的格式；旧文件只读不写。任何格式改动都会改变迁移窗口的兼容面。
  - 快照哈希：`snapshot_id` 是 `_digest(snapshot)`，不含 `session_id/created_at`；`snapshot` 包含 `metadata`、`dates`、`calendar`、`prices`（`to_numpy().tolist()` 的 f64）与 `source` 字符串。要证明 Rust 重算得到相同 `snapshot_id`，必须对**已有真实/合成快照的字节**做 golden；仅用数值近似不够。若无法字节一致：Rust 写新会话时用新哈希算法并记录算法版本，旧会话只读且不重算旧哈希，或在 Python 侧保留哈希计算（最稳妥）。
  - `plan_id`：由 plan 对象（含 `generated_at` ISO、`valid_until`、float 价格、estimated_fee 等）的 canonical JSON 哈希；Rust 生成 plan 时若要让 Python 的 `persist_plan`/`review_plan` 找到同一 plan_id（例如 `review_plan` 对比 `reference_prices` 不依赖 plan_id，但 `persist_plan` 幂等/审计依赖），最好在 Python 侧继续算，或在 Rust 做字节等价 canonical 编码。**`generated_at` 用 `now` 注入（测试固定 NOW）**，否则时间戳会变。
- **ID**：`paper.session_id`/`episode.episode_id` 是 `uuid4().hex`（32 位小写 hex）；`step_id` 同；Rust 可用 `uuid::Uuid::new_v4().simple().to_string()`（API 名待核对 [未验证]）。测试不能假设固定 ID；对照时把 ID 归一化（或注入 fake RNG）。

---

## 4. 与 Python 版本的等价风险清单

| # | 风险 | 事实/依据 | 建议与验证 |
| --- | --- | --- | --- |
| 1 | **Decimal 精度上下文不同** | `paper.step_session` 在 `localcontext(prec=40)` 内跑 `_execute`、基准首日 `_execute`、`_mark`、`_account_view` 等（L468-491），但 `status_session`/`_public` 在步进外以默认 `prec=28` 重算账户视图与 `_target` [源码 paper L318-335, L466-491]；`episode._execute`、`_baseline` 及 episode 全部 Decimal 运算用默认 `prec=28` [源码 episode L586-590, L657；本地验证 `getcontext().prec == 28`]；`rust_decimal` 约 28–29 位 [元数据] | paper 步进模拟若用 `rust_decimal` 默认精度，与 Python 40 位在 `quantize(1e-12, ROUND_DOWN)` 的边界 tie 上可能差 1e-12；同一账户经 `step_session`（40 位）与 `status_session`（28 位）返回的 float 展示字段也可能在末位 ulp 不同（存储的 Decimal 字符串相同）。先构造 tie 用例（价格使商恰在 1e-12 边界附近，如 price=3/7 等）+ 随机行情对比；若需严格等价，paper 用 `bigdecimal`（版本/API 待核实）或更高精度实现，或统一改为 40 位 context 并更新 Python 行为（需产品决策）。episode 用 28 位与 `rust_decimal` 更接近，但仍非逐位保证。 |
| 2 | **`Decimal(str(float))` 与 JSON 数字解析** | Python `_decimal(value)` 用 `Decimal(str(value))`，`str(float)` 是最短往返十进制；`paper/episode` 状态把 Decimal 存字符串，重载 `Decimal(str)` 精确 [源码]；`planning._number` 同样 `Decimal(str(value))`；`build_plan` 输入来自 JSON 的 float/int [源码] | Rust 若把 JSON 数字先读成 `f64` 再 `Decimal::from_f64` 会引入二进制近似误差（尤其 `fee_bps=5`、`min_fee=5`、`0.0005`）。**应直接从 JSON 数字文本构造 Decimal**（`serde_json` 的 `arbitrary_precision` 或先把数字作为字符串保留），例如 `fee_bps`/`min_fee`/`cash`/`price` 用 `Decimal::from_str`；确保 `5`、`5.0`、`0.0005` 的数值等价。`serde_json` 的浮点数字文本本身由 ryu 产生，与 Python `repr` 不保证逐字节相同 [未验证]，但按数值解析 Decimal 通常等价；仍需 golden。 |
| 3 | **`ROUND_DOWN` / `ROUND_CEILING` 对应** | Python `ROUND_DOWN` = 向零截断（正数即向下）；`quantize(UNIT, ROUND_DOWN)`；planning `_fee` 用 `ROUND_CEILING` 到 0.01、且 `max(notional*rate, min_fee)` [源码] | Rust 用 `RoundingStrategy::ToZero`（API 名待核对 docs.rs [未验证]）或显式截断；planning 用 `ToPositiveInfinity`（向上）到 2 位小数；**最低佣金在取整之前**（`max` 后 quantize）[源码 planning L61-62]。写专门用例：notional 使 fee 恰为 x.xx0/接近分界、min_fee 触发。 |
| 4 | **周界/日期** | `strategy/paper` 用 pandas `W-FRI`；`episode._baseline` 用 `isocalendar()[:2]`；周一至周五日历等价、周末不等价 [本地验证]；`validate_calendar` 要求午夜、无 tz、递增 [源码] | 实现 `week_key_wfri(date)` 与 `iso_week(date)` 两个函数，按调用点各用各的（不要统一成一个）；测试覆盖跨年周（如 2024-12-30/2025-01-02）、周五节假日短周（如 `2024-01-05` 缺失）、含周末的注入 fixture（如果允许）；`chrono` 的 ISO 周 API 名称/返回类型待核对 [未验证]。 |
| 5 | **日期解析接受面** | `date.fromisoformat`/`datetime.fromisoformat`（Python 3.12）接受比严格 `YYYY-MM-DD` 更宽的形式（如紧凑日期、`Z`、小数秒、无冒号 offset 等；本轮只验证了标准样例，[未验证] 完整接受面）；paper/episode 另做 `isoformat()` 回比确保输出精确 `YYYY-MM-DD`；backtest 只解析不回比 [源码] | Rust 用 `NaiveDate::parse_from_str("%Y-%m-%d")` 会比 Python 严格：`backtest` 若接受 `20240101`/`2024-1-1` 而 Rust 拒绝 → 行为差异；建议在接口层统一规范化为 `YYYY-MM-DD` 并把差异写入规格；时间戳解析需覆盖 `Z`、`+08:00`、`+0800`、小数秒、naive 拒绝（paper `as_of` 要求 tzinfo 非空；episode `_timestamp` 允许日期精度→日末 +08:00）。用 Python 生成边界用例清单再决定。 |
| 6 | **时区** | 全部市场逻辑固定 UTC+8：`MARKET_TZ=UTC+8`、`_now()`、`_today()`、报价新近度 `age`、`valid_until`（当日 15:00）、证据 cutoff（当日 15:00）[源码]；无夏令时 | Rust 用 `FixedOffset::east_opt(8*3600)`；**不要用本地系统时区或 UTC 日期**；`now` 必须在测试注入（Python tests patch `_today`/传 `now`）；`planning._now()`/`build_plan(now=...)`、`create_session(calendar=...)` 的当前时间应可由调用方注入，避免机器时钟影响测试。 |
| 7 | **浮点排序/破同分** | `rank_momentum` 按 `(-score, symbol)`；`sorted(symbols)`；`close.columns` 输入顺序可能不同，但 `rotation_targets` 用 `close.columns` 顺序写目标、`rank_momentum` 独立按符号/分数排序 [源码 strategy L29-65]；`test_strategy` 验证列逆序不改变结果 [tests L23-30] | Rust 不要依赖 `HashMap` 迭代顺序；用 `BTreeMap` 或 `sort_by` 按 `(-score, symbol)`；NaN 分数拒绝（`is_finite`）；`-0.0` 与 `0.0` 的排序：Python `-0.0 == 0.0` 且在 `(-score,symbol)` 下相同位置；Rust `partial_cmp` 对 `-0.0/0.0` 相等（`total_cmp` 会区分，不要用 `total_cmp` 排序）；同分时符号升序（字符串按字节/Unicode 码点；六位数字代码两者相同）。 |
| 8 | **`partial_or_unfilled` 的 `np.allclose` 语义** | `partial = target.notna().any() and not np.allclose(holdings, quantities, atol=1e-8, rtol=1e-8)`；`quantities = target * equity[i-1] / close[i-1]` [源码 backtest L44-47]；qagent 生成的 `rotation_targets`/benchmark 在有指令行会填满所有列（未选中为 0.0），因此其目标行不含 NaN；本轮实跑 `test_shared_cash...` 输入：3 个 daily 行 `partial` 全 False、`orders=[buy a, sell a, buy b, sell b]`、day2 `target_quantities={'a':0.0,'b':9.8950995}` [本地验证]；仅当外部直接传“部分列 NaN”的目标行时，NaN 才会让 `allclose` 为 False（[推断]）。`allclose` 公式 `|a-b| <= atol + rtol*|b|` 为常规定义，未在本轮 numpy 文档逐字核对 | Rust 显式写 `allclose`：`(a-b).abs() <= 1e-8 + 1e-8 * b.abs()`；`target.notna().any()` 为真时，`target_quantities` 输出该行所有列（非 NaN 语义）；`target.notna().any()` 为假时输出 `None`。若允许部分 NaN 的外部 `simulate` 输入，需保留 NaN→`allclose` False 的规则并拒绝进入 `allow_nan=False` 的落档/哈希路径。把该用例的逐日 `target_quantities`/`partial`/`orders` 写进 golden。 |
| 9 | **订单/成交顺序** | vectorbt `call_seq="auto"` 按订单价值动态排序、卖先买后，但 Percent+auto 是近似排序 [本地验证 base.py L1649-1653, L1737-1739]；paper 固定 `SYMBOLS` 字典序先卖后买；episode 按 `positions` 插入序（=创建时 symbols 顺序）；planning 卖出按 `symbols` 升序、买入按 `(rank, symbol)` [源码] | backtest 的 `orders` 输出顺序若需与 Python 完全一致，需复刻 `sort_call_seq_nb` 排序键（本轮未读，[未验证]）；否则在测试/消费端按 `(date, side, symbol)` 归一化（但聚合指标一致）；paper/episode/planning 的顺序规则明确，Rust 直接照抄。 |
| 10 | **费用与最低佣金** | backtest/paper/episode：费率 `fee_bps/10000` 或固定 `Decimal("0.0005")`，**按每笔订单名义额**；无最低佣金、无整手、无印花税、无滑点、无冲击 [源码 limits]；planning：`fee_bps` 可配置、`min_fee` 可配置、`_fee` 向上取整到分；费用高于卖出额则跳过卖单；买入预算含费用 [源码] | 不同场景费用公式不同，**不要抽成一个统一函数**：`backtest/paper/episode` 的 `fee = notional * FEE`；`planning` 的 `fee = ceil_to_cent(max(notional*rate, min_fee))`。测试覆盖：5/0/10bp、`min_fee=900` 导致不能买、`fee > value` 卖单跳过、零成交不收最低费。 |
| 11 | **取整/手数/零股** | planning 买入恒为 100 的整数倍；`desired = int(equity*w/price/100)*100`（先除再截断）；部分卖出按 100 向下取整；**全清允许零股**（`amount == current` 时）；paper/episode 是小数研究单位、无整手 [源码 planning L144-194, paper L376, episode L514] | Rust 严格区分整数手（planning）与小数单位（paper/episode）；planning 的 `int()` 对正数是截断，与 `Decimal` 的 `to_i64` 截断一致，但注意 `Decimal` 运算精度对 `equity*w/price` 的影响（`int` 截断边界，如 399.999999 → 300 还是 400）；用 Python golden 覆盖边界（价格/现金使理论手数恰在整数边界）。 |
| 12 | **`snapshot_id` / `plan_id` 规范化 JSON 哈希** | `_encoded`/`_digest`（paper/episode/planning）与 `store._json` 均为 `json.dumps(..., ensure_ascii=False, sort_keys=True, separators=(",",":"), allow_nan=False)` [源码 paper L49-55, episode L103-105, planning L85-89, store.py `_json`]；但 `backtest.py` **无 store 的直接哈希**用 `json.dumps(payload, ensure_ascii=False, sort_keys=True, allow_nan=False)`（**默认 separators，带空格**）[源码 backtest L111-112]，而**有 store 时** `save_snapshot` 用紧凑 `_json` [源码 store.py L186-192] → 同一 payload 两条路径 `snapshot_id` 不同；`run_backtest`/test 中通常会走 store | 若跨语言共享已有快照/会话：先 dump Python 对固定 payload 的字节与 SHA-256，再让 Rust 用同一规则 byte-for-byte 复现；**先确认目标路径用紧凑还是默认分隔符**。重点核对：float 文本（`10.0` vs `10`、指数、`-0.0`）、键排序（`BTreeMap`/`serde_json` 默认 Map 排序行为，`preserve_order` 会变插入序）、Unicode 非 ASCII 原样输出（`ensure_ascii=False`；`serde_json` 默认不转义非 ASCII，但控制字符/U+2028 等需核对）、`allow_nan=False` 的拒绝路径、空格/缩进。无法保证时：Rust 只读旧快照、Python 继续做哈希；或引入显式 `hash_version`。 |
| 13 | **结果 JSON 的键顺序与浮点文本** | 消费端（CLI/模型）只按字段取值，键序无关；但若做字节级 diff/快照重跑，`summary` 的 period 键序（full/development/holdout）、`cost_sensitivity_bps` 键序（5/0/10）、`positions` 字典序（paper SYMBOLS 顺序 / planning positions 按 symbol 排序）需注意 [源码] | 迁移验收按“语义等价”（解析后字段值/容差）而非文本 diff；若必须文本一致，需对每个输出结构定义确定性键序（Rust 可手动构造 `serde_json::Map` 按 Python 插入序，注意 `BTreeMap` 会重排）。 |
| 14 | **`run_backtest` 初始现金 int vs float** | `parameters` 保留 `initial_cash` 原值（100000 vs 100000.0）；`summary` 中 `initial_cash` 原样；`annualized`/`net_value` 为 float；`test_public_run...` 断言 `initial_cash == 100000`（float/int 相等）[源码 tests L83] | Rust 若统一存 f64，`parameters.initial_cash` 输出 `100000.0` 与 Python `100000` 的 JSON 文本不同、值相等；若影响哈希/字节对照需保留原始 int/float 或规范化；`serde_json` 对 f64 100000.0 输出 `100000.0` [未验证]。 |
| 15 | **年化/回撤在极端值** | `annual = expm1(annual_log) if annual_log < 700 else None`；负收益/零收益；`max_drawdown = (1 - values/cummax).max()` 含首日（首日通常无回撤）；`values` 长度 `len(close)`（含预热行，但 equity 首行=初始现金，故 `len(values)-1 = 评价日数`）[源码 L55-61] | Rust 用 `ln`/`exp_m1` 与 Python `math.log`/`math.expm1` 同为 libm，通常 <1 ulp 差异；年化边界 700 判定需一致；`max` 顺序/O(N) 与 numpy 结果可能最后一位不同；对照用 `assertAlmostEqual(places=9)` 或相对容差，不要逐位。 |
| 16 | **`holdout_previously_viewed` 与实验落档** | 只有 completed 实验参与重叠判断；区间取 `holdout_start/holdout_end`（holdout 段首日/末日）；与 `params`/`snapshot` 无关；失败实验 `status=failed` 不参与；同一 store 内先后两次同区间 → 第二次 True [源码 store L210-232, tests L68-90] | Rust `ExperimentStore` 接口显式区分 successful/failed；事务内“先查重叠再插入”（Python `BEGIN IMMEDIATE`）→ 若用 SQLite 需同等事务隔离；并发两次记录同一区间应恰好一次 viewed=false、一次 true（测试并发/顺序）。 |
| 17 | **`paper`/`episode` 文件锁与原子写** | Python 用 `msvcrt.locking`（Windows）/`fcntl.flock`（POSIX）+ 5s 超时；`_save` 临时文件 + fsync + `os.replace`；`_load` 校验哈希/大小/版本；失败/损坏统一安全错误 [源码] | Rust 文件锁/原子替换可用 `fs2`/`fs4`（版本未核实 [未验证]）或直接保留 Python 侧锁；测试“两并发 step 恰好推进两次”“patch replace 失败不推进”“篡改快照后 invalid”“无残留 tmp”需在 Rust 侧重放。 |
| 18 | **`trajectory` 的时间/数值兼容** | `_when` 日期精度→当日末 +08:00；`Z`→`+00:00`；naive→None；`_number` 拒绝 bool/NaN/Inf；`_contains`/`_metric_values` 递归 depth≤15、浮点 `==` 精确比较（`3` 与 `3.0` 相等，但显示/JSON 可能 `3` vs `3.0`；`_metric_values` 结果 `item["value"] in ...` 用 Python 数值相等）[源码] | Rust 用 `serde_json::Value` 模拟时：数字必须统一成 f64 比较（`3` 与 `3.0` 数值相等）；深度上限 15 必须加（防深 JSON）；`evidence_ids` 去重、最大长度、`symbols` 集合（`set` 丢弃 None）；`_position` 兼容 list/dict/标量三种 shape；测试 `test_trajectory.py` 全部 25 项直接移植。 |
| 19 | **`episode` 证据可用时间** | 当日 15:00 截止（`cutoff = date 15:00 +08:00`）；日期精度资料 `available_at` 视为当日 23:59:59.999999 +08:00 → 当日不可见；`search` 过滤用 `json.dumps(row).casefold()` 全文包含（含 title/facts/content/metadata）；排序 `(available_at, source_id)` 降序 [源码] | Rust 兼容：构造 JSON 文本时字段顺序可能导致 token 匹配差异（如 token 命中字段名/URL），若要严格等价需按 Python dict 插入序序列化后再 casefold 匹配，或接受语义差异并测试；日期精度处理必须与 `_when`/`_timestamp` 一致。 |
| 20 | **`episode._baseline` 的周界与动量窗口** | `previous_week/current_week = date.fromisoformat(day/previous_day).isocalendar()[:2]`；`momentum = close[index-1]/close[index-61] - 1`（60 日）；`rank_momentum(momentum, 2)`；`targets` 为空 dict 时 `_execute` 不动账户 [源码 L635-657] | 与 strategy 的 `rotation_targets` 区分：baseline 直接对执行日判断周界，不做 `targets.shift`；`index` 为 `initial_index + step`，其中 `initial_index = snapshot.dates.index(execution_dates[0])`；`previous_day = snapshot.dates[index-1]`；适配的 symbols 顺序 = `state.snapshot.symbols`（显式顺序，不排序）[源码]。用 `test_episode.test_baseline...` + Python golden 校验每个 baseline 的 `daily/fills/metrics`。 |
| 21 | **`sample_origin`/`model_run` 可信标记** | `sample_origin` 由注入 histories 的 `source` 字符串是否含 "synthetic"/"fixture" 决定；`model_run` 由所有 step 的 `generation.model_run is True` 决定，而不是 `audit_context` 是否传 [源码 L253-258, 336-341, tests L288-299]；audit_context 只进 `generation` [源码 L426-439, 573-609] | Rust 要保留 “is True” 的严格布尔判定（`Value::Bool(true)`），不要用 truthy；`source` 匹配 `to_lowercase().contains("synthetic"|"fixture")`；`opportunity_locked` 不可变语义保留。 |
| 22 | **`planning` 报价 `recent=False` 与 TTL** | `_prices` 的 `recent` 参数：`recent=True`（build_plan）要求同日且 `age < 300s`；`recent=False`（review_plan）只要求 `age >= -60s`（非未来）与带时区/正价 [源码 L65-82, 284]；`valid_until` 取 `min(quote_time+5min, now+5min, 当日 15:00)`；Python `min` 比较 aware datetime，跨时区先转 UTC 比较 [源码 L205-206] | Rust 注意：比较 `DateTime<FixedOffset>` 时按 instant（`chrono` 的 `Ord` 对 `DateTime` 比较 UTC 时间），`time+5min` 与 15:00 用同一 offset；`age >= -60` vs `age < 300` 边界；`now` 的秒/微秒影响 `valid_until`，测试固定 `NOW=10:00` 并断言 `11:59?`（test 断言 `NOW+1min` 因 4 分钟前报价+5min = NOW+1min）。`as_of > now + 60s` 允许未来 60s，注意严格大于。 |
| 23 | **`paper` 的稳定排序/字典序** | `SYMBOLS` 为 `tuple(sorted(ETF_UNIVERSE))`；`_bars` dict 按 SYMBOLS；`positions` 在 JSON 中按 SYMBOLS 插入序；`_target` 的 `rankings` 由 `rank_momentum` 返回（按分数排序）；`target_weights` 是 `rank_momentum` 返回的 dict（按排序后顺序插入，不是代码顺序！）[源码 strategy L37-44, paper L281-285] | Rust 若用 `BTreeMap` 存 `target_weights` 会把键按代码排序，Python 是“按分数降序、同分代码升序”的插入序；**数值等价但 JSON 键序不同**。需要字节一致时手动保持插入序；语义比较则无碍。`positions` 是 `SYMBOLS` 序（与 target_weights 不同），注意区分。 |
| 24 | **`episode` 的 `metric_refs` / `evidence_ids` 可用集合随 cursor 变化** | `_validate_decision` 用当前 `_as_of(state)` 的 `_available` 和 `_metric_refs`；`_metric_refs` 为所有 symbols 的指标名 + 组合 6 项；`metric_refs` 里的 `day` 必须等于当前 as_of；`test_refs_must_be_current_and_known` 验证旧 refs 会被拒绝 [源码 L475-480, L328-333, tests L149-157] | Rust 校验时必须按当前 as_of 重建 allowed 集合，不要缓存在 state；`metric:portfolio:{day}:{name}` 的 6 个组合指标在 `decide` 前用 `before` 账户值生成（`_metric_values(state, day, before)`），而 `_observe` 只暴露 portfolio refs；`analyze` 暴露 symbol+portfolio refs。字段名/单位（`research_cash` vs `ratio`/`hfq_price_units`）必须一致 [源码 L560-570]。 |
| 25 | **`run_backtest` 的 `start/end` 与 `last=min(end,yesterday)`** | `last` 被截断后，`parameters.end` 仍是用户传入的 end（不写截断后的值）[源码 L71-72, 87]；`holdout_end` 是截断后 holdout 段末日 [源码 L140]；日历覆盖检查用截断后的 `last` [源码 L91] | Rust 保留 `parameters.end` 原值；用截断后的 `last` 计算 evaluation 与 holdout；注意 `first > last` 原始检查在截断前 [源码 L84-87]。 |
| 26 | **`episode`/`paper` 不把 `today` 纳入** | backtest：`last <= today-1`；paper：`last = min(requested_last, today-1)` 且 `today` 日线排除；episode：`last < today` [源码]；`_today()` 用 UTC+8 当日 [源码 paper L45-46, episode L39-40] | 测试注入 `now`/`_today`；运行在 UTC 跨日时不要用系统 UTC 日期，必须 UTC+8 日历日期；与 `MARKET_TZ` 一致。 |
| 27 | **浮点与 `-0.0`/NaN 在结果/JSON** | Python 结果中 `target_weights`/`holdings` 可能含 `0.0`；`-0.0` 可能出现（`-0.0` 与 `0.0` 在 `==`/`allclose` 相同，但 `json.dumps` 会输出 `-0.0` vs `0.0`；sequence 中 `1 - equity/peak` 可能 -0.0？`max` 结果通常 0）；`allow_nan=False` 在 `json.dumps` 处拒绝 NaN/Inf [源码] | Rust 计算避免产生 `-0.0` 进入 JSON（`if x == 0.0 { 0.0 }`）除非 golden 证明 Python 会输出 `-0.0`；对比用容差；`serde_json` 默认拒绝 NaN/Inf（返回 null？需核对 [未验证]：serde_json 默认 `to_string` 对 NaN 会输出 `null` 而非报错，`to_value` 也类似——若需 Python `allow_nan=False` 的报错语义，必须显式校验有限性）。这条对 `_digest`/`allow_nan=False` 尤其重要。 |
| 28 | **并发/锁/持久化** | `paper`/`episode` 都用 OS 文件锁、5s 超时、`expected_as_of` 乐观检查；Python 的 `_lock` 是每个会话一个 `.lock`；`list_sessions` 不锁；`_load` 每次读全文件并校验哈希 [源码] | Rust 若换锁实现，需保证“同会话并发恰好一次推进、另一次 stale”；若与 Python 进程共享会话目录（迁移期），**必须用同一锁文件协议**（同一 `.lock` 文件、同一字节范围锁），否则互斥失效；建议迁移期同一会话只由一侧写入，或保留 Python 写锁。 |
| 29 | **大小/预算上限** | paper：文件 50MB、轨迹 2500、summary 600、case_ids 10、limit 2000、sessions 列表 100；episode：文件 50MB、attempts 2500、sources 500/2MB、content 50000、evidence 10、metric 20、decision 30000B、audit 1MB、tool_log 100；planning：positions 20、cash ≤1e10、fee_bps ≤1000、min_fee ≤10000、weights sum；backtest：symbols 2..20、参数网格、evaluation ≥4；episode：1..5、≤1250、跨度 ≤6 年；paper：1..1250、跨度 ≤6 年 [源码] | Rust 逐项保留上限与错误文案；JSON 字节数上限的计数必须是 UTF-8 字节（`len(json.dumps(...).encode("utf-8"))`），不是字符数；`String::len()` 正好是 UTF-8 字节数，但 `json.dumps` 的 `ensure_ascii=False` 输出是 UTF-8 文本，Rust 需用等价序列化参数计算长度（含默认空格/逗号差异会改变字节数！Python `json.dumps` 默认带 `", "` 与 `": "` 空格，而 `_encoded` 用无空格；episode 的 `decision` 长度用 `json.dumps(decision, ensure_ascii=False, allow_nan=False)` **默认分隔符** [源码 L447]，而 `_persist` 大小用 `json.dumps(state, ensure_ascii=False, allow_nan=False)` 默认分隔符 [源码 L117] → 若 Rust 用紧凑序列化，字节数会偏小，可能接受 Python 会拒绝的边界输入）。**这是容易被忽略的等价风险**：上限检查的序列化参数必须逐处照抄（有的用 `_encoded` 紧凑，有的用默认带空格）。 |
| 30 | **`plan_id` 对 `generated_at` 敏感** | `build_plan(now=...)` 写入 `generated_at=now.isoformat()` 与 `valid_until`；测试固定 `NOW`；跨语言若要同 plan_id，必须注入完全相同的 `now`（含微秒）与报价时间字符串 [源码 planning L94-99, 205-206, 85-89] | 迁移对照固定 `now`/quote_time；生产环境两侧分别生成时 plan_id 必然不同（时间不同），不要把 plan_id 当跨语言幂等键；持久化后由 `persist_plan` 再算一次 `_identity`（会包含 snapshot_id 变化）[源码 L233-238]。 |

---

## 5. 性能与复杂度估算（仅估算，未建 Rust 原型、未跑 bench）

> 以下为数量级/结构分析，不是测量值；括号内注明依据。Python 现有测试耗时仅作“测试规模”参考：28 项 5.255s、56 项 3.084s [本地验证]，包含 pandas/vectorbt 导入与少量合成数据，**不能外推为 Rust 性能**。

- **strategy/rotation**：`N` 个会话、`S` 个标的、`L∈{20,60,120}`。动量 O(N·S)，排序 O(N·S log S)（每调仓日；周频约 N/5 次）。`S≤20`，可视为 O(N·S·log S) 的低常数。**估算**：N=1250、S=10 时 ~1.25 万次动量 + ~250 次 10 元素排序；Rust 微秒级/次，整个信号计算远小于 1ms（推断）。
- **backtest simulate**：一次 `simulate` O(N·S) 算术与订单记录（N 为段长度、S 列）；`run_backtest` 固定 3 段 × 3 费率 × 2 配置 = 18 次 simulate，总 O(18·N·S) ≈ 18×1250×10 ≈ 22.5 万标的日操作，加订单/JSON 输出。引入 vectorbt 时主要成本是 Python 层/索引/NumPy 调用开销而非算术；显式 Rust 循环预计显著减少调用开销与内存复制（**推断，未测**）。输出 `details` 尺寸：每日 ~S 个字段（holdings/target/actual 各 S）+ 订单；N=1250、S=10 → 每日约 40 个数 + 订单，JSON 约 MB 级（估算，实际取决于精度与字段）。
- **planning**：单次 build_plan O(S log S + S·log(手数) · 费用计算)（二分买入）；S≤20、positions≤20；报价 5 分钟时窗与 15:00 逻辑 O(1)；无网络时纯算术；可忽略（推断）。
- **paper**：每步 `_execute` O(S)（S=10，卖+买两轮）；`_observation` 5×S；`_account_view` O(S)；`_target` 建周计划 O(N_cal)（`weekly_schedule` 遍历整个 snapshot.calendar；每步重建！）[源码 L269-274] → 每步 O(N_cal)≈1250；`_load`/`_save` 全量 state JSON 读/写：state 随轨迹增长（每步含 `input.observation` 5 bars ×10 + `revealed_bars` 1 bar ×10 + 订单/摘要），每步 JSON 大小近似 O(step·S·常数)，累计序列化/解析为 **O(steps²·S)**；上限 1250 步、50MB。**估算**：每步 JSON 从几 KB 增长到数十 KB（取决于 decision_summary/case_ids 与浮点长度；10 标的下 input 5 天 ×5 列 ≈ 250 数 ≈ 3–5KB，revealed ≈ 50 数 ≈ 1KB，订单少量），假设平均 ~10KB，1250 步 → 约 12MB 累计读写 ~7.5GB（**粗估，非基准，仅提示 O(N²) I/O 风险**）；实际 Python 当前可能已受此限制。Rust 若保持格式，应优化为“快照只读一次 + 轨迹 append-only 单独文件”的 v2 格式，或换 SQLite；若保持 Python 格式则接受 O(N²)。
- **episode**：每步 `_execute` O(S)（S≤5）；`_metric_values` 对每个 symbol 的 10 个指标、60 日窗口 → O(S·60) 每步；`_validate_decision` 对 evidence/metrics 做列表扫描 O(#sources + #metrics)（≤500/20）；`_available` O(#sources)；`_position_anchors` O(steps·S)；`episode_trajectory` deepcopy 全 steps；`_review` 4 个 baseline，每个 O(N·S)（N≤1250）→ O(4·N·S)=O(25k)；JSON `_load/_persist` 同样 O(steps²) 累计（上限 2500 次尝试、50MB）。`assess_episode` 每个 step 对每个引用在成功工具结果中递归搜索（depth≤15）：最坏 O(steps × refs × |tools result|)（工具结果大小受 agent 预算/证据 30000B、tool_log 1MB 等约束）；`state` `metrics` 字典每步 O(S·10) 项（metrics 字典会被复制进 step，故 state 也增长）。**估算**：1250 步 × 5 标的的日常计算量很小；主要成本是 JSON 重写与工具结果的递归校验（证据/工具日志大时）。Rust 可显著缩短递归搜索与序列化，但应保留现有上限以防输入放大 [推断]。
- **trajectory**：`validate_decision` O(字段+refs)；`assess_episode` 遍历 steps（≤2000），每步对 evidence/metrics refs 做 `_contains`/`_metric_values` 递归，最坏 O(steps × refs × tool_result_size)（refs ≤10+20、工具日志有上界）[源码]；`render_episode` 线性输出。**估算**：常规 < 数十 ms；若工具结果包含 1MB 级 JSON 且 2000 步 × 30 refs，朴素递归搜索可能到 10^8–10^9 次节点访问（最坏估计，不是实测）；Rust 可在保持语义下建索引/缓存，或严格保留深度/大小上限。
- **内存**：backtest 面板 S×N×5 个 f64（10×1250×5×8B≈0.5MB）可忽略；paper/episode state 文件 ≤50MB；轨迹/工具日志是主要内存项。Rust 若做零拷贝字符串/直接 `Value` 适当注意 `deepcopy` 替换为克隆成本。

---

## 6. 已有测试如何转成对照用例

### 6.1 测试资产盘点（本轮已读）

- `tests/test_backtest.py`（6 项）：共享现金/次日开盘/先卖后买/费用（`test_shared_cash_next_open_sell_before_buy_and_cost`）；跳空前收盘定量与部分成交（`test_gap_uses_prior_close_quantity_and_partial_fill`）；信号无未来泄漏/短周/负动量（`test_signals_no_future_leak_short_week_and_negative`）；20/60/120 与同分/固定槽（`test_supported_lookbacks_share_code_tie_break_and_fixed_slots`）；公开运行三段/快照/重复留出（`test_public_run_splits_snapshots_and_repeat_holdout`）；非法数据/日历/热身/失败落档（`test_invalid_data_calendar_warmup_and_failed_attempts`）。
- `tests/test_strategy.py`（3 项）：同分按代码、空槽留现金；全非正动量与 NaN 拒绝；短周 + 列序不影响。
- `tests/test_planning.py`（16 项）：无组合仍给目标且幂等；整数买/费用/现金/到期；先卖后买且买入条件依赖卖出；可卖量/小资金阻断；零股全清与最低佣金；池外持仓；非调仓日不取报价；15:00 过期（无组合也过期）；`data_blocked` 不当现金信号；缺失/过期/未来/无效报价阻断数量但保留权重；旧组合 `needs_input`；组合字段校验；高费用不能负现金；快照只存一次且上下文不泄露；复盘只比价且无参考不求值；收盘后复盘使用带时间戳的可得价格。
- `tests/test_paper.py`（12 项）：次日执行/前收盘定量/费用；只可见过去且未来改动不影响目标；跳空部分成交不借现金；先卖后买同权益分母；短周/负动量不出信号；并发两次恰好推进两次；拒绝/重启/完成审计；失败丢弃候选且不泄露未来异常；缺热身/日历/价格/复权阻断；provider 路径 hfq 且安全错误排除今天；参数/路径/快照完整性。
- `tests/test_paper_data.py`（3 项）：列序与 provenance；不回退未复权/qfq；非法价格/重复/越界日期。
- `tests/test_paper_provenance.py`（1 项）：过期 agent 决策不能交易后续未观察日。
- `tests/test_episode.py`（约 26 项）：完整 buy→increase→hold→reduce→sell→wait 生命周期；读工具不推进且历史截断；来源可得时间与日期精度；未来改动不影响当前分析/执行；前收盘定量与现金守恒；跳空限买不负债；动作语义与权重上限 0.6；引用必须当前且已知；重启/stale 拒绝无未来细节；并发推进一次；失败原子保存不推进；复盘/反事实在完成前不可用；四项基准同一执行规则；多标共享现金且保留其他仓位；缺日/显式 universe 失败不缩池；provider 失败不回显未来价；工具审计幂等/不可变；安全 ID/快照完整性；模型 provenance；指标 canonical refs；opportunity 显式且有界/冻结；position anchor 保留首入场/清仓清除/重入刷新/有界且忽略注入；等等。
- `tests/test_trajectory.py`（25 项）：数值解释保留/不修改输入；模型不能供 quantity/price/cash/fills/私有字段；非有限/bool/超额拒绝；未读/重复来源与指标拒绝；备选动作至少 3 且不同；动作语义随实际仓位/权重；亏损模型 episode 可结构完整；重建/合成不算 model_sample；缺 generation 不算；无成交盈利不算 closed trade；缺动态管理不完整；未来来源/指标/同收盘成交/时钟倒退使 time_isolation 失败；仅 ID 不算工具结果/数值绑定（缺工具/缺来源/改指标/未绑定）；紧凑 metric 绑定支持；缺复盘/反事实不通过；declined opportunity 有效但非完整交易；部分卖出不算清仓；account 元数据不能替代 opportunity 或隐藏其他持仓；报告保留数字/工具调用顺序/事后分离；未知 origin/畸形 steps；等等。
- 另：`test_paper_runner.py`、`test_episode_runner.py`、`test_episode_runtime.py`、`test_episode_integration.py`、`test_expert_paper_e2e.py`、`test_paper_cli.py`、`test_cli.py` 覆盖编排/CLI/端到端（本轮只重点读前两者与部分集成/CLI）。若 Rust 只移植内核，这些留在 Python 继续跑集成；若移植编排，需另外列出（不在本文范围）。

### 6.2 转成对照用例的步骤

1. **复用同一批合成 fixture（纯数据 + 注入的 Fake）**：
   - `test_backtest._inputs()`：`pd.bdate_range("2023-10-01","2024-03-01")`；10.0 递增 0.01 的 Open/Close，High=+0.1、Low=-0.1、Volume=1000；mock `get_calendar`/`get_history`。Rust 对照用同一日期集与数值（日期按 UTC+8 无关、纯日期）与 Fake provider。
   - `test_paper` 的 `self.calendar = pd.bdate_range("2023-08-01","2024-03-01")`；10 个 SYMBOLS 的价格序列 `10+i*(+0.02 前两只/否则 -0.01)`，High=+1、Low=-1、Volume=1000；attrs `adjust=hfq, source="synthetic fixture"`；对照时注意 `paper.SYMBOLS` 的字典序和 `source` 对 `sample_origin`/快照字段的影响。
   - `test_episode.fixtures()`：`bdate_range("2024-01-01", periods=90)`；Close `10+i*0.02+number`、Open=Close、High=+0.1、Low=-0.1、Volume=1000+i；attrs `source="synthetic_fixture"`。
   - `test_episode_integration.fixture()`：额外把 `days[66:72]` 的 Close 改为 `[11.6,11.9,11.7,11.2,11.0,10.9]`，High/Low 重算；用于决策/趋势切换路径。
   - `scripts/check_expert_paper.synthetic_histories()`：`bdate_range("2023-08-01","2024-10-01")`，10 标的同样式；E2E paper 用。
   - 建议 fixture 用 **JSON 金标准输入**（dates + 每标的 OHLCV 数组 + attrs）存于 `rust/crates/.../tests/fixtures/`（本轮未创建），Python 生成、Rust 读取；避免两边手写数值产生 ulp 差异。
2. **Python 生成 golden 输出（同一输入、注入固定 `now`/`today`）**：
   - backtest：`simulate` 的 `summary`/`details`（含 `orders`、`days`、`partial_or_unfilled`、`target_quantities`），`run_backtest` 的 `summary`/`details`/`snapshot_id`/`holdout_*`/`holdout_previously_viewed`（用内存 Store 或固定路径）。
   - planning：`build_plan` 的完整 plan（含 `plan_id`、`orders`、`rows`、`warnings`、`valid_until`、`estimated_*`）；`review_plan` 输出；`render_plan` 文本。
   - paper：`create_session` 的 `_public`（归一化 session_id）、`step_session` 的每步 `last_step`/`account`/`benchmark`/`trajectory`（归一化 uuid/时间戳）；特别包含 gap、sell-before-buy、stale、failed、completed 场景。
   - episode：`create_episode` 的 `_observe`、`analyze_episode`、`search_episode_evidence`、`decide_episode`（step/账户/指标）、`review_episode`（四项 counterfactuals 的 daily/metrics）、`episode_trajectory`；`sample_origin`/anchors 场景。
   - trajectory：`validate_decision` 的正反例输入与归一化输出；`assess_episode` 的 checks/gaps/sample_kind；`render_episode` 文本（golden 可直接 diff；注意浮点显示 `:.2f` 等由 Rust 格式实现差异）。
3. **对照比较策略（避免“假通过”）**：
   - 精确字符串字段（日期、symbol、side、状态、warning 文案、固定定义文案）→ 严格相等。
   - 浮点字段：按字段定义容差。建议：
     - backtest（vectorbt 对照）：`abs(a-b) <= 1e-9 * max(1, |b|)`；但 `orders` 数量/价格若要求逐位，先看 Python 与 Rust 显式算法是否逐位相同；若不同，先对齐算法再定容差（不要用 1e-6 掩盖撮合差异）。
     - paper/episode（Decimal）：**由 Decimal 字符串/整数运算得到的 quantity、cash、positions、fees、notional 应目标为精确相等**；若因精度上下文差 1e-12，至少在 1e-12 量级，且需逐条列差异原因；转换为 float 的展示字段用 `1e-9` 相对容差（`assertAlmostEqual(places=7)` 对应 ~1e-7 绝对；对 equity ~1e5 会偏松，建议用相对 1e-12）。
     - 不应仅比较 `total_return`/`final_equity`；要比较 `fills/orders`、`cash`、`positions`、`target_quantities`、`partial`、`turnover`、`max_drawdown`。
   - 结构/顺序：`target_weights` 的键序（Python 按分数排序插入）在语义比较中按 dict 等价；若做 golden 文本 diff，需要保持插入序（或规范化为排序后比较并标注差异）。
   - 归一化：`session_id`/`episode_id`/`step_id` 随机，替换为占位符；`created_at`/`fetched_at` 注入固定值；`plan_id` 固定 `now`；`trajectory` 中 `generation.entrypoint`/`run_id` 等用固定字符串。
4. **必须新增的补充用例（现有 Python 测试未直接覆盖，但在移植中发现是风险点）**：
   - split 长度扫描：`len(evaluation)=4..1250`，比较 `int(len*0.7)` 与 Rust 截断（`((n as f64)*0.7) as usize`）一致。
   - `partial_or_unfilled`：先固化 `test_shared_cash_next_open_sell_before_buy_and_cost` 的逐日 `target_quantities`/`partial_or_unfilled`/`orders`（本轮已 dump：全 False、`buy a, sell a, buy b, sell b`）；再补“部分列 NaN 直接传 `simulate`”的行为测试，明确是否允许该类输入；对齐 `np.allclose(atol=rtol=1e-8)` 与 NaN 规则。
   - 成本敏感性键序/值：`bps` 顺序 5/0/10、`return_difference` 取 5bp；`summary[*].cash` 占位；`turnover` 分母 `mean(equity[1:])`。
   - 周界：周五休市短周、跨年周（12 月末→1 月初）、周末日期（若 fixture 允许）分别对 `W-FRI` 与 `ISO week` 断言。
   - 精度 tie：构造 `equity*w/price` 与 `cash/price/(1+fee)` 在 1e-12 边界附近的输入，对比 paper（40 位 context）与 episode（28 位 context）的 `quantize(..., ROUND_DOWN)` 结果；记录 `rust_decimal` 默认精度下是否一致。
   - `planning` 边界：`fee > value` 卖单跳过；`min_fee` 触发与向上取整到分（如 notional 0.005 这类）；`cash` 恰在 reserve/费用边界；`available < quantity` 的零股与整手；`valid_until` 取 min 的三路（quote+5m / now+5m / 15:00）；`now` 边界（14:59:59 vs 15:00:00）。
   - stale/并发/原子失败：Rust 侧复放 `expected_as_of` 竞争与 replace 失败；`_load` 篡改快照/超长/坏 ID。
   - canonical JSON 字节：固定 payload（含整数型 float 如 10.0、极大/极小、非 ASCII 文案、空 dict、小数）→ Python `_encoded` 字节与 SHA-256 vs Rust；不通过则记录差异清单（指数格式、键序、转义）。
   - `trajectory` 递归：`_contains`/`_metric_values` 深度 15、数值 `3` vs `3.0`、列表/字典/metrics 紧凑形式、未来引用；`_when` 的日期/`Z`/naive/非法输入。
   - `episode` 证据时点：15:00 边界（14:59:59 vs 15:00:00）、日期精度来源（当日不可见、次日可见）、盘后来源；`search` 排序与 token 匹配。
5. **测试组织建议**：
   - `strategy`：纯函数单测直接照搬 `test_strategy` + `test_backtest` 的信号子用例。
   - `backtest`：先用录制的 Python golden 跑“simulate 单测”，再跑 `run_backtest` 编排（Fake provider + 内存 store）。
   - `ledger/paper/episode`：表驱动（场景 JSON → 每步动作/预期账户/预期轨迹断言），与 Python 生成器共享 fixture；并发/失败类用例单独。
   - `trajectory`：把 `test_trajectory.py` 的 `decision()/episode()` 构造器翻译为 Rust fixture 构造器，逐项断言 checks/gaps/sample_kind/渲染片段。
   - `canonical/hash`：独立的字节级 golden 测试；在未通过前把跨语言共享会话标记为“不支持写”。
   - **不在对照中使用的**：真实 AKShare/腾讯/模型/时间；所有外部依赖用 Fake（与 Python 测试一致，AGENTS/DEVELOPMENT 要求默认离线）。

---

## 7. 依赖清单与风险

### 7.1 建议的 Cargo 依赖（版本除已核实外均为建议；未核实项落地前用 `cargo add`/`cargo tree` 锁定）

```toml
[workspace.dependencies]
chrono = { version = "0.4", features = ["std", "clock"] }      # 已核实 0.4.46 存在；clock 仅 _now()/today() 需要
rust_decimal = { version = "1", features = ["serde"] }        # 已核实 1.43.0；1.x 稳定线；默认 serde 字符串
rust_decimal_macros = "1"                                      # 可选；dec!() 常数
serde = { version = "1", features = ["derive"] }               # 版本未核实
serde_json = "1"                                               # 版本未核实；如需无精度丢失解析 Decimal 数字需 arbitrary_precision
sha2 = "0.10"                                                  # 版本未核实
hex = "0.4"                                                    # 版本未核实（或手写 hex）
uuid = { version = "1", features = ["v4"] }                    # 版本未核实；v4 -> uuid4().hex
thiserror = "2"                                                # 版本未核实（可选）
ndarray = { version = "0.17", optional = true }                # 已核实 0.17.2；可选
polars = { version = "0.55", optional = true, features = ["lazy", "temporal", "dtype-decimal"] } # 已核实 0.55.2 存在；仅可选，不建议内核
# 测试可选：rand 0.10（已核实 0.10.5）、proptest、insta 等（未核实）
```

- **不要**默认启用 `polars` 的 `full`/`docs` 等重 feature；仅按需：`csv`、`temporal`、`lazy`、`dtype-decimal`（feature 名已从 crates.io 元数据确认存在 [元数据]；具体行为待验证）。
- `rust_decimal` 的 `serde` 默认输出字符串；若要让结果 JSON 与 Python 的 float 输出一致（如 `estimated_fee` 为 number 而不是 string），应在边界处显式 `to_f64()` 输出 number（并接受浮点文本差异），或保持字符串并按接口约定。**不要把 `Decimal` 直接 serde 进与 Python 兼容的公开 JSON**，除非确认 Python 侧接受字符串/需转换。
- `uuid` 可能引入 `getrandom`（系统随机源）；`session_id`/`episode_id`/`step_id` 要求不可预测/唯一即可，不要求与 Python 同分布。

### 7.2 风险分级

| 风险 | 级别 | 说明/缓解 |
| --- | --- | --- |
| 旧 `paper`/`episodes` JSON 与 SQLite 快照的 `snapshot_id` 跨语言复算不字节一致，导致 `_load` 拒绝旧会话或重复快照 | **高** | 迁移期 Rust 只读旧文件、Python 继续写/哈希；或先完成 canonical JSON 字节 golden；新会话使用新格式/算法版本；绝不“近似重算”旧哈希。 |
| paper 40 位 Decimal vs `rust_decimal` 28–29 位导致 1e-12 数量/费用差异 | **高** | 先写 tie/边界对照；必要时 paper 用高精度/大整数定点；或统一两版精度并跑全套合成/随机对照；明确允许误差上限。若不解决，paper 回放可能与原 Python 分叉。 |
| vectorbt 的 `call_seq=auto` 近似排序、`allow_partial` 截断、`update_value` 细节无法逐位复现 | **中–高** | 先录 golden（orders/days 全字段）；显式账本算法向 golden 对齐；若仍无法逐位一致，明确数值容差并把订单顺序按 `(date,side,symbol)` 规范化；不要把“看起来一致”当等价。 |
| canonical JSON 浮点/键序/转义差异 | **中–高** | 字节 golden；必要时自写 Python 兼容序列化器（仅对哈希 payload）/保留 Python 哈希；`serde_json` 的 NaN 处理需显式校验。 |
| 周界/日期/时区边界差异（W-FRI vs ISO、`fromisoformat` 宽接受、今天排除） | **中** | 两个周函数分开实现；日期解析规范化并在接口层明说；固定 +08:00；测试跨年/短周/周末/时区偏移。 |
| `partial_or_unfilled` 的 NaN/allclose 语义 | **中** | 按源码逐字复制并 golden；不要用“仅 Selected 列”简化为布尔值。 |
| 费用/取整/最低佣金混用 | **中** | 三套公式（backtest/paper/episode 比例费；planning 最低费+分位向上）隔离；边界用例。 |
| 测试覆盖率虽高但基于小样本；6 年/1250 步/50MB/递归校验的性能与内存 | **中** | 加长序列/大工具日志/并发压力测试；保留 O(N²) 存储风险说明；优化不得改变校验语义。 |
| 迁移期双写/并发协议不一致（文件锁、原子替换、版本字段） | **中** | 同会话单写者；Python 锁协议复用或迁移窗口内禁止两侧同时写；写 v2 格式并保留旧只读。 |
| `polars`/`ndarray` 引入的编译时间/二进制体积/feature 漂移 | **低–中** | 内核先不依赖；按需 feature；CI 锁定 `Cargo.lock` 与 MSRV（chrono 1.62/ndarray 1.64/rust_decimal 1.67.1/rand 1.85 [元数据]）；避免 nightly。 |
| 依赖供应链/漏洞 | **中** | `cargo audit`/`cargo deny`（工具版本未核实）；固定版本与 checksum；`rust_decimal` 稳定线 1.x，不追 master/2.0 alpha（README 明示 master 不稳定 [元数据]）。 |
| 依赖版本未在本轮核实（serde/sha2/uuid/hex/thiserror/bigdecimal 等） | **低** | 落地前逐个 `cargo add`/`cargo tree` 记录版本与 license；本文不把它们写成已核实事实。 |

---

## 8. 未验证/需原型验证清单（按优先级）

1. `rust_decimal`（1.43.0）与 Python `Decimal` 在 `quantize(1e-12, ROUND_DOWN)`、`prec=40` vs `prec=28` 下的逐位差异；`RoundingStrategy::ToZero`/`round_dp_with_strategy`/`quantize` 的具体 API 名称与行为 [未验证]；`from_f64` 的精确性/误差。
2. Python canonical JSON 字节 vs `serde_json` 字节（浮点文本、键序、非 ASCII、控制字符、`-0.0`、大/小指数、整数型 float）；`store._json` 已核实为紧凑分隔符，但 `backtest.py` 无 store 的直接哈希用默认分隔符；如何让 Rust 在两条路径分别输出与 `_json`/默认 `json.dumps` 完全相同的 SHA-256。
3. vectorbt 0.28.5 `from_orders(targetpercent, val_price=-inf, update_value=False, cash_sharing, call_seq=auto, allow_partial=True)` 的精确账本行为：部分成交截断式、费用是否参与预算、`call_seq=auto` 排序键、`assets()` 是否始终等于数量、非调仓 NaN 列的 `partial` 结果；建议以 Python 输出为 golden 逐项反推。
4. Python `date.fromisoformat`/`datetime.fromisoformat` 3.12 的实际接受面（紧凑日期、Z、小写 t/z、无冒号 offset、小数秒、无秒）与 Rust 解析器差异；`chrono` 的 ISO 周 API 名称/类型 [未验证]。
5. `polars 0.55.2` 的 API/`Decimal` dtype 精度与 feature（`dtype-decimal` 存在已证实；用法未验证）；`ndarray 0.17.2` 与 `rust_decimal` 的 `ndarray` feature 版本兼容性（README 提到 `ndarray-0_16`，crates.io 元数据有 `ndarray` feature；实际兼容的 ndarray 版本需核对）。
6. 文件锁/原子替换在 Rust 侧的实现（`fs2`/`fs4`/`std::fs::rename` 在 Windows 的语义）；与 Python 的 `msvcrt.locking`/`os.replace` 混用时的一致性。
7. `bigdecimal`/`decimal-rs` 的版本、精度、性能与 `ROUND_DOWN` 语义（仅当需要超过 28–29 位时）。
8. `polars`/`ndarray` 的编译耗时与二进制体积（未测）；`chrono` 0.4.46 默认启用 `oldtime`/`wasmbind` 是否需要裁剪。
9. 数据提供方（AKShare/腾讯）在 Rust 侧的替代（akshare 无官方 Rust；腾讯接口需自写 HTTP 客户端，如 `reqwest`/`ureq`，版本未核实）与 TLS/代理/超时/响应大小限制；本轮只读适配器行为，未调研 Rust HTTP crate。
10. 真实网络/SQLite 共享/模型编排的兼容性：本轮未验证；迁移期建议 Python 保留编排与存储，Rust 先替代纯计算内核。

---

## 9. 一手来源

- 仓库源码（本地读取，带行号引用正文）：`src/qagent/backtest.py`、`strategy.py`、`planning.py`、`paper.py`、`paper_data.py`、`episode.py`、`trajectory.py`、`data.py`、`store.py`、`agent.py`、`cli.py`；`tests/test_*.py`；`docs/DEVELOPMENT.md`、`docs/CONSTRAINTS.md`、`docs/VALIDATION.md`、`docs/TRAJECTORY_EPISODES.md`、`docs/EXPERT_PAPER.md`；`pyproject.toml`。
- 本地运行（[本地验证]）：`.venv` 中 `unittest`（28 项 5.255s；56 项 3.084s）；pandas 2.3.3 的 `to_period("W-FRI")`/`isocalendar` 对照；Python `getcontext().prec == 28`；安装包 `vectorbt 0.28.5` 的 `vectorbt/portfolio/base.py` L1649-1653、L1680-1702、L1737-1739。
- crates.io 元数据（[元数据]，本轮抓取 2026-12-19）：
  - polars：https://crates.io/crates/polars （default_version 0.55.2，features 表）
  - rust_decimal：https://crates.io/crates/rust_decimal （default_version 1.43.0，features 表）
  - ndarray：https://crates.io/crates/ndarray （default_version 0.17.2，features 表）
  - chrono：https://crates.io/crates/chrono （default_version 0.4.46，features 表）
  - rand：https://crates.io/crates/rand （default_version 0.10.5，features 表）
  - rust_decimal README（精度/features/稳定线说明）：https://github.com/paupino/rust-decimal/blob/master/README.md
- 未作为已核实事实引用的项目：`polars` 具体 API/Decimal 语义、`chrono` 具体日期周 API、`serde_json` 浮点格式化、`bigdecimal`/`dashu`/`fs2`/`fs4`/`reqwest` 等版本与行为 —— 见 §8。

---

### 交付边界声明

- 本轮只新增/修改 `rust/research/backtest.md` 这一个文件；未改源码、未提交、未创建 fixture/测试/代码。
- 文中所有“已核实”结论来自上述本地源码/运行/一手元数据；标 **[推断]**、**[未验证]** 的内容不得在未验证前当作确定事实写入规格或测试断言。
