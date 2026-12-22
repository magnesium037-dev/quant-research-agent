# `rust/qagent-data` 第四轮独立复审报告

复审日期：2026-12-22。范围：`REVIEW-3.md` 后的修复（`REVIEW-3-FIXES.md`、`REVIEW-2-FIXES.md`、`PORT-NOTES.md`、当前 `src/`、`tests/`、`golden`、`calendar_fuzz.py`）对照原 Python `data.py`/`paper_data.py` + 真实 AKShare 1.18.96（`.venv`：Python 3.12.10、pandas 2.3.3、numpy 2.2.6、py_mini_racer）。

方式：只读源码 + 离线实测。未改源码、tests、fixtures、golden、`MAP.md` 或原 Python；未 commit/push；未联网；仓库内唯一新增为本文件。Rust 侧用仓库外 harness（`%TEMP%\qdata-review2\harness`，本轮按最新 crate 重编译，并新增 `get_calendar_index` 调用；只调公共 API），Python 侧只 mock 网络/`_now`。下文「实测」= 两侧都跑过；「代码推断」= 只读代码。

## 0. 结论

**REVIEW-3 的 4 个 P0 全部确认修复；剩余问题以盲区/残余为主，不再有正常数据路径上的回归。** 仍建议**先补/确认下列残余后再作为唯一生产默认**；若只接 shadow 或带 Python 回退，现在可以接；正常 `YYYY-MM-DD`/数值 2–4 位小数的真实形状已高度一致。

验证通过（实测）：
- `cargo test` **55 passed**（lib 12、data 21、golden 1、http 16、transport 5）；`differential.py` **119/119**（`store_hash_checked: 3`）；`calendar_fuzz.py` 721 集 **0/0/0**。
- 复用上一轮独立 228-case 差分重跑：**78 → 14 差异**，14 个全部是已登记 known-diff/strict 边界（`q_vol_1e40`、`q_gbk_*`、`td_dict`、`sn_timeout`、`nt_list_*`、`hs_date_tz`、`hs_status_404`、`hs_connect_timeout`、`cal_rows_*` 按 strict 设计）；上一轮的回归项（`hs_ok`、`ph_num_pad12`、`hs_date_basic/datetime/int`、`rs_numeric_str_edge`、`pandas_float_edges`、`pandas_column_str_edge`、`hs_tok_pad12`）全部消失。
- **混型端到端**：OHLC 小数 + Volume 整数的 10 ETF × 61 日，`get_etf_allocation` 与 `screen_etfs` 均与 Python 逐字节一致，`snapshot_id = f685720c3b2c5a1039136ad39a562036968d200683d0d64df82cf73b4b2a6d56`，prices 首行 `[…,1040.0]`；全 int 旧 case 保持 int。P0 §2.1 关闭。
- **日历**：上一轮独立 721 集现 **0/0/0**；另造 **1,391** 个扩展 payload（含 `"`、`\`、NUL、tab/换行、全前缀、长 run 至 200、随机 800），直接 `decode_payload` vs JS oracle：**status 0 / dates 0 / detail 0**。P0 §2.4 关闭（wrapper 层旧 721 也 0/0）。
- **`pandas_numeric_column` Unicode Nd**：`"１２"`、`"١٢"`、`"१२"`、`"１２.５"` 等与 pandas 一样 → null；`research_numeric_unicode_digits` 通过（旧 `pandas_column_str_edge` 不再差异）。P0 §2.3 关闭。

仍需关注（详见 §2）：
1. **Series 格式推断盲区**（`parse_history`/`get_history` 行日期）：全月名 `January 2, 2024`（含带时间/无逗号）、带点缩写 `Jan. 2 2024`、美式 4 位年斜杠 `02/01/2024`（Python `2024-02-01`）、RFC 2822 `Tue, 02 Jan 2024 00:00:00` **Python 成功 / Rust `DateParseError`**；`mixed_tz_naive` 与月名+时间混排的错误文案与 pandas 不同（`doesn't match` vs `unconverted data remains`）。
2. **`get_calendar_index` 边界（7/20 差异）**：逐值解析未套 Series 推断 → `["2024-01-02","2024/01/03"]`、`["2024-01-02T00:00:00+08:00","2024-01-03"]`、混合偏移（`+05:30`/`+08:00`）Python 报格式/`Tz-aware ... unless utc=True`，Rust 接受；`Jan 2 2024`/`January 2, 2024`/`24-01-02` Python 接受、Rust `DateParseError`；**纳秒级 ISO 时间** `2024-01-02T00:00:00.123456789Z` → Python `…123456789+00:00`，Rust `…123456+00:00`（`CalendarStamp`/`PyDateTime` 只到微秒）。
3. **`pandas_json_float` 随机平局残余**：4,090 值（2,500 随机 11 位 + 1,500 强平局 + 90 定向）差异 **27（0.66%）**；如 `2.15765265855` Py `…86` / Rust `…85`，`24.87265750185` Py `…18` / Rust `…19`，`0.12414154995` Py `0.12414155` / Rust `0.1241415499`。三族之外仍是 short-follow 启发式（`REVIEW-3-FIXES` 自述约 22/5000）。
4. **AK 空 dict-of-lists（新）**：`fastNewsList`/research 页 `data` 为「各列空数组」的 dict 时 Python 成功空结果（带 empty warning），Rust `KeyError`（§2.4）。

