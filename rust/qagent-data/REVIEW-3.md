# `rust/qagent-data` 第三轮独立复审报告

复审日期：2026-12-22。范围：`REVIEW-2.md` 之后新增/修改的 `rust/qagent-data`（对照 `REVIEW-2.md`、`REVIEW-2-FIXES.md`、`PORT-NOTES.md`、当前 `src/`、`tests/differential.py`、`tests/golden/expected.jsonl`、`tests/calendar_fuzz.py`、`tests/data_test.rs`、`http_adapter_test.rs`）与原 Python `data.py`/`paper_data.py` + 真实 AKShare 1.18.96（`.venv`，pandas 2.3.3、numpy 2.2.6、Python 3.12.10）。

方式：只读源码 + 离线实测。未改源码、tests、fixtures、golden、`MAP.md` 或原 Python；未 commit/push；仓库内仅新增本文件。Rust 侧用仓库外 harness（`%TEMP%\qdata-review2\harness`，本轮已按最新 crate 重新编译，只读调用公共 API），Python 侧只 mock 网络/`_now`。下文「实测」= 两侧都跑过；「代码推断」= 只读代码。

## 0. 结论

**仍不建议把 `rust/qagent-data` 无条件设为唯一生产默认；但相对 `REVIEW-2` 已明显收敛。** 本轮验证通过：`cargo test` **55 passed**、`differential.py` **113/113**（`store_hash_checked: 3`）、`calendar_fuzz.py` 721 payload **0/0/0**；我复用上一轮独立 228-case 差分重跑，差异从 **78 → 25**（其中多数是 `REVIEW-2-FIXES` 已列的残余/known-diff），GBK 24,201 穷举仍 0 差异；新增的 Series 推断 5 个差分、月名/2 位年、`get_calendar_index` 三个 D15 差分均通过。

但本轮发现 **3 个需要先修的问题**，其中 2 个是第三轮改动引入/未收口的回归：

1. **整型投影按列而不是按 numpy 公共 dtype（P0 回归）**：`HistoryFrame.integer_columns` 现在对「OHLC 小数 + Volume 整数」的**正常混合 K 线**输出 `[1.0,1.2,0.9,1.1,100]`，而 Python `frame.to_numpy().tolist()` 全列提升为 float64 → `[1.0,1.2,0.9,1.1,100.0]`。这不只影响 `get_history` 直接 JSON：**混型历史进 `get_etf_allocation` 的 `_snapshot`/`snapshot_id` 已实测与 Python 不同**（`f685720c…` vs `94213eee…`）。现有 `alloc_integer_history` 只覆盖「全 5 列 int」与全 float，漏了最常见的混合形状。修法：`integer_columns` 应为「5 列全为 int 才 int，否则 5 列全 float」（snapshot 与 `to_pyjson` 统一），或按 Python `to_numpy()` 公共 dtype 规则推导。
2. **`pandas_json_float` 启发式仍不闭合**：独立随机 11/12 位小数 + 边界 465 个值对拍 8 个不同（约 1.7%），全部是 `...x5` 平局；且上一轮已测的 `1.23456789015`（Python `1.2345678901`）本轮回归为 `1.2345678902`（`pandas_float_edges`、`rs_numeric_str_edge`）。`0.12345678915 → …92` 与 `1.23456789015 → …91` 同时存在，说明「保留位奇数→进位」的规则不能覆盖 pandas ujson 的真实行为。
3. **`pandas_numeric_column` 误接受 Unicode Nd（回归）**：`pd.to_numeric(["１２"], errors="coerce")` → NaN（null），Rust 现输出 `12.0`；`"١٢"`、`"१२"`、`"１２.５"`、`"١٢.٥"` 同理（`pandas_column` 实测；`pandas_column_str_edge` 中 `"１２"` 由上一轮的 null 变为 `12.0`）。research raw 的 `count`/`predict*` 为全角/其它 Nd 数字字符串时会由 Python `null` 变为数值。

