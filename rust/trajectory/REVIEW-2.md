# `rust/trajectory` 第二轮独立复审（REVIEW-2）

复审对象：`src/qagent/trajectory.py` 的 PyO3 端口 `rust/trajectory/`（`src/port.rs`、手工增强的 `src/pyconv.rs`、`python/trajectory/__init__.py`、`src/lib.rs`、`python/trajectory/_native.pyd`、`cases.jsonl`、`review-inputs.jsonl`）。
复审日期：2026-12-20。复审者未参与该端口实现或修复；本轮只新增本文件，未修改 `port.rs`、原 Python、`cases.jsonl`、`review-inputs.jsonl`、`MAP.md` 或其他 crate，未 commit/push。
方法：读 `rust-anything` 的 `SKILL.md` / `whole-app.md`、第一轮 `REVIEW.md`、`src/qagent/trajectory.py`、`tests/test_trajectory.py`、`src/qagent/episode*.py`、`cli.py`、`port.rs`、`pyconv.rs`、`lib.rs`、`python/trajectory/__init__.py`、`cases.jsonl`、`review-inputs.jsonl`、`recorded-from.json`、`.rust-anything/{last-gate,diff-history,tests}.json`、`driver.py`；用真实 Python（`.venv\Scripts\python.exe` 3.12.10，numpy 2.2.6；`PYTHONPATH=<repo>\src;<repo>\rust\trajectory\python`）同时加载原模块 `qagent.trajectory` 与端口 `trajectory`，不联网、不调用模型。全部临时探针与输出在 `%TEMP%\traj-review2\`（`common.py`、`replay_cases.py`、`probe_regress.py`、`isoutil.py`、`iso_fuzz.py`、`probe_iso_more.py`、`probe_float.py`、`probe_types.py`、`probe_num.py`、`probe_deep.py`、`probe_seed.py` 及对应 `.out`/`.log`），未写入仓库。

当前快照（2026-12-20）：
`port.rs` SHA-256 `d76119c8…`（800 行文件；gate 计 780 行 / 386 行 Python = 2.0x）、`pyconv.rs` `4b7c435a…`、`lib.rs` `62e1d0a7…`、`python/trajectory/__init__.py` `6ca2af6d…`、`_native.pyd` `b21acaba…`（mtime 15:15:47，晚于 `last-gate` 的 `2026-12-20T07:15:45Z` 即本地 15:15:45）、`cases.jsonl` `18a59ebb…`、`review-inputs.jsonl` `26532e1d…`、`trajectory.py` `6af30c41…`（与 `recorded-from.json.file_sha256` 一致）。
`diff-history.jsonl` 最新一条 `port=d76119c8…, passed:309/309` 与当前 `port.rs` 一致；`last-gate.json`：`passed:true`、`behavior 309/309`、`held-out 107 fresh seed 866562970 failed 0`、`coverage 365/365`、`tests 4 tests/24 assertions`、`comparison` 无 tolerance、无 known-diffs、`messages:true`、未忽略 key order。**本轮未重跑 `gate`**（未重新 fmt/clippy/held-out），这些数字引用 gate 输出；我独立重放了录制用例并做了差分。

---

## 1. 第一轮 P0/P1 是否确实修复（实测）

独立重放：不经过 rust-anything driver，用 `driver.dec` 解码 `cases.jsonl` 的 marker 后调用原模块/端口/录制期望三方比对，**309/309 一致**（P==R、R==录制期望，含 `post` 输入未被修改的检查）。在 `PYTHONHASHSEED=0,1,2,3,4,5,42,12345,999` 下各重放一遍，仍全部 309/309（录制用例对 hash seed 稳定）。

对第一轮所有具体复现条目写了 300 条回归探针（`probe_regress.py`），**仅 3 条仍不同**（都是本轮新发现的 numpy 边缘问题，见 §3），第一轮列出的 P0/P1 均已按原复现口径修复：

| 第一轮条目 | 本轮实测 |
|---|---|
| P0-1 周日期 / 非 ASCII 分隔符 / 多冒号秒 / 尾随 `.,` 偏移 | 原 4 类复现全部一致：`2020-W53-5`、`2015-W53-7`、`2020-W53-7`、`2024-09-23😀08:00:00Z`、`…T08:00:00:30Z`、`…+08:00:00:00`、`…+08:00:30.` 等均与 Python 相同。**但更宽的 ISO 形态仍有残余差异，见 N1**。 |
| P0-2 fill 的 `OverflowError` | `quantity/price=10**400` 在首步与卖出 fill 上均抛 `OverflowError: int too large to convert to float`，一致。 |
| P0-3 Unicode 十进制数字 | fill `"٢٠"`、portfolio `"٢٠"`/`"٠.٢"`、`"２０"`、`"١.٢"` 均一致。 |
| P0-4 `_number` 精确类型检查 / 桥接 | `np.float64/float32`、`Decimal`、`Fraction`、`np.int64`、`IntEnum`、`int/float` 子类、`bool` 在 `target_weight`/`max_loss_pct` 上均与 Python 同抛 `ValueError: … expected finite number …`；`portfolio` 数量 `Decimal(20)` 原实现接受、端口也接受；fill `Decimal("20")`/`Fraction`/`np.int64` 均一致。**剩余 numpy 缺陷见 N5**。 |
| P0-5 `_contains` 递归 tuple | tuple 包裹的 source（`[(ev,)]`、`("prefix", SRC)`、`(["a", SRC],)`）均不再被端口视为可追溯，gap 与 Python 一致。 |
| P0-6 `py_eq` 大整数/bytes | `10**30` vs `1e30`、`10**400` vs `inf` 判不相等（gap 一致）；`b"v"` vs `b"v"` 绑定成功；bytes symbol/集合成员一致。 |
| P0-7 bytes 真值 | `call_id=b""`、`result=b""`、`run_id=b""`、`counterfactuals=b""` 均按 Python 假值处理，级联 gap 一致。 |
| P0-8 `$dict`/非 str 键/`$codepoints`/frozenset/含 list 的 tuple | `render` 非 str 键 dict（含 `1/2.5/None`）、tuple 键报错、`sample_origin=([1],)`、`positions={7:0}`、`actual_weights={7:.2}`、`evidence={1:…}`、`symbols=[frozenset({1})]`、`symbols=[([1],)]`、`$object`/`$set` 类 marker-shaped 普通 dict 均一致。 |
| P0-9 孤立代理项 / `$codepoints` / `$utf16` | `reasoning_summary="a\udc80b"`、`symbol="5103\udc8000"`、`episode_id="EP\udc80X"`、`opportunity={"x":"a\udc80b"}`、显式 `\ud800\udc00` 对、astral emoji 全部一致（原样接受/返回/输出）。 |
| P1-1 JSON NaN/Inf 文案 | `nan`/`inf`/`-inf`（`opportunity`、`review`、`management`、`result`、NaN/Inf key）均带 `: nan`/`: inf`/`: -inf` 后缀，一致。 |
| P1-2 `python_float_repr` tie-break | 120,000 个随机 bit-pattern double + 40,000 个随机十进制字面量 + 20,000 个 `a.xx` tie 候选 + 已知 7 个 tie 值 + 10,000 个 dict float 键 + 300 个 `step_id` gap 文本，**0 差异**。 |
| P1-3 TypeError 语义/文案 | `symbol=[]`+`symbols={"x"}`、`symbols=b"…"`、`evidence_ids=b"…"`、`join` 的非可迭代/`bytes`/set/非 str 键 dict、`step_id=b"x"`、标量/Path 等均一致；绑定层缺参（`missing 1 required keyword-only argument: 'metric_refs'`）、多参、多位置参数文案也一致（见 §3-N3 的 wrapper 说明）。 |
| P1-4 `range`/date/Decimal 桥接 | `evidence_ids=range(5)/range(0)/Decimal("1")/date/datetime`、`evidence_ids` 为 tuple/set/dict、`range`/`Decimal` 作 `symbols`/`metric_refs` 均与 Python 同错/同结果。 |

其它已验证一致：`-0.0`、`1e16/1e15/1e-4/1e-5`、`5e-324`、`1.797…e308` 的 JSON 输出；JSON 字符串转义、空容器、`-0.0`、`NaN` 键；`validate_decision` 的 `NaN/Infinity` `target_weight`/`max_loss_pct` 文案；`_when` 对普通日期/带时区时间/空格分隔/紧凑格式/`W` 周日期（含跨年）/非 ASCII 分隔符/秒后多冒号/偏移秒的常规与已列边缘；`Deepcopy` 语义（端口不修改入参）；`review=None` 与显式 `review`；`steps`/`items` 回退；`steps` >2000、非 dict、`generation` 回退；`gaps` 去重；`render` 末行换行。

**第一轮修复结论：P0/P1 按第一轮给出的复现输入全部修复；新问题集中在 (a) 更宽 ISO 形态、(b) numpy 子类/精度、(c) Decimal/自定义对象/不可编码类型（进程内 API）、(d) 深嵌套/循环结构、(e) 手工改动的可维护性。**

---

## 2. 额外独立查找：309 cases 之外的新差异

> 口径：以下 `PY` = `qagent.trajectory`（真实 Python 3.12.10），`RS` = 端口 `trajectory`（当前 `_native.pyd`）。除注明外均为进程内直接调用，未联网。
> **类型边界说明（先看 §4）**：app 主链路只传 JSON 形状 + 字符串集合；`Decimal/Fraction/np/date/bytes/bytearray/frozenset/Enum/自定义对象/complex/time/timedelta/UUID` 只会在进程内直接 import `trajectory`（或 shadow drop-in）时出现。N1–N2 与 N10 在 app 路径可达（N1 经 `available_at`），其余为进程内 API 差异。

### N1（P1，JSON 路径可达）`_when` 自写 ISO 解析仍不等价于 Python 3.12 `datetime.fromisoformat`

对 16,830 个候选做差分（系统枚举星期/时间/时区/分隔符 + 手写边缘 + 变异/随机），**620 个不同**：619 个「Python 接受 → 端口返回 `None`」，1 个「Python 拒绝 → 端口接受」。定向矩阵（1,427 个日期/周日期/时间/时区组合）268 个不同：212 个端口 `None`，48 个端口解析值**晚于** Python，8 个端口解析值**早于** Python。

Python 3.12 的 `fromisoformat` 远比手写实现宽松，端口漏掉的典型形态（均为 Python 接受、端口 `None`，因此会翻转 `time_isolated`/`gaps`）：
1. **时区前的单字符宽松**：`2024-09-23T08:00:00x+08:00`、`2024-09-23T08:00:00 Z`、`…08:00:00\t+08:00`、`…08:00:00xZ`（Python 均视为 08:00:00 + 偏移；端口 `None`）。`…08:00:00xy+08:00`、`…08:00:00  +08:00` Python 拒绝。
2. **多一位/少几位的秒与紧凑时间**：`2024-09-23T08:00:000Z`、`…T08:00:005Z`、`…T08000Z`、`…T0800000Z`、`…T08000000Z`、`…T08:000+08:00`（Python 接受并把多出的秒位/紧凑位按 0 秒或忽略；端口 `None`）。
3. **≥6 位小数后的任意字符**：`…T08:00:00.123456789tZ`、`…12345678T9Z`、`…123456W789Z`、`…123456789.xyz+08:00`；而 `<6` 位小数后跟杂质（`.5x+08:00`）Python 拒绝。
4. **`YYYY-Www-` 直接跟时间**：Python 把末尾 `-` 当日期/时间分隔符：`2024-W39-08:00:00Z`、`2024-W39-23:59:59+08:00` 均合法；端口把 `-` 当「星期前缀」要求 1–7，返回 `None`。
5. **紧凑周日期后无分隔符**：`2024W39118:00:00Z` → Python `18:00:00`；端口把首位当分隔符后只剩一位小时 → `None`。`2024W39008:00:00Z` 同理。
6. **端口接受、Python 拒绝**：扩展周日期 + 数字分隔符 + 时间，如 `2020-W53-5123:59:59+08:00`、`2024-W39-1108:00:00Z`（Python `None`，端口合法）；`2024-W39-11080000Z` 中 Python 解析为 `11:08:00`，端口解析为 `08:00:00`（R<PY）。

**app 路径可达性（已实测）**：`episode._timestamp()` 与 `_when` 使用同一 Python 语义校验来源时间；`episode._source_snapshot()` 校验通过后**原样保留** `available_at`。实测 `_timestamp("2024-09-23T08:00:000Z")` 与 `_timestamp("2024-09-23T08:00:00x+08:00")` 均通过；把 `2024-09-23T00:00:000Z`（或 `2024-09-23T00:00:00 Z`、`…123456789xZ`）放进 `episode()` 的 `evidence[0].available_at` 后：
- PY：`time_isolated=True`、`gaps=[]`；
- RS：`time_isolated=False`、新增 `步骤 D1 的 PBOC-20240924 缺少可得时间或在决策之后才可得。`

这类字符串可由用户提供的 source packet（`episode create --source-packet` / `create_episode(sources=…)`）进入，故不是纯理论差异。**建议**：不要把 `_when` 的手写解析当作已完成等价；要么在 Rust 侧调用 Python `datetime.fromisoformat`（或照抄其实际 C 语义并做差分回归），要么在用户明确接受后以 `known-diffs` + 新 case 记录；当前直接 wire 会在这类 evidence 时间上给出不同 `gaps`。

### N2（P1 风险，必须告知用户）`rust-anything refresh` 会静默回退本轮所有手工修复

在 `%TEMP%\traj-review2\refresh-test\` 的 crate 副本上运行 `rust-anything refresh <copy>`（未动仓库），输出：
`Regenerated src/lib.rs, python/trajectory/__init__.py, src/js.rs, src/pyconv.rs, src/pynum.rs, Cargo.toml for validate_decision, assess_episode, render_episode`

- `src/pyconv.rs`：`4b7c435a…` → `f855749e…`，与仓库当前文件 `git diff --no-index` 为 **5 insertions / 134 deletions**，内容回到本轮修复前的版本（index `8a5e647`，即 `9c33bb9` 的版本）：所有 `$floatsub/$intsub/$npint/$npfloat/$frozenset`、`Decimal/Fraction/date/datetime/range/numpy` 分支、精确子类判断全部消失。
- `python/trajectory/__init__.py`：`6ca2af6d…` → `49464262…`，回退为 `validate_decision = _native.validate_decision` 等直接重导出（P1-3.8 的 Python 绑定文案修复消失）。
- `src/lib.rs` 哈希不变（`62e1d0a7…`）；`js.rs`/`pynum.rs`/`Cargo.toml` 也由 refresh 重写（内容未变）。
- 失败模式是**静默**的：refresh 退出码 0、无提示。按 `cases.jsonl` 内容判断，309 条用例不会发现这次回退（见 N3）。我没有在副本上重新 build+gate 验证这一点（时间/范围限制），但从输入 marker 与错误文案可确定：现有用例没有覆盖被回退的分支。
- 建议：把 pyconv 的新增类型逻辑与 wrapper 签名放到**不被 refresh 重写的文件/补丁流程**（或上游 rust-anything 支持自定义 codec），或至少在 refresh 后跑一个强制校验（下述回归脚本/新 case）。在修复前，任何签名变更、`refresh --batch`、重新 `bridge` 都会把本轮修复清掉且 gate 仍可能“绿”。

### N3 覆盖审查：gate 对 wrapper / pyconv 手工改动 / 新类型的覆盖

- **wrapper**：`driver.diff/gate` 通过 `native(package_dir, "trajectory")` 加载 `python/trajectory/__init__.py`，因此 309 条行为检查确实经过当前手改 wrapper 的 `validate_decision/assess_episode/render_episode`（成功路径、关键字参数、`review` 位置参数都被执行）。但手改 wrapper **专门修复的绑定错误文案**（缺关键字参数、多位置参数、未知关键字）在 309 条里**零覆盖**：`cases.jsonl` 中没有 `keyword`、`positional`、`takes`、`unexpected` 文案；全部 `validate_decision` 调用都带齐 `symbols/evidence_ids/metric_refs`，且仅 1 个位置参数；`assess_episode` 79 条 1 参 / 44 条 2 参，`render_episode` 27 条 1 参 / 45 条 2 参，均为合法调用。故 refresh 回退 wrapper 后，gate 无信号。
- **pyconv 手工新增分支**：309 条输入里的 codec marker 只有 `$float 26、$set 16、$num 13、$bytes 11、$utf16 10、$undefined 7、$dict 7、$tuple 5、$int 3、$codepoints 2`；**没有** `$decimal/$fraction/$date/$datetime/$range/$frozenset/$intsub/$floatsub/$npint/$npfloat`，也没有 np 标量、int/float 子类、frozenset、自定义对象/Enum/bytearray。`review-inputs.jsonl` 的 marker 只有 `$bytes 11、$num 9、$dict 7、$utf16 6、$tuple 5、$int 3、$set 1、$codepoints 1`。因此新增的 `from_py`/`to_py` 分支在 gate 中**基本零覆盖**（普通 int/float 仍走 `is_exact_instance_of` 为真的旧路径）。`held-out` 107 条从 `unknown` 参数类型的通用 JSON 生成器抽样，同样只会产生普通 JSON 类型与早期错误，不会碰到新分支。
- **录制/输入能否表达新类型**：不能。实测 `driver.dec` 在普通 `--inputs`（非 `snapshot_field`）下：`{"$decimal": "0.2"}`、`{"$fraction": [1,5]}`、`{"$date": …}`、`{"$range": …}`、`{"$frozenset": …}` 全部原样作为**普通 dict** 传给原实现（`$decimal/$fraction/$date/$datetime/$range` 仅在 `snapshot_field` 分支解码；`$frozenset/$npint/$npfloat/$intsub/$floatsub` 根本不在 `dec` 中）；只有 `$set/$bytes/$float/$int/$num/$tuple/$dict/$utf16/$codepoints` 可表达。因此用 `record --inputs review-inputs.jsonl` **无法**构造 `Decimal/Fraction/date/range/frozenset/np/子类` 的 case；只有 `record --from-tests -- pytest …` 里真实调用这些对象的测试，或改 rust-anything 的 dec 支持，或另做进程内差分回归。
- 结论：`gate passed (309/309)` 证明的是 **JSON 形状 + 少量已录制 marker** 与当前 wrapper 的成功路径；它不证明新类型、绑定错误文案、深嵌套/循环，也不防 refresh 回退。不要把 “gate passed” 当成“手工增强已验证”。

### N4（P1，进程内 API）`Decimal`/`Fraction` 数值相等语义多处错误，会翻转 `metrics_traceable`

`_metric_values` 绑定与 `_contains` 都依赖 `==`；原实现直接 `item["value"] in _metric_values(...)`。端口 `num_eq`/`dec_eq_float`/`frac_eq_*` 实测（`probe_num.py`：150 个定向检查，70 个差异）：

| 指标值 vs 工具返回值 | PY | RS | 说明 |
|---|---|---|---|
| `Decimal("100")` vs `100`（或 `10` vs `10`、`Decimal("1E+3")` vs `1000`、`Decimal("1E+30")` vs `10**30`） | True | **False** | `decimal_parts` 把 `100` 归约为 `("1",2)`，却拿整数未归约的 `"100"` 比；所有「带尾零/正指数 Decimal vs int」都错。实测 `metrics_traceable` PY True → RS False。 |
| `Decimal("Infinity")` vs `float("inf")`（`-Infinity` vs `-inf`） | True | **False** | `decimal_parts` 对 Inf 返回 `None` → `dec_eq_float` 直接 False。 |
| `Decimal("NaN")` vs `Decimal("NaN")`（不同对象） | False | **True** | `decimal_parts` 两者均 `None`，`None == None`；且 `Decimal("Infinity")==Decimal("-Infinity")` 也判 True。 |
| `Decimal("sNaN")` 参与 `in` 比较 | 抛 `decimal.InvalidOperation` | 返回 True/正常结果 | 原实现异常外泄；端口吞成结果。 |
| `Decimal("0")` vs `Fraction(0,1)`、`Decimal("1")` vs `Fraction(2**100,2**100)`、`Decimal("1.5")` vs `Fraction(3,2)` | True | **False** | `(Dec, Frac)` 分支既不转 Fraction 也不转 float，直接 False。 |
| `Fraction(2**100,2**100)` vs `1`、`Fraction(10**40,2*10**40)` vs `0.5` | True | **False** | `frac_eq_int`/`frac_eq_float` 用 `i128` 解析分子分母，超范围即错误返回 False。 |
| 同一 NaN 对象（`nan in [nan]` 身份短路）、同一自定义对象（`Obj in [Obj]`） | True | **False** | 原实现 `in` 先用 identity；端口 `py_eq` 对 `Float NaN` 恒 False、对 `Other` 恒 False。 |
| 两个相等自定义对象（`__eq__` 为真） | True | **False** | 两端都变 `P::Other(name)`，`py_eq` 无 `Other` 比较。 |

上表除 NaN 身份外，均为进程内传入 Python 数值类型；JSON 路径不可能出现 Decimal/Fraction/自定义对象。若只 wire app 主链路，这些是 API 限制（P2）；若把 `trajectory` 作为 shadow/drop-in 给任意调用方，是明确的语义错误（P1）。

### N5（P1，进程内 API）numpy 标量：`np.uint64` 溢出成 0；`np.float32` 精度丢失

- **`np.uint64` > `i64::MAX`**：`pyconv.rs` 发 `{"$npint": [text, name]}`，`port.rs::from_value` 用 `text.parse::<i64>().unwrap_or(0)` → 静默变 0。实测：
  - fill `quantity=np.uint64(2**63)`（或 `2**64-1`）：PY 有效成交 → `closed_trade_episode / structurally_complete=True`；RS 当成无效 fill → `incomplete_episode / False`，多出 3 条缺口。
  - `portfolio.positions["510300"]=np.uint64(2**63)` + `buy`：PY `ValueError: action: an existing position requires a management action`；RS **成功返回**（当成 0 持仓）。`weight` 的 `increase/reduce` 同理（PY 抛错/RS 接受或反之）。
  - 指标值 `np.uint64(2**63)` vs `2**63`：PY 绑定 True；RS `NpInt(0)` → 判 False；反过来 vs `0` 判 True。
- **`np.float32` 精度**：`pyconv.rs` 对非 PyFloat 的 numpy 浮点用 `obj.str()` 编码：`str(np.float32(0.2)) == "0.2"`，而 `float(np.float32(0.2)) == 0.20000000298023224`。
  - `actual_weights["510300"]=np.float32(.2)` + `hold target_weight=.2`：PY `abs(0.2 - 0.20000000298) > 1e-9` → `ValueError: target_weight: hold/wait cannot change exposure`；RS 取 0.2 → **成功返回**。
  - 指标 `np.float32(0.2)` vs `np.float64(0.2)`：PY False；RS True（误绑定）。
  - `np.float32(.5)` 这类可精确表示的值正常；`np.float64` 走 `$floatsub`（Rust `{:?}` 最短往返）值精确。
- **实测无差异的 numpy 项**：`np.int8/int64` 范围内、`np.float64`（含 NaN/Inf/负零）、`np.str_`、`np.int64` 作为 `target_weight`（应拒，两侧同拒）、`np.float64` 指标相等。

### N6（P1/P2，进程内 API）自定义对象 / `UserDict` / dataclass 被折叠为 `P::Other(name)`，真值与相等静默错

`pyconv::from_py` 把任意带 `__dict__` 的对象编码为 `{"$object": "<类名>", "attrs": {...}}`；`port.rs::from_value` 把 `$object`+`attrs` 直接变成 `P::Other(name)`（丢弃 attrs）。后果：
- **真值**：`truthy(Other)` 恒 True，而 Python 用 `bool(obj)`。实测 `episode["result"]=Empty()`（`__bool__` 返回 False）：PY `outcome_recorded=False`、`structurally_complete=False`、有缺口 `缺少程序记录的结果。`；RS `outcome_recorded=True`、`structurally_complete=True`、无缺口。`FalsyByLen()`（`__len__=0`）、`UserDict()` 同样翻转；`call_id=Empty()`、`generation.run_id=Empty()`、`program_result.counterfactuals=Empty()`、`review.summary=Empty()` 同。
- **相等/成员**：`Other` 与任何值（含同对象/同 `Other`）`py_eq` 为 False。`symbol = Obj(); symbols=[Obj()]` 同实例或相等实例：PY 接受，RS 报 `decision: unknown action or symbol`；指标值同对象/相等对象同上（见 N4 末两行）。
- **返回值/渲染**：`episode_id=DC(0)`：PY 返回 `DC(x=1)` 对象，RS 返回字符串 `"<DC>"`；`render` 首部 PY `Episode：DC(x=1)`，RS `Episode：<DC>`。`episode_id=UserDict({"a":1})`、`OrderedDict`、`Counter`、`Empty`、`Truthy` 同样变为 `<类名>`/`<object>`。
- **循环结构**：`from_py` 用 `$cycle` 标记重入；`from_value` 把 `$cycle` 变 `Other("object")`。实测：`opportunity` 自引用时 `render` PY `ValueError: Circular reference detected`，RS `TypeError: Object of type object is not JSON serializable`（类变）；`episode_id` 为自引用 list 时 PY 原样返回循环 list，RS 返回 `["<object>"]`；`symbols` 为自引用 list 时 PY `TypeError: unhashable type: 'list'`，RS 正常返回结果。
- 若最终契约是 JSON-only，可把这归为“非 JSON 输入未支持”；但当前端口不是报错而是**静默给出不同结果**，不适合作为 transparent drop-in。

### N7（P2，进程内 API）若干原实现可接受的类型在绑定层被直接拒绝

`from_py` 对下列类型没有分支，最终落到 `Err(type_error(obj))`，端口抛 `TypeError: unsupported argument type X`，而原实现可正常真值/相等/`float()`/集合迭代：
- `np.bool_(False/True)` → 报 `unsupported argument type bool`（numpy 2 的类名是 `bool`，文案也误导）：`episode["result"]=np.bool_(False)` PY `outcome_recorded=False/complete=False`（带缺口），RS 整调用报错。
- `enum.Enum` 成员（非 `IntEnum`）→ `unsupported argument type EnumType`：`result=E.A` PY `outcome_recorded=True/complete=True`，RS 报错；`evidence_ids=E.A` PY `TypeError: 'E' object is not iterable`，RS `unsupported argument type EnumType`。
- `complex`（30 次）、`datetime.time`（9）、`datetime.timedelta`（22）、`uuid.UUID`（9）作 `result`/`call_id`/`run_id`/`review.counterfactuals`/`portfolio` 数量/权重/观测值等：PY 有明确真值/`float()` 行为（如 `complex(0)` 假、`timedelta(0)` 假、`time(8,0)` 真；`_position` 对 `complex` 的 `float()` 抛错会被 `except (TypeError, ValueError)` 吞掉并返回 `(None,None)`），RS 在 pyconv 阶段就抛错，导致 `assess_episode`/`validate_decision` 整体异常或错误类型不同。
- `collections.UserDict` 属于 `$object`+attrs（单测中 `trajectory=UserDict(...)` 两侧都按非 dict 拒绝，结果一致；但作为 `result`/`episode_id`/`portfolio` 会落入 N6 的折叠）。

### N8（P2，进程内 API）字节/子类/容器类型的类型保留与错误文案

- `bytearray`、`memoryview`、`bytes` 子类（`MyBytes`）都被 `extract_bytes` 编成 `$bytes`，输出端方向变 `bytes`：
  - `render_episode({"steps":[],"opportunity":{"x":bytearray(b"x")}})`：PY `TypeError: Object of type bytearray is not JSON serializable`；RS `… bytes is not JSON serializable`。`memoryview`/`MyBytes` 同（PY 分别报 `memoryview`/`MyBytes`，RS 均 `bytes`）。
  - `episode_id=bytearray()`：PY 返回 `bytearray(b'')`，RS 返回 `b''`（`bytes`）；`episode_id=bytearray(b'x')` 同；`memoryview` 同。
  - `symbols=[(bytearray(b'a'),)]`（tuple 包 bytearray）：PY `symbols.add` 抛 `TypeError: unhashable type: 'bytearray'`；RS `unhashable()` 只查 `Bytes` 类型为可哈希，**接受**并继续返回结果。`unhashable` 也未覆盖 `bytearray`、`memoryview` 等 Python 不可哈希类型。
- `str`/`int`/`float` 子类输出丢失具体类型：`episode_id=MyStr("x")`/`MyInt(2)`/`MyFloat(1.5)`/`IE.ONE`：PY 保留子类实例（类型不同、`IntEnum` 的 `str()`/`repr()` 也不同），RS 返回普通 `str`/`int`/`float`；`validate_decision` 的 `symbol`/`alternatives[].action` 同理（`IntEnum` 参与 `in` 时值相同，但返回对象不同）。
- `OrderedDict`/`Counter`/`defaultdict`/`dict` 子类：`episode_id` 或未改写的决策字段在 PY 保留原类型（`OrderedDict`/`Counter` 的 `snap` 类型不同），RS 一律普通 `dict`（键序保留）。
- `str.join` 对含 `IntEnum` 的 set/dict：`render_episode` 的 `evidence_ids={IE.ONE: "a"}` / `{IE.ONE, SRC}` / `{IE.ONE}`：PY `TypeError: sequence item 0: expected str instance, IE found`；RS `… int found`（`short_type` 对 `IntSub` 返回 `int`）。`MyStr`/`MyFloat` 同类场景也应检查（未逐条跑）。
- `evidence_ids` 允许集合中的不可哈希元素：`validate_decision(..., evidence_ids={b"x", bytearray(b"y")})` 在 Python 集合构造阶段即 `TypeError: unhashable type: 'bytearray'`；RS 因 `$bytes` 编解码把 `bytearray` 变成可哈希 `Bytes`，不报错（实测该探针出现 harness/差异，属同一类）。

### N9（P2）深嵌套：端口 Rust 栈溢出导致进程崩溃（Python 原实现正常返回或 RecursionError）

在独立子进程中测试（`probe_deep.py`）：
- `assess_episode`，把 `steps[0].tools[0].result={"deep": 嵌套 list 深度 d, "sources": …, "metrics": …}`：
  - d=1000：PY 正常返回、RS 正常返回（结果一致）；
  - d=3000 / 10000 / 30000：PY 正常返回（`_contains`/`_metric_values` 在 `depth>15` 截断，从不深递归）；**RS 进程以退出码 `-1073741571`（`0xC00000FD`，STATUS_STACK_OVERFLOW）崩溃**（无 Python 异常）。
- `render_episode`（`opportunity={"x": 深度 d 的 list}`）：d=1000 时 PY 抛 `RecursionError: maximum recursion depth exceeded`，RS 正常返回（继续递归 JSON 输出）；d=3000+ RS 栈溢出崩溃。
- `validate_decision`（`uncertainties=[深度 d 的嵌套 dict]`）：d=1000 时 PY `RecursionError`，RS `ValueError: uncertainties: expected nonempty text up to 1000 characters`；d=3000+ RS 崩溃。
- 原因：`pyconv::from_py`、`from_value`、`json_write`、`Value` 的递归没有深度上限；Python 侧 `_contains`/`_metric_values` 有 15 层截断、`json.dumps` 受递归上限保护。JSON 主链路会在 `json.loads`/`episode._load` 处先受 Python 递归限制（约 1000 层），但进程内调用或任何绕过 `json.loads` 的工具参数可触发。`serde_json` 的 `unbounded_depth` 特性也在 Cargo.toml 中启用了；建议在 `from_py`/`from_value`/`json_write` 加显式深度上限并返回 `RecursionError`/`TypeError`，或与用户约定输入深度上限。

### N10（P2）`_native` docstring / API 表象

- 手改 wrapper 的 `validate_decision.__doc__`、`assess_episode.__doc__`、`render_episode.__doc__` 均为 `None`；原模块有完整 docstring（`Validate a public decision…` 等）。
- 三个函数的 `inspect.signature` 已与原模块一致（wrapper 手改的直接收益；`refresh` 会回退为 `_native` 重导出，见 N2/N3）。
- 模块/函数 `__module__` 为 `trajectory` 而非 `qagent.trajectory`（绑定模块通例）；`__all__` 一致。

### 已核对且无差异的方向（非穷尽）

- 浮点 JSON 输出（180k+ 值）、`-0.0`、极值、tie-break 全部一致（见 §1 P1-2）。
- ISO 常规形态：`YYYY-MM-DD`、`YYYY-MM-DDTHH:MM[:SS[.ffffff]][Z|±HH[:MM[:SS[.ffffff]]]]`、空格/任意单字符分隔、紧凑日期/时间、周日期（含跨年 `W53`）、非 ASCII 分隔符、多冒号秒、尾随点偏移（拒绝）等均一致；差异只集中在 N1 的宽松/怪异形态。
- JSON 键：`str/int/bool/None/有限 float`、非 str 键的错误文案（`tuple/bytes/Decimal/Fraction/float 子类/IntEnum/np.int64` 等）逐项一致；嵌套 dict 键序；`allow_nan=False` 的 `nan/inf/-inf` 文案。
- `_texts` 空白集合、3000/3001 emoji 长度、`strip`、`-0.0` 真值、`Decimal/ Fraction/np.int/np.float64` 作为 `_number` 被拒的文案、`OverflowError` 传播、`set` 顺序（同进程内端口保留 pyconv 捕获的 Python 迭代顺序；见 §3 hash seed）、`range` 迭代、`str`/`bytes`/`dict`/`set`/`frozenset`/`tuple` 的 `join` 与 `contains`（除 N4/N8 所列类型名与 unhashable 例外）。
- `_when` 在 `as_of`、`tool.as_of`、`evidence.available_at/as_of/published_at`、`metric.as_of`、`fill.execution_date` 各字段上的差异一致（同一 `when()`）。
- 端口不修改调用方入参（`post` 检查 309 条全部通过）；`deepcopy` 语义保留。
- hash seed：309 条在 9 个 seed 下全部通过；但对**含混合类型集合的 `str.join` 错误下标**，PY 与 RS 在每个 seed 内一致、跨 seed 会变化（如 `evidence_ids={SRC,1,2.5,None,"z"}`：seed 0/1/2/3/5/42 → `item 0 … NoneType`，seed 4 → `item 1 … int`；`{SRC,1,"a","b","c"}`：seed 3 → `item 1 … int`，其余 → `item 0`）。若把这类输入录成 case，record 与 replay 的 seed 不同就会让**原实现和端口一起**对不上录制；当前 309 条不含这类用例。

---

## 3. 可信范围（本轮能证明什么、不能证明什么）

**能证明**：
1. 当前快照（`port.rs` `d76119c8…` + 手工 `pyconv.rs` + 手工 wrapper + 当前 `_native.pyd`）对 309 条录制用例（56 tests + 117 `review-inputs` + 136 generated）在 9 个 hash seed 下逐条等价，包括返回值类型/值、dict 顺序、异常类型/文案、输入后状态。
2. 第一轮列出的 P0/P1 复现（P0-1 的 4 类、P0-2…P0-9、P1-1…P1-4）在本次 300 条探针中全部修复。
3. 浮点 JSON repr 在 180k+ 输入上已与 Python 一致；NaN/Inf 文案一致。
4. 常规 JSON 形状输入（`episode_trajectory` 产生的 dict/list/str/int/float/bool/None，字符串集合，模型 `validate_decision` 参数）未发现新的静默差异；下列 **N1（ISO 宽松形态经 `available_at`）** 与 **N9（极深嵌套）** 是仅有的 app 路径可达差异；N1 已用真实 `_timestamp` + `episode_trajectory` 形态复现。
5. app 主链路输入面核实：`episode._load` 用 `json.loads`；`episode_trajectory`/`_account_view` 输出 float/int/str/JSON；`episode_runtime.dispatch_episode` 把模型 JSON `decision` + `str` 集合 + `_account_view` 账户传给 `validate_decision`；`episode_runner`/`cli.py` 把 `episode_trajectory`（经 `agent.clean` JSON round-trip）传给 `assess_episode`/`render_episode`。因此 N4–N8 的非 JSON 类型不在当前 app 调用面内；若将来有进程内调用方/作为 shadow 使用则在内。

**不能证明 / 未做**：
- 未重跑 `gate`、`diff`、`held-out`（未重新构建/编译/运行 clippy；只独立重放了 309 条并引用 `last-gate.json`）。`held-out` 107 条的具体输入未检查，只依据第一轮与本次对生成器/类型面的理解判断其不覆盖新分支。
- 未在 `refresh` 后的副本上重新 build+gate（只验证了 refresh 会回退文件；回退后 gate 是否仍 309/309 是由用例内容推断，非实测）。
- 未做端到端 app replay/wire 测试；未覆盖 `episode_runner`/`cli` 的真实库存数据，只做静态调用面核对。
- ISO 枚举不是 Python 全部文法的证明，只给出 16,830 个候选中的 620 个反例与分类；更多形态可能存在。
- 未测 `test_trajectory.py` 之外的项目测试调用；未测多线程/并发；未测超长字符串（>2MB）性能；未测 `pickle`/`copy` 异常对象（`lib.rs` 的 `printing` 逻辑未触发）。
- 非 JSON 类型的差异只覆盖了本次构造的代表值（Decimal/Fraction/np 若干 dtype/date/datetime/time/timedelta/UUID/range/bytes/bytearray/memoryview/frozenset/Enum/IntEnum/自定义对象/UserDict/OrderedDict/Counter/dataclass/循环/深嵌套）；不代表穷尽。

---

## 4. 是否建议 wire 为等价

**不建议现在把它标为“已验证等价”并直接 wire。** 分两层：

1. **若业务明确把调用面限定为 JSON-only（app 主链路）**：绝大部分 N4–N9 不会出现在主链路；但仍有：
   - **N1（P1）**：用户 source packet 里 Python 接受而端口拒绝的 `available_at` 会让 `time_isolated`/`gaps` 不同（已实测 `_timestamp` 放行、`_source_snapshot` 原样保存、`assess_episode` 翻转）。这是 JSON 路径、用户输入可达的真实差异。
   - **N9（P2 稳健性）**：JSON 解析的递归限制通常挡住 3000 层，但端口在 3000+ 层直接进程崩溃而非抛错，不是可接受的“等价失败模式”。
   - **N2/N3（工程风险）**：手工增强在生成文件里，`refresh` 会静默回退且 gate 不覆盖；没有回归 case 保护。
   因此即便 JSON-only，也建议**先修/处理 N1 与 N2，再补 case**；若用户明确接受把 N1 作为 known-diff（需用户同意并写入 `known-diffs.jsonl`，不能由我或实现方自行放宽），并接受“非 JSON 类型不在契约内”，才可考虑 wire，且 MAP/契约要写明 **partial（JSON-only + 已知 ISO 差异 + 非 JSON 类型不支持）**，不能宣称等价。
2. **若期望 `trajectory` 作为透明 shadow/drop-in 支持任意 Python 调用方**：**不建议 wire**。N4（Decimal/Fraction 等值错误、NaN 语义）、N5（np.uint64/np.float32）、N6（自定义对象真值/相等/输出折叠）、N7（绑定拒绝 np.bool_/Enum/complex/time/timedelta/UUID）、N8（bytearray/memoryview/子类类型与文案）、N9（栈溢出）都是明确的语义/失败模式差异。

**建议处理顺序**：① 保护手工改动（N2）并决定非 JSON 契约；② 处理/接受 N1 并补 case；③ 修 N5（uint64/float32）与 N4（Decimal 归一化）——若保留新类型能力；④ 处理 N6/N7/N8 的静默错/绑定拒绝（或明确在绑定层以 `TypeError` 快速失败并写入契约）；⑤ 给深度/循环加保护（N9）；⑥ 补回归 case/测试；⑦ 再 wire。

---

## 5. 必须告知用户的风险（按优先级）

1. **`refresh` 会静默清掉本轮修复**（N2）：任何签名变更/`refresh` 后 pyconv 回到 `8a5e647`、wrapper 回到直接重导出；gate 仍可能 309/309。需要用户知道并决定如何保留手工改动（改上游/挪文件/加 refresh 后校验）。
2. **ISO 时间仍不等价且 app 路径可达**（N1）：`available_at` 经 source packet 进入；会给不同 `time_isolated`/`gaps`。若用户接受，需明确写 known-diff 并补 case；否则要修或换实现方式（调用 Python `fromisoformat` 等）。
3. **非 JSON 类型只在进程内出现，但端口会静默给出错误结果**（N4/N5/N6 的 Decimal/np/自定义对象/循环）：如果任何调用方（含未来 shadow、测试工具、插件）传 `Decimal/np/自定义对象`，`metrics_traceable`、`position`、`outcome_recorded`、`complete`、`episode_id` 都可能与 Python 不同；不是报错而是“成功返回错值”。
4. **绑定层直接拒绝的类型**（N7：`np.bool_`、`Enum`、`complex`、`time`、`timedelta`、`UUID`）：原实现能处理，端口会抛 `TypeError: unsupported argument type …`。
5. **深嵌套导致进程崩溃**（N9）：3000 层即可使 Rust 栈溢出（`0xC00000FD`），不是 Python 异常。
6. **录制/输入无法表达新类型**（N3）：用现有 `record --inputs` 机制**补不了** `Decimal/Fraction/date/range/frozenset/np/子类` 的 case；需要改录制工具或用 `--from-tests` 的专用测试（这会影响仓库测试文件），否则这些修复永远处于零回归覆盖。
7. **hash seed 与集合顺序**：现有 309 条稳定；但若新增含混合类型集合的 `join`/错误下标 case，录制会跨 seed 不稳定（原实现与端口同进程一致，但对不上固定录制），需固定 `PYTHONHASHSEED` 或避免这类 case。
8. **docstring 丢失**（N10）：`__doc__` 为 `None`（低风险但属于 API 表面对比项）。

---

## 6. 建议补充的 case / 代码修改

> 说明：`cases.jsonl`/`review-inputs.jsonl` 按本轮约束未改动；以下为建议。当前 `--inputs` 无法表达非 JSON 类型（N3）；`C1`–`C4` 可直接加入 `review-inputs.jsonl`；`C5` 起需要 `--from-tests` 专用 pytest 文件（用真实对象构造调用）或扩展 `driver.dec`/`--inputs` marker（上游改动）或保留进程内差分脚本作为回归门禁。

**建议新增 case（最小可运行输入）**：
- **C1（ISO，JSON 可录）**：`assess_episode` 的 `episode()` 首步 `evidence[0].available_at` 设为 `"2024-09-23T00:00:000Z"`（另加 `"2024-09-23T00:00:00 Z"`、`"2024-09-23T00:00:00.123456789xZ"`）；期望：PY `time_isolated=True, gaps=[]`。
- **C2（ISO，反方向）**：`assess_episode` 的 `steps[0].as_of="2020-W53-5123:59:59+08:00"`（或 `"2024-W39-1108:00:00Z"`；注意 `2024-W39-1108:00:00Z` 与星期前缀歧义，Python `None`）；期望 PY `None` 语义与端口有效值不同。同样 `steps[0].as_of="2024-W39-11080000Z"`（PY 解析为 11:08:00，端口为 08:00:00）。
- **C3（ISO，宽松形态）**：`assess_episode` 单步 `as_of="2024-09-23T08:00:000Z"`、`"2024-09-23T0800000Z"`、`"2024-09-23T08:00:00.123456789tZ"`、`"2024-09-23T08000Z"`、`"2024-09-23W08:00:000Z"`（`W` 作分隔符）等。
- **C4（需真实 Python 对象；`--inputs` 不可录）**：见 C5。
- **C5（需真实 Python 对象）**：
  - Decimal/Fraction：`assess_episode` 指标 `Decimal("100")` vs 工具 `100`、`Decimal("1E+3")` vs `1000`、`Decimal("Infinity")` vs `float("inf")`、`Decimal("NaN")` vs 另一个 `Decimal("NaN")`、`Decimal("0")` vs `Fraction(0)`、`Fraction(2**100,2**100)` vs `1`，`Decimal("sNaN")` 相等；
  - numpy：fill `quantity=np.uint64(2**63)` / `np.uint64(2**64-1)`；`portfolio.positions={SO: np.uint64(2**63)}` + `buy`；`actual_weights={SO: np.float32(0.2)}` + `hold target_weight=0.2`；指标 `np.float32(0.2)` vs `np.float64(0.2)`；`result=np.bool_(False)`；`evidence_ids=E.A`；
  - 自定义对象：`result=Empty()`（`__bool__` False）、`result=FalsyByLen()`、`result=UserDict()`、`episode_id=DC(0)`、`symbols=[Obj()]` 同/等对象、`metric value` 同 `nan` 对象/同 `Obj` 对象；
  - 容器/类型：`episode_id=bytearray(b"x")`、`opportunity={"x":bytearray(b"x")}`、`evidence_ids={IE.ONE:"a"}`、`symbols=[(bytearray(b"a"),)]`、`opportunity`/`episode_id` 循环、`symbols` 循环 list、`episode_id=OrderedDict(...)`；
  - 深嵌套：`assess_episode` 的 `tools[0].result.deep` 深度 3000 的 list（注意子进程运行，避免拖垮测试）；
  - wrapper 绑定：缺 `metric_refs`、多传 `extra=1`、`validate_decision(decision, [SO], …)`、`assess_episode(ep, None, 3)`、未知关键字（当前与 Python 文案一致，refresh 回退后会退化）。
- **C6（回归守卫）**：一个 `refresh` 后校验（在副本上 refresh 并 diff `pyconv.rs`/`__init__.py` 哈希，或跑 C5 断言），防止 N2 复发。

**建议代码修改（由实现方/用户决定，我未改）**：
1. **N2**：把 `pyconv.rs` 的 Python 值编解码替换（子类/Decimal/Fraction/date/numpy/frozenset）与 wrapper 签名修复放到非生成文件（例如独立模块被 lib.rs 引用，或给 rust-anything 增加 codec 扩展点），或固定 refresh 补丁流程 + 自动校验；不要把 134 行修复只留在会被 refresh 覆盖的文件里。
2. **N1**：优先考虑在 Rust 的 `when()`/`_timestamp` 对等位置调用 `datetime.fromisoformat`（通过 PyO3，保持完全一致），或按 CPython 3.12 实际语法重写 `parse_iso`（注意其「时区前单字符/秒后多位/紧凑时间/≥6 位小数后杂质/`YYYY-Www-` 后直接时间/紧凑周日期无分隔符」规则）；若用户接受差异，则把 C1–C3 写成 known-diff 并记录原因（不要放宽 gate）。
3. **N5**：`pyconv`/`from_value` 的 `$npint` 改用文本/`i128`（或直接 `$floatsub` 式精确编码，避免 `unwrap_or(0)`）；`$npfloat` 用 `float(obj)` 的精确 f64（或 hex/bits）而非 `obj.str()`；`np.int64` 超范围同理。
4. **N4**：`num_eq` 对 `(Dec, Int/Big)` 先规范化整数（复用 `decimal_parts` 归一化/补零逻辑），`Dec` vs `Fraction` 交叉比较，`Dec` 的 NaN/Inf/sNaN 按 `decimal` 语义（含 `InvalidOperation` 外泄）；`frac_eq_*` 对超 `i128` 的大分子/分母用 BigInt/字符串比较或返回与 Python 一致的 false/true（注意别用“可表示范围外即 false”掩盖真实相等）。
5. **N6/N7/N8**：若契约是 JSON-only，在绑定层或契约文档中明确“非 JSON 类型不支持”，并考虑对 `$object`+attrs、循环、bytearray 等**显式报错**而不是静默变 `Other("<name>")`/`bytes`；若要做透明 drop-in，需要为自定义对象/Enum/UUID/time/complex/np.bool_/bytearray 增加保真表示与 `bool`/`==` 语义（成本高，需用户确认是否值得）。
6. **N9**：在 `from_py`、`from_value`、`json_write`、`to_value` 加深度计数上限（如按 Python 递归上限或用户约定值），超限抛 `RecursionError`/`TypeError`，避免 Rust 栈溢出；`serde_json` 的 `unbounded_depth` 不必启用。
7. **N10**：wrapper `def` 里补 `__doc__`（或 `call.__doc__ = fn.__doc__`），使 `inspect`/help 与原模块一致。
8. **不改 gate 宽松度**：以上新增 case 是加严；known-diff 只能由用户决定。`last-gate.json` 当前无 tolerance/known-diffs/dropped；保持如此。

---

## 7. 附录：复现方式与探针索引

运行环境：`$root='E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022'`，`$env:PYTHONPATH="$root\src;$root\rust\trajectory\python"`，`& "$root\.venv\Scripts\python.exe"`。
临时目录：`C:\Users\29185\AppData\Local\Temp\traj-review2\`（全部脚本与 `.out`/`.log` 保留，未进仓库；`refresh-test\` 是 refresh 验证副本）。

| 文件 | 作用 | 结果摘要 |
|---|---|---|
| `common.py` | 导入 P/R、构造 `decision/episode`、类型感知 `snap`/`call`/`compare` | — |
| `replay_cases.py` | 独立重放 `cases.jsonl`（P、R、录制期望、post） | 309/309；9 个 seed 均 309/309 |
| `probe_regress.py` | 第一轮 P0/P1 回归 + 绑定错误 + API 表象 | 300 项，3 差异（np.uint64 ×2、np.float32 ×1）+ docstring None |
| `iso_fuzz.py` / `iso_fuzz.out` | 16,830 ISO 候选差分（手写边缘+系统枚举+周日期+变异+随机） | 620 差异（619 R None / 1 R>PY） |
| `probe_iso_more.py` / `.out` | 1,427 个日期/周日期/时间/时区定向组合 | 268 差异（212 R None、48 R>PY、8 R<PY） |
| `probe_float.py` / `.out` | 120k 随机 bit + 40k 十进制 + 20k tie + 已知 + dict key + step_id | 0 差异 |
| `probe_types.py` / `.out` | 3,090 项类型/真值/相等/位置/JSON/绑定矩阵 | 304 差异（191 绑定拒绝、83 双方成功但不同、其余错误类别/文案/方向） |
| `probe_num.py` / `.out` | 150 项定向数值相等（Decimal/Fraction/np/NaN/Obj，含去别名构造） | 70 差异（见 N4/N5/N6） |
| `probe_deep.py` | 循环结构、深嵌套（子进程）、NaN/Inf 校验 | 见 N6/N9；NaN/Inf 一致 |
| `probe_seed.py` | 混合集合 `join` 跨 seed（0,1,2,3,4,5,42） | 同进程 P==R；错误下标跨 seed 变（N3 末） |

关键哈希/命令可复现：
- `Get-FileHash rust\trajectory\src\port.rs` → `D76119C8…`；`diff-history.jsonl` 末行 `passed:309,total:309` 同哈希。
- `rust-anything refresh <副本>`（仅在 `%TEMP%\traj-review2\refresh-test`）→ 输出 `Regenerated src/lib.rs, python/trajectory/__init__.py, src/js.rs, src/pyconv.rs, src/pynum.rs, Cargo.toml …`；副本 `pyconv.rs` 与当前 `git diff --no-index` = 5 insertions / 134 deletions。
- 应用路径 ISO 可达性：`qagent.episode._timestamp("2024-09-23T08:00:000Z")` 成功；`episode()` 首步 `available_at="2024-09-23T00:00:000Z"` 时 `assess_episode` 的 `time_isolated`/`gaps` 如上。

（状态：309 条录制用例 309/309 独立复现；P0/P1 回归 300 项 3 差异；ISO 16,830 候选 620 差异 + 定向 1,427 候选 268 差异；浮点 180k+ 0 差异；类型 3,090 项 304 差异；数值定向 150 项 70 差异；深嵌套 3,000 层触发 Rust 栈溢出；refresh 副本回退 2 个手工文件。）