建议：若以「正常 provider 形状 + 已记录 known-diff」为界，可先接入（shadow/回退）；若要作为唯一默认，先处理 §2.1（至少全月名/4 位年斜杠/RFC 形态，或收窄文档并列出）与 §2.2 的纳秒/Seria 推断，再确认 §2.3/§2.4 为 known-diff 或修掉。

## 1. 基线（实测）

| 检查 | 结果 |
|---|---|
| `cargo test --manifest-path rust\qagent-data\Cargo.toml --offline` | **55 passed**（lib 12、data 21、golden 1、http 16、transport 5）；0 failed/ignored |
| `tests/differential.py` | `cases: 119; ok: 119; mismatches: 0; errors: 39`；`store_hash_checked: 3; golden_lines: 119` |
| `tests/calendar_fuzz.py` | `payloads: 721; python_ok: 447; status_mismatch: 0; date_mismatch: 0; detail_mismatch_only: 0` |
| 上一轮 228-case 重跑 | 14 差异（余下均为已列 known-diff/strict，不再含 P0 回归） |
| 上一轮独立 GBK 24,201 穷举 | 未重跑（crate GBK 代码本轮未变，上一轮 0 差异） |
| 独立日历扩展 | 1,391 payload（直接 payload）0/0/0；旧 721（wrapper）0/0/0 |
| 混型 e2e | `alloc`/`screen` 均与 Python 字节一致，`snapshot_id f685720c…` |

`REVIEW-3-FIXES.md` 所述「55 tests、119/119、fuzz 0/0/0、混型 snapshot `f685720c…`、新增 6 case」与实测一致；旧 113 case、旧 golden 行未被重录。

## 2. P0 复核与新差异

### 2.1 ✅ P0 §2.1 混型整型投影（已修）

- 规则 `all_integer = 5 列全 int（且无 null）` → `[all_integer;5]`，并在 `HistoryFrame::to_pyjson`/`allocation` 的 prices 投影再 `all(flags)`（`client.rs`/`paper_data.rs`/`allocation.rs` 已确认）。
- 实测：
  - `hs_ok`（`1.0,1.2,0.9,1.1,100`）→ `[1.0,1.2,0.9,1.1,100.0]`，不再差异；`ph_num_pad12`（开盘 `" 12 "` + 其它 float）→ `[12.0,12.0,9.0,11.0,100.0]`；`hs_tok_pad12`、`hs_date_basic/datetime/int` 均一致。
  - 全 int 历史（`history_integer_strings`、`alloc_integer_history`）仍输出 JSON int，未回归。
  - 混型 e2e：`alloc_mixed`、`screen_mixed` 的 `_snapshot`/`prices`/`snapshot_id`（`f685720c…`）/`data`/warnings 与 Python 逐字节一致，`screen_etfs` 的报价合并与 `partial_success` 路径一致。
- 仍保留（非本轮）：`HistoryFrame::rows()` 仍 f64（仅供计算/测试，snapshot 不经它，已核实）；`screen_etfs` 自定义 `MarketData` 自行构造 `DailyFrame` 时无法携带 int 列（当前生产路径经 `get_history`，无影响）。

### 2.2 ⚠️ `pandas_json_float` 残余（非 P0；规模已量化）