另有：我的独立（不同种子）日历 malformed 集合 721 个中仍有 **1 个**状态不同（含 `"` 的 payload：JS 返回 `undefined` → `WrongReturnTypeException`，Rust 返回 `1992-05-04,2081-02-17`；经 AKShare 包装把 `"` 剥掉后 Python 为 `OutOfBoundsDatetime`、Rust 仍 OK）。仓库自带 721 集 0/0/0 可信，但字母表不含 `"`/`\`，独立集仍能找出边界。

建议：修 §2.1–§2.3 并补 case（约半天内可完成）→ 重新跑差分/测试/独立 fuzz → 对既有 known-diff（非 2xx、字节上限、D15 strict、网络头/TLS/live 未验证）逐项确认后再接线；当前可先接 shadow/回退，不建议无条件默认。

## 1. 基线（实测）

| 检查 | 结果 |
|---|---|
| `cargo test --manifest-path rust\qagent-data\Cargo.toml --offline` | **55 passed**：lib 12、`data_test` 21、`golden` 1、`http_adapter_test` 16、`transport_test` 5；0 failed/ignored |
| `tests\differential.py`（离线） | `cases: 113; ok: 113; mismatches: 0; errors: 38`；`store_hash_checked: 3; golden_lines: 113` |
| `tests\calendar_fuzz.py`（721 同构变异） | `python_ok: 448; status_mismatch: 0; date_mismatch: 0; detail_mismatch_only: 0` |
| 上一轮独立 228-case 差分重跑（`%TEMP%\qdata-review2\runner.py`） | 228/228 有输出；**25** 个文本差异（上一轮 78）：含 6 个本轮新回归/残余（见 §2）与 19 个旧残余/known-diff |
| 上一轮独立 GBK 穷举（24,201 输入）重跑 | `both_ok=21919; py_rej_rs_acc=0; py_acc_rs_rej=0; cp_mismatch=0` |
| 独立日历 fuzz（我的种子/变体，不同于仓库 `calendar_fuzz.py`） | 721 payload：0 个日期列表差异，**1 个状态差异**（§2.4） |

## 2. 第三轮修复核验与新差异

### 2.1 ❌ P0 回归：`integer_columns` 逐列输出 vs Python `to_numpy()` 公共 dtype

- 输入 A（AK 历史/腾讯 hfq 与 `parse_history` 通用）：单行 `日期=2024-01-02, 开盘="1.0", 最高="1.2", 最低="0.9", 收盘="1.1", 成交量="100"`（正常 K 线：OHLC 小数、Volume 整数）。
  - Python `get_history`/`parse_history`：`pd.to_numeric` 后 开盘..收盘 float64、成交量 int64；`frame.to_numpy().tolist()` 公共 dtype=float64 → `[[1.0,1.2,0.9,1.1,100.0]]`。
  - Rust：`integer_columns = [false,false,false,false,true]` → `[[1.0,1.2,0.9,1.1,100]]`（`hs_ok`、`hs_date_basic/datetime/int`，数据来自 `etf_kline()` 即 `"1.0",...,"100"`）。
- 输入 B（带空白的整数 token）：`开盘=" 12 "` → pandas `to_numeric` → Open int64，其它 float64，整帧 `to_numpy()` → float；Rust 输出 `[12,12.0,9.0,11.0,100]` vs Python `[12.0,12.0,9.0,11.0,100.0]`（`ph_num_pad12`、`hs_tok_pad12`）。
- 输入 C（端到端 allocation，实测）：10 只 ETF、61 个交易日，`开盘=v+0.25, 最高=v+1.5, 最低=v-1.25, 收盘=v+0.75`（float）、`成交量=1000+idx`（int），`now=2026-09-21 18:00+08`：
  - `snapshot_id`：Python `f685720c3b2c5a1039136ad39a562036968d200683d0d64df82cf73b4b2a6d56`；Rust `94213eee453b2413c46387eff5dd8faf399cdf943845fbf07962140c945c7e99`。
  - `_snapshot["prices"]` 首行：Python `[96.25,97.5,94.75,96.75,1040.0]`；Rust `[96.25,97.5,94.75,96.75,1040]`。其余字段/权重一致（`status=success`）。
- 归因：`HistoryFrame.integer_columns` 由各列独立推导，项目按期/列写 int；Python 的 `to_numpy()` 是**整帧公共 dtype**。`alloc_integer_history`（全 int）与浮点 e2e 都过，唯独最常见的混合形状漏测。
- 修法：`integer_columns` 在 `get_history`/`parse_history` 生成处改为「5 列全 int 且无 null 才全 int，否则全 false」；或 snapshot/`to_pyjson` 投影时按 `all(flags)` 决策。`HistoryFrame.rows()` 仍 f64 可保留，但 snapshot 不能再逐列。
- 建议 case：`history_mixed_int_volume`、`parse_history_mixed_int_volume`、`alloc_integer_history_mixed`（含 `screen` 复用同一 base）。

### 2.2 ❌ `pandas_json_float` 残余平局错误与回归

- 独立扫描：`[0.01,100]` 的 300 个随机 11 位小数 + 150 个 12 位小数 + 15 个边界值，共 465 值，对拍 pandas `to_json(double_precision=10)`：**8 个不同**，如
  - `86.18844394415` → Python `86.1884439441`，Rust `86.1884439442`；
  - `72.39060875415` → `…41` vs `…42`；`0.29563323675` → `0.2956332367` vs `0.2956332368`；`15.68062271455` → `…45` vs `…46`；
  - `1.23456789015` → Python `1.2345678901`，Rust `1.2345678902`（上一轮实现曾给 `…01`，属本轮回归；`pandas_float_edges` 末尾、`rs_numeric_str_edge` 的 `predictThisYearEps` 实测）。
- 对照：`0.12345678915` → Python `0.1234567892`，Rust 也是 `…92`（`pandas_float_edges` 索引 1 一致）；即同为保留位 1 的平局，`0.12345678915` 进位、`1.23456789015`/`86.18844394415` 不进位。当前「保留位奇数→进位」无法表达。
- 另：`0.12345678905`、`0.99999999995`、`1.99999999995`、`5.5e-10`、`1e-20/1e-300/5e-324`、`1.2345678901234568e16`、大整数、`-0.0` 这一轮均已与 Python 一致（`pandas_float_edges` 仅末位 `1.23456789015` 不同），改进有效；但平局规则仍是启发式。
- 建议：不要继续按样本打补丁；以 pandas 2.3.3 vendored ujson 的 double 格式化（或实测推导的精确规则：先 shortest 后按边界分支出精确/最短）重写；至少把「平局时进位/不进位」按完整尾数+量级判定。建议 case：`research_precision_ties_extended`（上述 8 值），并将 `pandas_json_float` 随机生成测试纳入 lib 单测。

### 2.3 ❌ `pandas_numeric_column` 误接受 Unicode Nd（回归）

- `pandas_column(["１２","١٢","१२","12"," 12 ","1_0","1e3","１２.５","١٢.٥"])`：
  - Python：`[null,null,null,12.0,12.0,null,1000.0,null,null]`（`pd.to_numeric` 对非 ASCII 数字 coerce 为 NaN）；
  - Rust：`[12.0,12.0,12.0,12.0,12.0,null,1000.0,12.5,12.5]`（`pandas_column_str_edge`：`"１２"` 由上一轮 null 变 12.0）。
- 原因：`parse_python_float_text` 为 `_number`/`float()` 正确加入 Unicode Nd 映射后，`pandas_numeric_column` 的字符串分类也走了它；但 pandas `to_numeric` 只认 ASCII 数字。`pandas_numeric_raise`/`coerce` 已显式拒绝（`pandas_raise_tokens`/`coerce_tokens` 旧 228 case 本轮未列差异），唯独 column 入口漏改。
- 影响：`get_research_reports` 的 `count`/`predict*` 列为 `"１２"`/Arabic-Indic 等字符串时，Python raw `null`、Rust 数值。修法：`pandas_numeric_column` 的字符串分支不要使用 Unicode 映射（仅 ASCII 数字/`.`/`e`/符号），或调用 `pandas_numeric_raise` 同款 ASCII 检查后 coerce。
- 建议 case：`research_numeric_unicode_digits` / `pandas_column_unicode_digits`。

### 2.4 ⚠️ 独立日历 malformed 集残余（1/721）

- 仓库 `calendar_fuzz.py` 721 集实测 0/0/0；我的独立集合（不同种子/变异；见 `%TEMP%\qdata-review2\extra_checks.py`、`round3.py`）721 个中 0 个日期列表差异、1 个状态差异：
  - payload `LC/j"CI9C/ZAAAAAAAAAAAAAAAEAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAACA`（含 `"`）直接喂 JS：`py_mini_racer` 对 `undefined` 抛 `WrongReturnTypeException`；Rust `decode_payload` 返回 `1992-05-04,2081-02-17`。
  - 经 AKShare 包装（`text.split("=")[1].split(";")[0].replace('"',"")` 会把 `"` 剥掉）：Python 实际解码另一串，`pd.to_datetime` 报 `OutOfBoundsDatetime`；Rust `decode_calendar_response` 得到 `1992-05-04,2081-02-17`（OK）。
