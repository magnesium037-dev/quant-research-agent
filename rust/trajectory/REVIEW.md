# `rust/trajectory` 独立复审（fresh-agent review）

复审对象：`src/qagent/trajectory.py` 的 PyO3 端口 `rust/trajectory/src/port.rs`（绑定胶水 `src/lib.rs`、`src/pyconv.rs` 为生成代码，仅在与对外行为相关时计入）。
复审日期：2026-12-20。复审者未参与该端口实现；只新增本文件，未修改 `port.rs`、原 Python、`cases.jsonl`、`MAP.md` 或其他 crate，未 commit/push。

方法：读 `rust-anything` 的 `SKILL.md` / `whole-app.md` / `languages/python.md`、`rust/DECISIONS.md`、`rust/MAP.md`、`cases.jsonl`、`recorded-from.json`、`tests/test_trajectory.py` 与 `docs/TRAJECTORY_EPISODES.md` 相关段落；用 `E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022\.venv\Scripts\python.exe`（3.12.10）通过 `PYTHONPATH=<repo>\src;<repo>\rust\trajectory\python` 同时加载原模块 `qagent.trajectory` 与端口 `trajectory`（已构建的 `python/trajectory/_native.pyd`，mtime 2026-12-19 23:25），对真实 Python 与端口做差分运行，不联网、不调用模型。复现脚本与完整输出保留在 `%TEMP%\traj-review\`（`replay.py`、`coverage.py`、`probe_validate.py`、`probe_assess.py`、`probe_render.py`、`probe_more.py`、`iso_probe.py`、`iso_fuzz.py`、`float_fuzz.py`、`repro_summary.py`、`repro_summary.out`）。

---

## 1. gate / diff 实测可信范围

### 1.1 我实际验证过的

- **录制用例 192/192 通过**：用自写差分器（不经过 rust-anything driver）逐条执行 192 条 case，比较返回值类型/值、dict 插入顺序、异常类型与 `str(e)`，结果 `matched 192/192`。该结果与 `.rust-anything/last-diff.json`、`last-gate.json`（192/192）一致；当前 `port.rs` SHA-256 = `6da7fdd4…`，与 `.rust-anything/diff-history.jsonl` 最新一条 `passed:192` 的 port 哈希一致。
- **录制用例分布**（影响"通过"的含义）：
  - `validate_decision` 70 条：45 条同一早期错误 `decision: unknown or missing fields`，8 条成功，其余 17 条为 `target_weight`/`action`/`alternatives`/`_refs` 的少量错误分支；
  - `assess_episode` 73 条：44 条成功，28 条 `trajectory: expected object`，1 条 `steps: expected at most 2000 steps`；
  - `render_episode` 49 条：21 条成功，28 条 `trajectory: expected object`；
  - 56 条来自 `tests/test_trajectory.py`，136 条为 `record` 自动生成/通用输入。
- **错误类型覆盖**：全部 120 条异常 case 都是 `ValueError`；**没有任何一条触发 `TypeError`**。所以端口里整套 `TypeError` 文案/语义模拟（`unhashable`、`iterable`、`str.join`、`'in <string>'` 等）在录制里是零验证。
- **行覆盖 334/365**：按 `last-gate.json` / `recorded-from.json`，missed 31 行：`34, 57, 64-66, 70, 74-76, 91, 95, 99, 113, 141, 150, 157-158, 168, 177, 193, 199, 260-262, 329-330, 332, 346-347, 399, 402`。我用自己的 `sys.settrace` 重放 192 条后确认其余 30 行确实从未命中、且都对应未被任何 case 走到的分支；gate 报的 91 行（`decision: unknown action or symbol` 的 `raise`）在 CPython 3.12 的 `settrace` 下会被成功调用误报命中，但我确认**没有任何录制 case 抛出该错误**，所以 gate 的"91 行未覆盖"在语义上是对的。分母 365 是 gate 自身的可执行行算法；我的 `co_lines` 统计为 357/309，无法逐字复现 365，故 334/365 只引用 gate 输出，不当作独立复现数字。

### 1.2 我未重跑、只能引用 gate 输出的

- **held-out**：`last-gate.json` 记录 `requested: 50, seed: 67560973, fresh: 109, perturbed: 0, failed: 0, ill_typed: 0`；我没有重跑 `gate`。注意所有导出参数在 `rust-anything.json` 中都是 `unknown` 类型，held-out 是从通用 JSON 生成器抽样，主要重复校验"畸形输入/早期错误"路径，不可能生成合法的 11 字段 `decision`、完整 episode、fill、evidence/metric 绑定等深层结构。109 条 fresh 通过不能证明这些深路径。
- gate 其它检查（fmt、clippy、cargo test 3 tests/15 assertions、unsafe、size 573 行 vs 386 行 Python = 1.5x、literals、panics、build、error cases、recording、api）均为 `passed`；`comparison` 无 tolerance、无 known-diffs、`messages: true`、未忽略 key order。录制文件未被改动（`recorded-from.json` 的 `file_sha256` 与当前 `trajectory.py` 一致）。

**结论**：192/192 与 gate passed 只证明"录制里的 192 个调用（大半是浅层错误）和 109 个通用 held-out 输入"一致；不证明 `validate_decision`/`assess_episode`/`render_episode` 的完整语义等价。

### 1.3 未覆盖范围（由 missed 行映射）

| missed 行 | 未走的语义分支 |
|---|---|
| 34 | `_texts` 的"非 list 或长度越界 → invalid list length"（无任何 case 触发该错误） |
| 57 | `_position` 的 `positions` 为 **list** 的查找分支（录制里 portfolio 全用 dict positions） |
| 64-66 | `_position` 数量非有限/负 → `(None,None)` 及 `float()` 的 `TypeError/ValueError` 捕获 |
| 70 | `_position` 从 row 回退 `weight`/`actual_weight` |
| 74-76 | `_position` 权重非有限/负 → `None` 及异常捕获 |
| 91 | 合法 shape 下的 `decision: unknown action or symbol` |
| 95 | `target_weight: required for an exposure change` |
| 99 | `target_weight: entry or increase must be positive` |
| 113 | `target_weight: hold/wait cannot change exposure` |
| 141 | `management.prior_thesis_status: invalid status` |
| 150, 157-158 | `_when` 的非 str 输入、非法 ISO 字符串 → `None` |
| 168 | `_entries` 遇到非 dict/list（如 None、标量）→ `[]` |
| 177, 193 | `_contains` / `_metric_values` 的 `depth > 15` 截断 |
| 199 | `_metric_values` 的 `{"metric_ref"/"ref"/"id": ref, "value": ...}` 标识绑定分支 |
| 260-262 | `steps` 里的非 dict 行 → `decisions_valid=False`、gap、`continue` |
| 329-330, 332 | fill 的 `float(quantity/price)` 抛 `TypeError/ValueError` 被吞；无效 fill `continue`（溢出 `OverflowError` 的路径连这个 `except` 都不在，见 2.2） |
| 346-347 | 最终 `portfolio_after.positions` 为 list 的分支 |
| 399, 402 | `render_episode` 跳过非 dict 行、非 dict `decision` 归一为 `{}` |

其它零覆盖维度：所有 `TypeError` 语义与文案；非字符串 dict 键；`bytes`、`frozenset`、含 list 的 tuple、`Decimal`、`Fraction`、NumPy 标量、`range`；`tool.result` / `metric value` 内的 tuple、bytes、大整数；非 ASCII ISO 分隔符、跨年 ISO 周日期、多余冒号时间；fill 的超大整数；JSON 中的 NaN/Inf；`render_episode` 的 `str.join` 错误、非字符串 dict 键、孤立代理项；`python_float_repr` 的 tie-break 区间。

---

## 2. 发现（P0 = 静默错误结果/错误完成判定；P1 = 错误类型/文案或较可能的合法输入差异；P2 = 边缘类型/桥接限制）

> 复现口径：除特别说明外，输入用 `tests/test_trajectory.py` 的 `decision()`/`episode()` 形状（报告附录给出最小可运行片段）。每条给出原实现（PY）与端口（RUST）的实际输出摘要。

### P0-1 `_when` 手写替代 Python 3.12 `datetime.fromisoformat`，4 类差异（`port.rs:408-468`）

对 24,617 个生成/枚举 ISO 字符串做差分，**925 条不同**（这些影响 `as_of`、`tool.as_of`、`evidence/metric` 的 `available_at`/`as_of`/`published_at`、`fill.execution_date`，进而翻转 `time_isolated` 与 `gaps`）：

1. **跨年 ISO 周日期 → 端口返回 `None`（47 条）**：`parse_iso` 把周日期换算回 `(year, month, day)` 时，用该 ISO 年的 12 个月去减 `rem`（`port.rs:450-453`）；当周日期落在**下一年的 1 月**（如 `2020-W53-5/6/7` = 2021-01-01/02/03，`2015-W53-5`，`2016-W52-7`）时 `m>12` 返回 `None`。Python 接受这些合法 ISO 周日期（可带时间/时区，如 `2015-W53-7T09:30:00+08:00`）。
   - 复现：`assess_episode({"steps":[{"as_of":"2020-W53-5"},{"as_of":"2020-12-28"}]})`
   - PY：gap 为 `步骤 2 的决策时钟缺失或未严格递增。`（step1 合法，2020-12-28 早于 2021-01-01）
   - RUST：gap 为 `步骤 1 的决策时钟缺失或未严格递增。`（step1 被当成缺失）
   - 候选 case：`assess_episode` / `render_episode`，`as_of="2020-W53-5"`（或 `evidence.available_at="2020-W53-5"`）。
2. **非 ASCII 分隔符**：Python `fromisoformat` 允许日期与时间之间任意**单个 Unicode 字符**；端口 `parse_iso` 开头 `if !s.is_ascii() { return None; }`（`port.rs:443`）一律拒绝。324 条（如 `as_of="2024-09-23😀08:00:00Z"`：PY 合法；RUST 当缺失）。
3. **时间/偏移末尾的多余冒号段**：Python 3.12 接受 `HH:MM:SS:ffffff` 及偏移 `±HH:MM:SS:…`（如 `2024-09-23T08:00:00:30Z` → 08:00:00.300000 UTC；`+08:00:00:00` → +08:00）；端口在秒后遇到 `:` 直接失败。481 条。
4. **反向（Rust 接受、Python 拒绝）**：偏移秒后的尾随 `.`/`,`（如 `2024-09-23T08:00:00+08:00:30.`、`…30,`）：Python 抛 `ValueError`→`None`，端口 `take_fraction` 把空小数当 0 接受。73 条。

### P0-2 fill 的 `OverflowError` 被静默吞掉（`port.rs:367-368`）

原实现 `try: float(q)… except (TypeError, ValueError): valid_fill=False` **不捕获 `OverflowError`**，故 `quantity`/`price` 为 `10**400` 时整个 `assess_episode` 抛 `OverflowError: int too large to convert to float`。端口 `match (py_float(&q_raw), py_float(&p_raw)) { …, _ => false }` 把 `OverflowError` 也当成"无效 fill"跳过并正常返回评估结果（可能把有买卖的 episode 判成无成交/不完整）。
- 复现：`assess_episode({"steps":[{"as_of":"2024-09-23","fills":[{"symbol":null,"quantity":10**400,"price":1}]}]})`
- PY：`OverflowError: int too large to convert to float`；RUST：正常返回 `incomplete_episode`（无异常）。
- 同类：`price=10**400`、sell fill 的 `quantity=10**400`；而 `portfolio_before`/`portfolio_after` 的数量 `10**400` 两边都正确传播 `OverflowError`（这条是对的）。

### P0-3 `parse_py_float` 不接受 Unicode 十进制数字（`port.rs:143-155`）

Python `float()` 接受任意 Unicode `Nd` 数字（`float("٢٠")==20.0`、`"２０"`、`"২০"`、`"1٠"`、`"١.٢"`、`"٠.٢"`）；端口只认 ASCII 数字并判为非法。后果：
- `assess_episode` fill `quantity="٢٠"`：PY `entry_filled=True, sample_kind=closed_trade_episode, structurally_complete=True`；RUST `entry_filled=False, sample_kind=incomplete_episode`。
- `validate_decision` portfolio 数量 `"٢٠"` + `action="buy"`：PY `ValueError: action: an existing position requires a management action`；RUST 接受（当成无持仓）。
- `portfolio.actual_weights["510300"]="٠.٢"` + `hold weight=0.3`：PY `ValueError: target_weight: hold/wait cannot change exposure`；RUST 接受。
- 候选 case：`assess_episode` 的 fill quantity `"٢٠"`；`validate_decision` 的 portfolio 数量/权重用 Unicode 数字字符串。

### P0-4 `_number` 的精确类型检查被桥接/端口放宽或改成 TypeError（`trajectory.py:38-41`、`port.rs:201-204`）

原实现 `type(value) not in (int, float)`：**只认精确的 `int`/`float`**（`bool` 也被拒），拒绝 float/int 子类（含 `np.float64`、`IntEnum`、自定义子类）并抛 `ValueError: … expected finite number in …`。端口经 `pyconv` 丢失类型：
- `target_weight=np.float64(0.2)`：PY `ValueError: target_weight: expected finite number in 0..0.6`；RUST **成功返回** `target_weight: 0.2`。`max_loss_pct=np.float64(5)` 同理。
- 自定义 `class F(float)`、`IntEnum`、`class MyInt(int)`（`MyInt(0)`）：PY `ValueError`；RUST 按普通 int/float 接受（`MyInt(0)` 甚至进入 "entry or increase must be positive"）。
- `Decimal("0.2")`、`Fraction(1,5)`、`np.int64(0)`：PY `ValueError: target_weight: expected finite number in 0..0.6`；RUST `TypeError: unsupported argument type Decimal / Fraction / int64`。
- 反向（原实现接受、端口报错）：`portfolio.positions["510300"]=Decimal(20)`（原实现 `float(Decimal)` 得到 20.0）→ RUST `TypeError: unsupported argument type Decimal`；fill `quantity=Decimal("20")` 同样 PY 闭合成交、RUST 报错；`metric` 的 `value=date/Decimal` 同理。
- 仓库 `.venv` 装有 numpy/pandas；经 JSON 落盘的 app 路径不会带 `np.float64`，但任何进程内调用方（以及 shadow 的公共 API 承诺）会命中。`IntEnum`/`Decimal` 同理。
- 候选 case：`validate_decision` 的 `target_weight=np.float64(0.2)`、`Decimal("0.2")`、`Fraction(1,5)`；`max_loss_pct=np.float64(5)`；`portfolio` 数量 `Decimal(20)`。

### P0-5 `_contains` 递归了 tuple，原实现只看 dict/list（`trajectory.py:175-182`、`port.rs:280-282`）

Python `_contains` 对 `tuple` 不递归（落到 `value == ref`，必然 False）；端口把 `PyVal::Tuple` 与 `List` 一起递归，于是 `tool.result` 中仅以 tuple 包裹的证据/指标引用会被端口判为"可追溯"。
- 复现（`episode()` 改首步）：`steps[0].tools[0].result = {"sources": [(evidence_dict,)]}`
  - PY：`source_traceable=False`，gaps 含 `步骤 D1 的 PBOC-20240924 无法对应本轮实际工具结果。`
  - RUST：`source_traceable=True`，该 gap 消失（其余 check 相同）。
- 也可 `{"x": ("prefix", SRC)}` / `{ "x": (["a", SRC],) }`。
- 候选 case：`assess_episode` 的 tool result 用 tuple 包引用（需以 `$tuple` 标记或 Python 端生成录制）。

### P0-6 `py_eq` 的跨类型数值/字节比较不等价（`port.rs:84-94`）

1. **大整数 vs float**：Python `10**30 == 1e30` 为 **False**（整数精确比较）；端口 `Big` 解析成 `f64` 后比较，判 **True**。`10**400 == inf` 也是 Python False、端口 True（`parse::<f64>` 得 inf）。
   - 复现：`episode()` 首步 `metrics=[{"metric_ref":ref,"value":10**30}]`，`tool.result={"metrics":{ref:{"value":1e30}}}`
   - PY：`metrics_traceable=False`，gap `步骤 D1 的 … 数值与工具原返回未绑定或不一致。`
   - RUST：`metrics_traceable=True`，该 gap 消失。
2. **bytes 等 `Other` 值**：Python `b"v" == b"v"` 为 True；端口两侧都变成 `Other("bytes")`，`py_eq` 只对同类型 Int/Float/Str/… 比较，`Other` vs `Other` 为 False。于是 `item["value"]=b"v"`、`tool` 返回 `b"v"` 时：PY 绑定成功，RUST `metrics_traceable=False`。symbol 列表里的 bytes 成员、fill.symbol 为 bytes 等同理。
- 候选 case：`assess_episode` 的 metric 值 `10**30` vs `1e30`、`b"v"` vs `b"v"`。

### P0-7 bytes 的真值恒为真（`port.rs:80` `PyVal::Other(_) => true`）

Python `bool(b"")` 为 False。端口对所有 `Other`（bytes/path 等）恒真。可翻转完成判定：
- `tool.call_id=b""`：PY `tool_traceable=False` + gap + 级联 `source/metric` 失败 + `complete=False`；RUST 视为成功工具，`complete=True, gaps=[]`。
- `trajectory["result"]=b""`：PY `outcome_recorded=False`（`缺少程序记录的结果。`）；RUST `True`、`complete=True`。
- `generation.run_id=b""`：PY `generation_recorded=False`、`countable_model_episode=False`；RUST `True`、`countable_model_episode=True`。
- `program_result.counterfactuals=b""`：PY 不置位；RUST 置 `counterfactual_recorded=True`。
- 候选 case：`assess_episode` 的 `call_id=b""`、`result=b""`、`generation.run_id=b""`。

### P0-8 非字符串键 dict / 未处理 marker 在 `from_value` 被当成普通 dict（`port.rs:43-57`；`pyconv.rs:315-346`）

`pyconv` 把非字符串键 dict 编成 `{"$dict": [[k,v],…]}`，把含高+低代理项相邻的 str 编成 `{"$codepoints":[...]}`；而 `port.rs::from_value` 只识别 `$num/$int/$float/$object/$tuple/$set/$utf16/$path/$bytes`，**没有 `$dict`/`$codepoints`/`$date`/`$datetime`/`$decimal` 等**。后果（均为静默错结果）：
- `render_episode` JSON 块里的非字符串键 dict：Python `json.dumps({1:"c", 2.5:"b", None:"d"})` → `{"1":"c","2.5":"b","null":"d"}`；RUST 输出 `{"$dict":[[1,"c"],[2.5,"b"],[null,"d"]]}`。tuple 键：PY `TypeError: keys must be str, int, float, bool or None, not tuple`；RUST 输出 `$dict` 且成功。
- `positions` 用整数键：`episode` 全部 `symbol=7`、`steps[2].portfolio_after={"positions":{7:0}}`、`symbols=[7]`：PY `final_position_flat=True`；RUST `False`。
- `actual_weights={7:0.2}`：hold/increase 的持仓校验 gap 不同（见 `probe_more.py` 的 `weights int keys` 两条）。
- `evidence` 用非字符串键映射：`{1: {"evidence_id":SRC,"available_at":"2024-09-23"}}`：PY 能解析出 `SRC`；RUST 丢证据 → `decisions_valid=False`、`source_traceable=False`，级联 gap 与 `metrics_traceable` 差异。
- `render_episode` 的 `sample_origin=([1],)`：Python `origins.get` 抛 `TypeError: unhashable type: 'list'`；RUST `_ => "未登记"` 正常渲染。
- `symbols=[frozenset({1})]`：Python `set(...)` 接受 frozenset（hashable）；RUST 把 `$set` 视为 unhashable → `TypeError: unhashable type: 'set'`。`decision.symbol=frozenset({1})` 同理。
- 反向：`symbols=[([1],)]` / `decision.symbol=([1],)`：Python `set.add` 对"含 list 的 tuple"抛 `TypeError: unhashable type: 'list'`；RUST `unhashable()` 只检查 List/Dict/Set，**不递归 tuple**，于是接受并返回完整评估结果。
- 候选 case：`render_episode` 的 `opportunity={"d":{1:"c",2.5:"b",None:"d"}}`；`assess_episode` 的 `positions={7:0}`、`evidence={1:{...}}`、`symbols=[frozenset({1})]`、`symbols=[([1],)]`、`origin=([1],)`。

### P0-9 孤立代理项 / `$codepoints` / `$utf16` 被静默损坏（`port.rs:52-54`、`from_value`）

`python.md` 明确：`Value` 参数用 `$utf16`/`$codepoints` 承载 Python 的代理项。原实现（Python `str` 可含孤立代理项）正常接受并原样返回/输出；端口 `from_value` 对 `$utf16` 在 `from_utf16` 失败时退化成 `Other("str")`，对 `$codepoints` 完全没处理（变成普通 dict）：
- `validate_decision` 的 `reasoning_summary="a\udc80b"`：PY 接受并返回该字符串；RUST `ValueError: reasoning_summary: expected nonempty text up to 3000 characters`。
- `symbol="5103\udc8000"` 且在 `symbols` 中：PY 接受；RUST `ValueError: decision: unknown action or symbol`。
- `render_episode({"steps":[],"opportunity":{},"episode_id":"EP\udc80X"})`：PY 输出 `Episode：EP\udc80X`；RUST 输出 `Episode：<str>`。
- `opportunity={"x":"a\udc80b"}`：PY 原样写出 JSON；RUST `TypeError: Object of type str is not JSON serializable`。
- 显式代理对 `"a\ud800\udc00b"`：PY 原样；RUST 把 `{"$codepoints":[97,55296,56320,98]}` 当 dict 渲染成 JSON。
- 正常 astral emoji（`"\U0001f600"`）走 `$utf16` 有效路径，两边一致（已核对）。
- 候选 case：`validate_decision` `reasoning_summary` 含 `\udc80`；`render_episode` `episode_id`/`opportunity` 含孤立代理项与 `\ud800\udc00`。

### P1-1 JSON NaN/Inf 错误文案缺后缀（`port.rs:477`）

Python 3.12 `json.dumps(..., allow_nan=False)` 的文案带具体值：
- `render_episode({"steps":[],"opportunity":{"x":float("nan")}})` → PY `ValueError: Out of range float values are not JSON compliant: nan`；RUST `ValueError: Out of range float values are not JSON compliant`。
- `inf` / 嵌套 `-inf` 分别缺 `: inf` / `: -inf`；`decision.management`、`review=nan`、`portfolio_before` 中出现时同样。
- ADR-002 要求错误原文；`record --messages` 下会报 `error wording only`。候选 case：`render_episode` 的 `opportunity`/`review` 含 NaN/Inf。

### P1-2 `python_float_repr` tie-break 与 Python `repr` 不一致（`port.rs:160-168`）

同一 double 有多个最短十进制表示时，Python `repr` 与端口的 `{:e}` 选法不同。对 36,000 个随机/特殊有限 double 做 JSON 渲染对比，**7 个值不同**（全部同 double、都能 round-trip；Python 选 `.2`/`.12`，Rust 选 `.3`/`.13`）：
- `2230330988537225.2` → PY `2230330988537225.2`，RUST `2230330988537225.3`
- `-843610122181899.2` → `-843610122181899.2` vs `-843610122181899.3`
- `-208616587627316.12`、`865264228668128.2`、`-1196904035739319.2`、`-1618868050054518.2`、`645492182622080.2` 同类。
- 影响 `render_episode` 的所有 JSON 浮点（机会/管理/风险/结果/工具/反事实块）及 `py_str(float)`（gap 标签、step_id 等）。其余 35,993 个值与 `json.dumps` 一致（含 0.0/-0.0、1e15/1e16/1e-4/1e-5、5e-324、1e308 等）。
- 候选 case：`render_episode` `opportunity={"v":[2230330988537225.2]}`；`step_id=2230330988537225.2` 的 gap 文本。

### P1-3 `TypeError` 语义/文案多处不等价（`port.rs` py_* 助手）

录制零 TypeError case，实测：
1. **集合成员 + 不可哈希 symbol**：`validate_decision(decision(symbol=[]), symbols={"x"}, …)`：Python `[] in {"x"}` → `TypeError: unhashable type: 'list'`；端口 `py_contains` 对 Set 只做 `py_eq`、不查 unhashable → `ValueError: decision: unknown action or symbol`。（`symbol={"a":1}` 同理 `dict` vs ValueError。）
2. **`symbols` 为 bytes**：`decision(symbol="510300"), symbols=b"510300"`：PY `TypeError: a bytes-like object is required, not 'str'`；RUST `TypeError: argument of type 'bytes' is not iterable`。
3. **`evidence_ids` 参数为 bytes**：`evidence_ids=b"PBOC-20240924"`：PY `set(bytes)` 得整数集合 → `ValueError: evidence_ids: duplicated or unobserved reference`；RUST `TypeError: 'bytes' object is not iterable`（类型都变了）。
4. **`str.join` 非可迭代**（`render_episode` 的 `evidence_ids`/`metric_refs` 为非 list 的未校验 decision）：`None`/`5`/`True`/`5.0` → PY `TypeError: can only join an iterable`；RUST `TypeError: 'NoneType'/'int'/'bool'/'float' object is not iterable`。bytes → PY `sequence item 0: expected str instance, int found`；RUST `'bytes' object is not iterable`。
5. **join 集合里的非 str 项下标**：`decision.evidence_ids={SRC, 1}`，`PYTHONHASHSEED=4` 时集合迭代顺序为 `[SRC, 1]`：PY `sequence item 1: expected str instance, int found`；RUST 对 Set 硬编码 `sequence item 0`（`port.rs:492-493`）。换 hash seed 顺序反转时两端都可能报 0，属不稳定差异。
6. **join 非字符串键 dict**：`decision.evidence_ids={1:"a",2:"b"}`：PY `TypeError: sequence item 0: expected str instance, int found`；RUST 不报错，`证据引用：$dict`（把错误降成错误内容）。
7. **bytes 的 `str()`**：`step_id=b"x"`（再令 `as_of="bad"`）时 gap 为 `步骤 b'x' 的…` vs `步骤 <bytes> 的…`；`py_repr`/`py_str` 只特殊处理 str/数值/容器，`Other` 统一 `<name>`，与 Python `repr(bytes)`/`repr(path)` 不同。
8. **绑定层关键字参数文案**：缺参 `TypeError: validate_decision() missing 1 required keyword-only argument: 'metric_refs'` vs `… missing 1 required keyword argument: 'metric_refs'`；位置参数个数 `takes 1 positional argument` vs `takes 1 positional arguments`（keyword-only 本身已强制、额外 kw 文案一致）。`diff` 把绑定 TypeError 视为与任意错误相符，但 ADR-002 的原文要求下仍是差异。
- 候选 case：`validate_decision` `symbol=[]` + `symbols={"x"}`；`symbols=b"..."`；`evidence_ids=b"..."`；`render_episode` 的 `decision.evidence_ids=None/5/b"AB"/{SRC,1}/{1:"a"}`；`step_id=b"x"`。

### P1-4 桥接层直接拒绝 `range`/`date`/`Decimal` 等，而原实现接受或按自身规则处理

`range` 作为 `evidence_ids`：PY `set(range(5))` → `ValueError: evidence_ids: duplicated or unobserved reference`；RUST `TypeError: unsupported argument type range`（`pyconv::from_py` 不做 `range`/`date` 编解码）。`metric`/`fill`/`portfolio` 中的 `date`、`datetime`、`Decimal` 同样（见 P0-4）。这是生成胶水的能力边界，但对外就是行为差异；若最终接线契约限定为 JSON 形状输入，应在契约里写明并让调用方保证。

### P2 其它已核对项（低风险/已匹配，供判断）

- 已验证一致：`_text`/`_texts` 的空白集合与 Python 29 个 `str.isspace()` 码点完全一致（逐码点比对）；`strip()`、Unicode 字符数（3000/3001 emoji 边界）一致；`-0.0`、`1e-9` 阈值、`10**400` 在 `target_weight`/`max_loss_pct` 的 `OverflowError`、bool 拒绝、`target_weight`/`max_loss_pct` 的 `"0..0.6"`/`"0..100"` 文案、`alternatives`/`risk_plan`/`management`/`uncertainties` 校验、`_position` 基本 dict/list 行为、`_entries`/`_identifier`/`_contains`（不含 tuple）深度 15/16 边界、`_metric_values` 的 suffix/compact 绑定、`review` 显式覆盖与 truthiness、`generation` 顶层回退、`kind`/`complete`/`gaps` 去重、JSON 整数/大整数/字符串转义/缩进/空容器/tuple/set/bytes 错误（`Object of type set/bytes is not JSON serializable` 文案一致）、`json.dumps` 的浮点舍入（除 tie-break 外 35,993/36,000）、JSON 中的 `-0.0`、`Decimal` 在 portfolio 被原实现接受而端口报错（已列 P0-4）等。
- 不稳定/环境依赖：集合/`symbols` 的迭代顺序来自 bridge 保存的 `$set` 数组顺序，与 Python 同进程的 set 迭代一致；但跨进程 hash seed 会改变 Python 报错下标（P1-3.5）。`enum.IntEnum`/`np.float64` 需 numpy 环境（本机 `.venv` 有）。
- 备注：`rust-anything.json` 中 3 个导出所有参数均为 `unknown`；`record` 的 136 个非 test case 没有构造出合法 `decision`/episode，深路径的 gate 证据实际上主要来自 `tests/test_trajectory.py` 的 56 条调用。

---

## 3. 是否建议 wire

**不建议按当前证据直接 wire 并宣称等价。** 理由：
1. 192/192 只覆盖录制调用（约 2/3 是浅层错误），而复审发现的是**静默结果错误**（P0-1/2/3/5/6/7/8/9：完整性/可追溯性检查翻转、JSON 文本损坏、错误类型被降级），以及 P1 的文案与 TypeError 差异；其中 `fill` 溢出、`np.float64`/`Decimal`、bytes、tuple `_contains`、非 str dict 键、孤立代理项都可能在进程内调用方出现，且端口会**成功返回错误结果**而非报错。
2. 若业务确认调用面**仅限 JSON 落盘形状**（`episode_runner.py`/`cli.py` 经 `episode.episode_trajectory` 与 `json.loads`，`episode_runtime.py` 的 model/tool payload 也是 JSON 类型），则 P0-4/6/7/8/9 的大部分类型差异不会在 app 主链路出现；此时可考虑在 `MAP.md` 标为 **partial（JSON-only 契约）** 并记录已知差异，但 P0-1（ISO 周日期/非 ASCII 分隔符/多余冒号/尾随点）、P1-1（NaN 文案）、P1-2（浮点 tie-break）仍可能在合法 JSON 字符串/浮点输入上触发，尤其是日期与 metric/金额值；在修复或加 case 前仍不应把 unit 标为"已验证等价"。
3. 建议顺序（由用户决定是否接受差异）：① 修 `from_value`（`$dict`/`$codepoints`/`$date`…）与 `py_eq`/`truthy`/`unhashable`/`_contains` 的容器语义；② 修 fill 溢出与 `_when` 周日期/非 ASCII/多余冒号/尾随点（或改为调用成熟的 ISO 解析并复刻 Python quirks，成本高，需用户确认口径）；③ 修 NaN 文案与 `python_float_repr`（可用 Python 兼容的 David Gay/Ryu tie-break 实现或接受 known-diff，但 known-diff 需用户同意）；④ 补 `record --inputs` 新 case 覆盖第 1.3 节全部 missed 行与 TypeError 路径；⑤ 再 wire/app 验证。

---

## 4. 候选新增 case（仅建议，未写入 `cases.jsonl`）

> 说明：以下均可加进 `record --inputs`（Python 端构造）；JSONL 无法直接表达的 `set/bytes/frozenset/Decimal/np.float64/日期对象/代理项` 需用标记或 Python 生成器录制，或先作为差分脚本的回归测试。`fn` 与关键输入如下（完整可运行脚本见附录/`%TEMP%\traj-review\repro_summary.py`）。

| # | fn | 候选输入（关键差异字段） | 主要发现 |
|---|---|---|---|
| C1 | assess_episode / render_episode | `steps[0].as_of="2020-W53-5"`，或 `evidence.available_at="2020-W53-5"` | P0-1.1 |
| C2 | assess_episode / render_episode | `as_of="2024-09-23😀08:00:00Z"` | P0-1.2 |
| C3 | assess_episode | `as_of="2024-09-23T08:00:00:30Z"`；`evidence.available_at="…+08:00:00:00"` | P0-1.3 |
| C4 | assess_episode | `evidence.available_at="2024-09-23T08:00:00+08:00:30."` | P0-1.4 |
| C5 | assess_episode | `steps[0].fills[0].quantity=10**400`；`price=10**400`；`steps[2].fills[0].quantity=10**400` | P0-2 |
| C6 | assess_episode | `steps[0].fills[0].quantity="٢٠"` | P0-3 |
| C7 | validate_decision | `portfolio.positions["510300"]="٢٠"` + `buy`；`actual_weights["510300"]="٠.٢"` + `hold weight=.3` | P0-3 |
| C8 | validate_decision | `target_weight=np.float64(.2)`；`max_loss_pct=np.float64(5)`；`target_weight=Decimal("0.2")`；`Fraction(1,5)`；`np.int64(0)`；自定义 `float`/`int` 子类 | P0-4 |
| C9 | validate_decision / assess_episode | `portfolio.positions[sym]=Decimal(20)`；fill `quantity=Decimal("20")`；metric `value=date(2024,9,23)` | P0-4 / P1-4 |
| C10 | assess_episode | tool `result={"sources":[(evidence,)]}` 或 `{"x":("prefix",SRC)}` | P0-5 |
| C11 | assess_episode | metric `value=10**30` vs tool `1e30`；metric `value=10**400` vs tool `inf`；metric `value=b"v"` vs tool `b"v"` | P0-6 |
| C12 | assess_episode | `tool.call_id=b""`；`trajectory.result=b""`；`generation.run_id=b""`；`program_result.counterfactuals=b""` | P0-7 |
| C13 | render_episode | `opportunity={"d":{1:"c",2.5:"b",None:"d"}}`；`{"d":{(1,):"a"}}`；`sample_origin=([1],)` | P0-8 |
| C14 | assess_episode | `positions={7:0}`（`symbol=7, symbols=[7]`）；`evidence={1:{…}}`；`actual_weights={7:.2}`；`symbols=[frozenset({1})]`；`symbols=[([1],)]` | P0-8 |
| C15 | validate_decision / render_episode | `reasoning_summary="a\udc80b"`；`symbol="5103\udc8000"`；`episode_id="EP\udc80X"`；`opportunity={"x":"a\udc80b"}`；`"a\ud800\udc00b"` | P0-9 |
| C16 | render_episode | `opportunity={"x":float("nan")}`；`{"x":float("inf")}`；`review=float("-inf")` | P1-1 |
| C17 | render_episode | `opportunity={"v":[2230330988537225.2]}`；`-843610122181899.2`；`step_id=2230330988537225.2` + bad as_of | P1-2 |
| C18 | validate_decision | `decision.symbol=[]` + `symbols={"x"}`；`symbols=b"510300"`；`evidence_ids=b"PBOC-20240924"` | P1-3.1-3 |
| C19 | render_episode | `decision.evidence_ids=None/5/True/5.0/b"AB"/{SRC,1}/{1:"a",2:"b"}`；`metric_refs=None/5` | P1-3.4-6 |
| C20 | assess_episode | `step_id=b"x"` + `as_of="bad"` | P1-3.7 |
| C21 | validate_decision | 缺 `metric_refs`；多传 `extra=1`；位置传参 | P1-3.8 |
| C22 | validate_decision | `evidence_ids=range(5)`；`evidence_ids=Decimal("1")` 等 | P1-4 |
| C23 | （补 missed 行） | 合法 decision + `action="fly"` / `symbol="OTHER"`；`buy` 且 `target_weight=None`；`buy` 且 `target_weight=0`；`hold` 且 `weights` 不等；`prior_thesis_status="bad"`；`evidence_ids` 非 list；`steps` 含非 dict 行；`steps[i].decision` 非 dict；`fills` 非数值；`evidence` 为 `None` | 1.3 未覆盖分支 |

---

## 附录：最小复现脚手架

运行：`$env:PYTHONPATH="<repo>\src;<repo>\rust\trajectory\python"; <repo>\.venv\Scripts\python.exe repro.py`（`repro.py` 可直接用 `%TEMP%\traj-review\repro_summary.py`；其核心如下）。

```python
import sys
REPO = r"E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022"
sys.path.insert(0, REPO + r"\src"); sys.path.insert(0, REPO + r"\rust\trajectory\python")
import qagent.trajectory as P, trajectory as R