- `REVIEW-3` 列出的 8 个值已全部修正（`1.23456789015→…01`、`86.18844394415→…41`、`0.29563323675→…67`、`15.68062271455→…45`、`72.39060875415→…41`、`1.00000000005→…01`、`0.123456789xx`、nines/tiny 族）。
- 独立扫描（2,500 随机 11 位 + 1,500 强制 `…5` 平局 + 90 定向，`[0.01,100]`）差异 **27/4,090（0.66%）**；去掉强制平局后量级与 `REVIEW-3-FIXES` 的「约 22/5000」一致。示例：
  - `2.15765265855` → Py `2.1576526586`，Rust `2.1576526585`；
  - `24.87265750185` → Py `24.8726575018`，Rust `24.8726575019`；
  - `1.84063480115` → Py `1.8406348012`，Rust `1.8406348011`；
  - `0.12414154995` → Py `0.12414155`，Rust `0.1241415499`；
  - `3.78794048435` → Py `3.7879404844`，Rust `3.7879404843`。
- 归因：`value.rs::pandas_json_float` 现默认精确 `%.10f`，仅 3 个特判族走 shortest；pandas 2.3.3 ujson 对更多 `…x5` 尾数按 shortest 十进制平局（进位/不进位取决于最短表示），三族规则无法穷尽。
- 影响：research raw 中 11 位以上小数且恰为平局的值与 Python 不同；2–4 位小数的正常 EPS/count 不受影响。随机 11 位小数的触发率约 0.1–0.7%（取决于是否平局）。
- 建议：要么接受为 known-diff 并在 `PORT-NOTES` 写明触发条件，要么移植 pandas vendored ujson 的 double 格式化（不再加样本特判）。建议 case：`research_precision_random_ties`（上列 5 值），以及单测内 300+ 随机平局扫描。**不建议**继续按单值补丁。

### 2.3 ⚠️ 新差异：Series 格式推断盲区（成功/失败分叉）

`parse_history` 行日期（同样的 `pandas_series_timestamps` 也用于 `get_history` 索引）26 组实测 **8 组**不同：

| 输入行日期 | Python（`_parse_history`） | Rust（当前） |
|---|---|---|
| `January 2, 2024` / `January 3, 2024` | 成功 `2024-01-02/03` | `DateParseError: Unknown datetime string format, unable to parse: January 2, 2024, at position 0` |
| `January 2 2024` / `January 3 2024`（无逗号、带/不带时间） | 成功 | 同上 `DateParseError` |
| `Jan. 2 2024` / `Jan. 3 2024`（缩写带点） | 成功 | `DateParseError` |
| `02/01/2024` / `03/01/2024`（4 位年 M/D/Y） | 成功 `2024-02-01/03` | `DateParseError` |
| `Tue, 02 Jan 2024 00:00:00` / `Wed, 03 Jan 2024 00:00:00`（RFC 2822） | 成功 | `DateParseError` |
| `2024-01-02T00:00:00+08:00` + `2024-01-03`（tz/naive 混排） | `ValueError: time data "2024-01-03" doesn't match format "%Y-%m-%dT%H:%M:%S%z", at position 1.…` | `ValueError: Invalid Tencent hfq OHLCV or date range`（逐行解析后按索引拒绝） |
| `Jan 2 2024` + `Jan 3 2024 00:00:00`（月名+时间混排） | `ValueError: unconverted data remains when parsing with format "%b %d %Y": " 00:00:00", at position 1.…` | `ValueError: time data "Jan 3 2024 00:00:00" doesn't match format "%b %d %Y", at position 1.…` |

- 成功/失败分叉（前 5 行）影响直接 `parse_history`/自定义 provider 行日期；真实 Eastmoney 行日期为 `YYYY-MM-DD`，不触发。消息差异（后 2 行）只在混排错误时可见。
- 同一批中 tz 一致（`+08:00`/`Z`）、`T` 与空格混排、月名+时间一致、2 位年一致/混排、非零填充混排、秒小数混排、ISO 省略秒等 18 组一致。
- 建议：补齐 `infer_series_format` 的 `%B`（全月名）/`%b.`（带点缩写）/`%m/%d/%Y`/RFC2822 形态；tz-aware 首元素在 Series 推断时若后续为 naive，应报 pandas 的格式不匹配；月名+时间混排的 remainder error 需区分 `unconverted data remains`。建议 case：`parse_history_full_month_names`、`parse_history_abbr_dot`、`parse_history_mdy_4digit_year`、`parse_history_rfc2822`、`parse_history_tz_naive_mismatch`、`parse_history_month_time_mismatch`。若判定这些非 provider 形态，至少写入 `PORT-NOTES` 的「未建模布局」并作为 known-diff。