- 仓库 fuzz 的 `ILLEGAL` 不含 `"`（也不含 `\`、控制字符/NUL 以外非 ASCII），且 batch 直接喂 payload、不走 wrapper 提取；合法/常见畸形已对齐，但含 `"`/引号字符的 payload 仍不等价。建议：把 `"`、`\`、`'\x00'` 加入 fuzz 字母表并在 wrapper 层（`decode_calendar_response`）再跑一轮；若 Rust 解码器在「JS 返回 undefined」时应映射为 `WrongReturnTypeException`/`OutOfBoundsDatetime` 而非返回日期，需要按 JS `t`/undefined 传播补齐（或文档列为 malformed known-diff）。实际新浪响应不含 `"`，风险低。

### 2.5 对第三轮其它修复的核验（通过）

- **Series 格式推断（5 个新差分）**：`parse_history_format_mismatch_slash_dash`（`2024/01/02` + `2024-1-3`）、`…month_order`（`Jan 2 2024` + `2 Jan 2024`）、`…extra_time`（date-only + ` 12:00:00`）、`…consistent_nonpadded`、`…leading_null` 均 113/113 通过，我复跑差分确认；报错文案（`time data "..." doesn't match format "%Y-%m-%d", at position 1.` / `unconverted data remains ...` + 建议块）逐字节一致。
- **月名 / 2 位年**：`parse_history_month_names`、`parse_history_short_years`、`parse_history_short_years_mdy`、`parse_history_bound_month_names` 通过；本轮独立 228 中 `ph_bound_month_name`（`Jan 2 2024`）已由 DateParseError 变为成功且一致；`ph_bound_short_date` 成功一致。
- **`parse_history` 灵活日期/边界**：`ph_bound_comma_frac`（`12:00:00,5`）、`ph_bound_basic_datetime`、`ph_bound_hour_only`、`ph_bound_end_hour_only/short`、`ph_date_slash/short`、`hfq_date_slash/short`、`hs_date_slash/short` 均由差异转为一致（`hs_date_*` 仅剩 §2.1 的 Volume int）。
- **`pandas_json_float` 大部分 REVIEW-2 边界**：见 §2.2；`1.5e-10/5e-11/1e-11/1e-20/5e-324/1e16/大整数/-0.0` 均一致。
- **`_time`/`_date`**：上一轮 `utils_time_forms`（`T08`/`T08Z`/`t`/`_`）本轮 228 重跑已不在差异列表（Python/Rust 一致）；`utils_date_forms` 一致。
- **D15 新 API**：`get_calendar_index()` + 差分 `calendar_nonmidnight`/`calendar_tzaware`/`calendar_int_dates` 通过；`get_calendar()` strict 行为仍按设计拒绝（`cal_rows_*` 在我的旧 runner 仍显示差异，因为 Python 侧走的是原 `data.get_calendar()` 而非 `get_calendar_index`；这是已声明的 strict/typed 边界，不是回归）。
- **整型 snapshot 方案 A**：全 int 的 `alloc_integer_history` 通过；但混合形状回归见 §2.1（修复点明确）。