SO, SRC = "510300", "PBOC-20240924"
M = f"metric:{SO}:2024-09-23:return_20d"
def decision(action="buy", weight=.2):
    return {"action": action, "symbol": SO, "target_weight": weight,
            "reasoning_summary": "政策改善流动性预期。", "hypothesis": "降准影响传导。",
            "evidence_ids": [SRC], "metric_refs": [M],
            "alternatives": [{"action": "buy", "reason": "a"}, {"action": "sell", "reason": "b"}, {"action": "wait", "reason": "c"}],
            "risk_plan": {"invalidation": "i", "exit_conditions": ["e"], "review_triggers": ["r"], "max_loss_pct": 5},
            "management": {"what_changed": "w", "prior_thesis_status": "new", "why_action_now": "y"},
            "uncertainties": ["u"]}

def call(mod, fn, *a, **k):
    try: return ("ok", getattr(mod, fn)(*a, **k))
    except BaseException as e: return ("err", type(e).__name__, str(e))

# 例：P0-5（tuple result）
row = {"as_of": "2024-09-23", "decision": decision("wait", None),
       "evidence": [{"id": SRC, "available_at": "2024-09-23T08:00:00+08:00"}],
       "metrics": {M: {"value": 3, "as_of": "2024-09-23"}},
       "tools": [{"call_id": "T", "name": "n", "status": "success", "as_of": "2024-09-23",
                  "result": {"sources": [({"id": SRC, "available_at": "2024-09-23"},)], "metrics": {M: {"value": 3}}}}],
       "fills": []}
traj = {"steps": [row], "opportunity": {"event": "e", "hypothesis": "h"}, "result": {"x": 1},
        "program_result": {"counterfactuals": [1]}, "review": {"summary": "s"}}
for name, args in [("C10", ("assess_episode", traj)), ("C13", ("render_episode", {"steps": [], "opportunity": {"d": {1: "c", 2.5: "b", None: "d"}}})),
                  ("C16", ("render_episode", {"steps": [], "opportunity": {"x": float("nan")}}))]:
    print(name, "PY:", call(P, *args), "RUST:", call(R, *args))
```

（完整 20 组复现的输出见 `%TEMP%\traj-review\repro_summary.out`；状态：`probe_*` 脚本共 141+136+122+144 条探针，差异数分别为 22+20+26+31；ISO 枚举 24,617 条 925 差异；随机 double 36,000 个 7 差异；192 条录制用例 192/192 一致。）