### 2.4 ⚠️ 新差异：`get_calendar_index` 边界（7/20）

`rows` 注入 `trade_date` 后分别调 Python `data.get_calendar()` 与 Rust `get_calendar_index()`（均输出 `Timestamp.isoformat()` 列表）：

| 输入 | Python | Rust |
|---|---|---|
| `["2024-01-02","2024/01/03"]` | `ValueError: time data "2024/01/03" doesn't match format "%Y-%m-%d", at position 1.…` | 成功 `["2024-01-02T00:00:00","2024-01-03T00:00:00"]` |
| `["2024-01-02T00:00:00+08:00","2024-01-03"]` | 同上格式不匹配 `…%H:%M:%S%z…` | 成功 `[…+08:00, "2024-01-03T00:00:00"]` |
| `["2024-01-02T08:00:00+05:30","2024-01-02T09:00:00+08:00"]` | `ValueError: Tz-aware datetime.datetime cannot be converted to datetime64 unless utc=True, at position 1` | 成功（两个本地时间与偏移） |
| `["Jan 2 2024","Jan 3 2024"]` / `"January 2, 2024"` / `["24-01-02"]` | 成功 `2024-01-02…` / `2002-01-24…` | `DateParseError` |
| `["2024-01-02T00:00:00.123456789Z"]` | `["2024-01-02T00:00:00.123456789+00:00"]`（纳秒保留） | `["2024-01-02T00:00:00.123456+00:00"]`（截到微秒） |

- 其余 13 组一致：midnight、nonmidnight、tz、整数 ns（`20260916`）、epoch ns（`1726444800000000000`）、float（`1.5e18`/`1726444800.5`）、`NaT`、重复、乱序、`NaT` 仅一项、空、混合偏移同一格式等；`NaN`/重复/NaT 的错误类一致。
- 归因：`client.rs::get_calendar_index` 仍逐值 `parse_calendar_stamp`，未用 `pandas_series_timestamps`（文档已声明）；`CalendarStamp`/`PyDateTime` 只到微秒，ISO 字符串 >6 位小数在 `pd.to_datetime` 里保留为 ns。
- 建议：`get_calendar_index` 接入同一 Series 推断（含格式不匹配错误），`CalendarStamp::nanosecond` 在解析字符串时保留（`%f` 后余位）；`mix tz` 的 pandas `utc=True` 错误文案按 Series 推断规则处理。建议 case：`calendar_index_mixed_formats`、`calendar_index_mixed_offsets`、`calendar_index_full_month`、`calendar_index_nanoseconds`。
- 说明：`get_calendar()` strict 行为按设计保留；allocation 不消费 `get_calendar_index`。

### 2.5 ⚠️ 新差异：AK 空 dict-of-lists 形状

- `fastNewsList = {"title": [], "summary": [], "showTime": [], "code": []}`：Python `pd.DataFrame` 为 0 行但保留 4 列 → 列选择/赋值成功 → `get_news` 成功 `items: []` + 两条 warning；Rust `pandas_rows_from_json` 返回空行集 → `required_columns` 见 `rows.is_empty()` → `KeyError` → `failed (KeyError)`（`fn_empty_lists`）。
- research 单页 `data = {title:[], stockName:[], …, infoCode:[]}`（15 个必需键空数组）：Python 空 DataFrame 带列 → 全流程空帧成功 `items: []` + warning；Rust `raw_items.is_empty()` → `KeyError`（`rs_empty_lists`）。
- 对照：dict 标量+数组成数组广播（`fn_mixed`、`rs_mixed`）两侧一致成功；不等长数组（`fn_quote_bad`）两侧 `ValueError`；全标量 dict 两侧 `ValueError`。
- 归因：`pandas_rows_from_json` 丢弃了列名，空行集无法满足 `required_columns`。建议：让 `pandas_rows_from_json` 返回列名集合（或 `required_columns` 接受 `columns`），空 dict-of-lists 按空 DataFrame 成功；补 case `fast_news_empty_dict_lists`、`research_empty_dict_lists`。真实 Eastmoney 空结果通常是 `[]`/`null`，该形状概率低，但属成功/失败分叉。