### 2.6 旧残余/known-diff 状态（本轮重跑仍存在，均已在 `REVIEW-2-FIXES` 或 known-diff 列出）

- `q_vol_1e40`（volume 饱和）、`q_gbk_*`（直接 `parse_tencent_quotes` 的 CPython 错误文本）、`td_dict`（legacy `qfqday` 非 list）、`sn_timeout`（curl `Timeout` vs Rust `ReadTimeout`）、`nt_list_str/num/dict`（公告 `list` 形状 `ValueError` vs `TypeError`）、`hs_date_tz`（tz-aware 索引 `TypeError` vs `ValueError`）、`hs_status_404`（非 2xx 合法 JSON：Python 成功 vs Rust `HTTPError`）、`hs_connect_timeout`（`ConnectTimeout` vs `ReadTimeout`）、`cal_rows_*`（`get_calendar` strict 设计）。
- 未在 228 里、但已知保持：`stock_news` 非 ASCII keyword `UnicodeEncodeError` vs `ConnectionError`；AK 字节上限/非 2xx；`endTime`/`_`；`stock_news` 反爬头/br/zstd；无 live 探测；`parse_history` 额外 `fetched_at`；`HistoryFrame.rows()` f64。
- 新增/残余未测边界（代码推断，非本轮结论）：`get_calendar_index` 仍逐值解析，未套用 Series 格式推断（混合 `2024-01-02` + `2024/01/03` 的 `pd.to_datetime` 首元素推断/错误位置未对拍）；`pandas_series_timestamps` 未建模带时区/`%z`、full month name（`January 2 2024`）、`Sept` 等缩写、`dayfirst`、2 位年其它 dateutil 歧义、月名大小写/逗号/空白细节、pandas `UserWarning` 文本；`parse_bound` 仅标量、月名+时间/2 位年混合未穷举；`pandas_json_float` 极端尾数/量级未穷举；fuzz 字母表缺 `"`/`\`/控制字符。

## 3. 建议 case 与修复顺序

1. **修 §2.1（P0）**：`history_mixed_int_volume`（OHLC 小数 + Volume 整数）、`parse_history_mixed_int_volume`、`alloc_integer_history_mixed`（整型 all-int case 保留）。改动仅 `get_history`/`parse_history` 的 `integer_columns` 推导或 allocation 投影，`alloc_integer_history`/浮点 e2e 应保持逐字节不变。
2. **修 §2.2**：`research_precision_ties_extended`（`1.23456789015`、`86.18844394415`、`72.39060875415`、`0.29563323675`、`15.68062271455`、`0.12345678915` 等）；重写平局规则而非按样本补丁，并把随机扫描（300 个 11 位/150 个 12 位）作为单测。
3. **修 §2.3**：`pandas_column_unicode_digits`/`research_numeric_unicode_digits`；`pandas_numeric_column` 的字符串分支改 ASCII-only（Nd 映射只保留给 `parse_python_float_text`/`_number`）。
4. **calendar fuzz 补 `"`/`\`**：`calendar_fuzz.py` 的 `ILLEGAL` 增加 `"`、`\`、`\x00`，并对 `decode_calendar_response`（wrapper 提取）补测；按 §2.4 决定对齐 JS `undefined` 传播或列为 known-diff。
5. 补 `get_calendar_index` 的 Series 混合格式 case（首元素定格式/错误文本），以及 `pandas_series_timestamps` 的 full month name/时区/`dayfirst` 对拍；未对齐前在文档列出支持子集。
6. 旧 known-diff 维持逐项确认（非 2xx、上限、D15 strict、错误类型名、网络头/TLS/live）后再谈默认接入。

## 4. 复现材料（仓库外，离线）

- `C:\Users\29185\AppData\Local\Temp\qdata-review2\runner.py`：上一轮 228-case 生成/对拍（本轮重跑：78→25 差异；回归项见 §2）。
- `…\round3.py`：§2.1 混合 e2e allocation、§2.2 465 值 `pandas_json_float` 扫描、§2.3 `pandas_column` Unicode、§2.4 日历 payload 对拍。
- `…\extra_checks.py cal`：上一轮独立 721 日历变异集（本轮：0 日期差异、1 状态差异）；`… gbk`：24,201 穷举（0 差异）。
- `…\harness`（重新编译，仅公共 API；`CARGO_TARGET_DIR` 复用首轮 target）：`cases` / `gbkfile` / `calfile` / `rawget` / `sysget`。
- 全部离线；本轮未发任何真实外网请求（上一轮 `screen_e2e` 初版曾误发一次真实腾讯行情请求，已在 `REVIEW-2.md` §7 披露并改正；本轮未新增联网）。