### 2.6 其余已知残余（未变，复跑仍存在）

- `nt_list_str/num/dict`（公告 `list` 非数组：Python `ValueError` vs Rust `TypeError`）；`hs_date_tz`（`TypeError` vs `ValueError`）；`hs_status_404`（Python 解析成功 vs Rust `HTTPError`，known-diff）；`hs_connect_timeout`（`ConnectTimeout` vs `ReadTimeout`）；`sn_timeout`（`Timeout` vs `ReadTimeout`）；`q_gbk_*` 文案；`td_dict`（legacy）；`q_vol_1e40`（>i128 饱和）；`cal_rows_*`（`get_calendar` strict 设计）。
- `get_history` 的 Series 混合格式错误（同样受 §2.3 盲区影响，未单列；`pandas_series_timestamps` 共用）；`get_history` 行日期为 `February`/RFC 等形态同样会 `DateParseError`。
- 网络层（`transport.rs`/`reqwest` 配置）自 `REVIEW-2` 后未改动：上一轮实测的 env 代理、gzip、同主机重定向/跨主机拒绝、超时/无重试/上限证据仍成立；真实端点/TLS/企业 CA/反爬/`br/zstd`/`endTime`/`_` 仍**未 live 验证**，`stock_news` 中文 keyword 的 `UnicodeEncodeError` vs `ConnectionError` 仍在。
- `HistoryFrame::rows()` f64/自定义 `MarketData` 无 int 列；`DailyFrame` f64（设计保留）。

## 3. 建议 case 与顺序

**修（小改动、收益明确）**：
1. `pandas_series_timestamps`/`infer_series_format`：全月名（`%B`，含带时间/无逗号）、`%b.`、4 位年 `%m/%d/%Y`、RFC 2822；tz/naive 混排报格式不匹配；月名+时间混排的 `unconverted data remains` 文案。case：`parse_history_full_month_names`、`parse_history_abbr_dot`、`parse_history_mdy_4digit_year`、`parse_history_rfc2822`、`parse_history_tz_naive_mismatch`、`parse_history_month_time_mismatch`。
2. `get_calendar_index`：接入 Series 推断 + `CalendarStamp` 保留 ISO 纳秒；case：`calendar_index_mixed_formats`、`calendar_index_mixed_offsets`、`calendar_index_full_month`、`calendar_index_nanoseconds`。
3. `pandas_rows_from_json` 保留列名：空 dict-of-lists 当空 DataFrame，`required_columns` 按列名成功；case：`fast_news_empty_dict_lists`、`research_empty_dict_lists`。
4. `pandas_json_float`：要么移植 ujson double 格式化（消除 §2.2 随机平局），要么把随机平局残余（约 0.1–0.7%）写入 `PORT-NOTES` 作为 known-diff 并接受；不建议继续加特判。case：`research_precision_random_ties`（§2.2 五值）+ 随机扫描单测。

**确认/保留**：既有 known-diff（非 2xx、上限、总超时、错误类名、D15 strict、`br/zstd`/Cookie、`endTime`/`_`、无 live 探测）逐项由用户确认；`nt_list_*`/`hs_date_tz` 可顺手对齐错误类。

## 4. 复现材料（仓库外，离线）

- `C:\Users\29185\AppData\Local\Temp\qdata-review2\round4.py`：§2.2 4,090 值扫描、§2.1 混型 `alloc`/`screen` e2e、§2.3 26 组 Series 形态、§2.4 20 组 `get_calendar_index`、§2.5 AK 形状、§2.6 1,391 日历扩展 fuzz；输出 `r4_out.txt`。
- `…\runner.py`（上一轮 228-case 重跑 → 14 残余）；`…\extra_checks.py cal`（旧独立 721 集 → 0/0/0）；`…\harness`（新增 `get_calendar_index` op，重新编译；`cases`/`calfile`/`rawget`/`sysget`）；`calendar_fuzz.py`（仓库 721 集 → 0/0/0）；`rust/qagent-data/target/debug/data-driver.exe --calendar-batch`（1,391 直接 payload vs JS oracle）。
- 运行：`cd <repo>; .venv\Scripts\python.exe %TEMP%\qdata-review2\round4.py`；全部离线，无真实外网请求；未改仓库源码/tests/fixtures/golden/Python，仅新增本报告。
