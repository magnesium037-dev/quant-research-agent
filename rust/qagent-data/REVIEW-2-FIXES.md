# `rust/qagent-data` 第二轮复审修复记录（对照 `REVIEW-2.md`，2026-12-21）

范围：`REVIEW-2.md` §3 的高价值项；原 Python、`REVIEW-2.md`、其他 crate、`rust/MAP.md` 未改；
未 commit/push；未联网（所有新 case 均离线对拍）。首轮 `REVIEW-FIXES.md` 的未修项仍适用，除非下文更新。

## 1. 验证数字（真实，2026-12-21）

> 第三轮（REVIEW-2 剩余项，同日晚）后最新数字为 **99 cases / 99 ok、55 tests、golden 99 行 /
> 285,199 字节、fixtures 112 个 / 2,035,776 字节**，见 §4；下面 §1 是本轮前两批的数字。

- `cargo test --manifest-path rust\qagent-data\Cargo.toml`：**54 passed, 0 failed, 0 ignored**
  — lib 11（新增 `pandas_json_float_matches_review_edges`；含 backtest agent 的周日期测试）、
  `data_test` 21、`golden` 1、`http_adapter_test` 16、`transport_test` 5。
- `cargo clippy --all-targets -- -D warnings`：clean；`cargo fmt --check`：exit 0。
- `differential.py`（离线；Python 保持原 `data._call` 包装 + 真实 AKShare 1.18.96 + 原 JS 日历 + 原 strategy）：
  **92 cases / 92 ok / 32 error cases / 0 mismatches；92/92 行逐字节一致；golden 92 行 / 281,949 字节；
  `store_hash_checked: 3`**。
- fixtures：111 个文件 / 2,035,649 字节（全合成）。新增 22 个差分 case（70 → 92）：
  `research_page_dict_lists`、`research_page_list_x`、`research_page_empty_dict`、`research_index_field`、
  `research_bigint`、`research_precision_edges`、`fast_news_empty_object`、`fast_news_dict_lists`、
  `stock_news_numeric_title`、`stock_news_numeric_code`、`notice_columns_string`、
  `notice_ann_type_int`、`notice_ann_type_missing`、`notice_codes_dict`、`notice_codes_cols_missing`、
  `notice_hits_fraction`、`notice_hits_negative`、`fund_dict_lists`、`fund_mixed_dates`、
  `quotes_fullwidth_fields`、`format_quotes_empty_date`、`utils_time_forms_2`。
- 既有 70 case、53 项测试全部保持通过（新增 1 项单测 → 54），未重录任何旧 golden 行使其变绿。

## 2. 本轮修复（按 `REVIEW-2.md`）

### §3.1 research 页形状与公告/新闻字段类型
| 项 | 修复 | 证据 |
|---|---|---|
| research 页 `data:{}` | 空对象 → 空页继续（同 null/[]） | `research_page_empty_dict` |
| research `data:{"a":[1]}` | dict-of-lists → 一行全 null 字段（含 `H3_nan_1.pdf`、`日期` null） | `research_page_dict_lists` |
| research `data:["x"]` | 非对象元素 → 全 null 行，保留其它页 | `research_page_list_x` |
| research 行自带 `index` | `序号 = index + 1`；首行缺失 → null，第二行 `5` → `6.0`（float，和 Python `reset_index` 后 `+1` 一致） | `research_index_field` |
| research dict 各列等长/全标量/标量页 | 等长 dict-of-lists 支持；不等长、全标量、标量页 → `ValueError`（近似 pandas DataFrame 构造错误） | 实现于 `pandas_rows_from_json`；未单列差分 |
| research `TotalPage` bool / `currentYear` 类型 | `TotalPage` bool → 1/0 页；`currentYear` 用 `py_add_int` 产生 int/bool/float 标签（如 `2026.0-…`、`True-…`/`2-…`） | 实现；未单列差分 |
| fast news `{}` / dict-of-lists | `{}` → KeyError；dict-of-lists → 正常行；null/[] → KeyError | `fast_news_empty_object`、`fast_news_dict_lists` |
| stock news 数值 `title`/`content` | 任一行非字符串（非 null）→ provider `AttributeError`（`.str` accessor） | `stock_news_numeric_title` |
| stock news 数值/bool `code` | → provider `UFuncTypeError`（`str + int`） | `stock_news_numeric_code` |
| notice `columns` 非空字符串 | 页保留；若其它页的 `columns[0]` 提供 `column_name` 列，则本行 `公告类型=null`；若全无 `column_name` 列 → KeyError（Python 同样） | `notice_columns_string`（2 页，含 null 行） |
| notice `ann_type` 非字符串/缺失 | 多代码且无 A：非字符串 → `AttributeError`，缺失 → `KeyError`（单代码不检查 ann_type，同 Python） | `notice_ann_type_int`、`notice_ann_type_missing` |
| notice `codes` dict/字符串 | dict len1 → KeyError；len≠1 → TypeError；字符串 len1 → KeyError；len≠1 → TypeError；null/数字 → TypeError | `notice_codes_dict` |
| notice `codes` 与 `columns` 同时缺失 | `codes` 循环在 columns `try/except` 之前：缺 `codes` → provider KeyError（整页跳过只在 `columns` 阶段发生） | `notice_codes_cols_missing` |
| notice `total_hits` 分数/负值 | `math.ceil(total_hits/100)` 浮点：100.5→2 页、0.5→1 页、-1→0 页→空→KeyError | `notice_hits_fraction`、`notice_hits_negative` |
| notice/fund 数值日期 | `pd.to_datetime(number)` 按 epoch ns → 小整数落 1970-01-01（`coerce_date_iso`） | 实现；未单列差分 |
| fund `Data` dict-of-lists / 混合日期 | dict-of-lists 支持；数值+字符串日期混排 `sort_values` → TypeError；数值日期按数值排序、字符串按字典序、null 末尾 | `fund_dict_lists`、`fund_mixed_dates` |
| `pandas_numeric_raise` 空白/inf | 仅真正空串 `""` → NaN；纯空白 `" "`、`" Inf "` → `Unable to parse string ...`；无空白的 `Inf`/`Infinity` 接受后做有限性检查 | 代码修复；未单列差分 |

### §3.2 pandas `to_json(double_precision=10)`（重写 `pandas_json_float`）
- 取消 `%.10f`；改为对 **最短往返十进制** 做 ujson 语义模拟：
  - 固定分支 `1e-15 <= |x| <= 1e16`：10 位小数；平局（`...x5`）按实测混合规则：保留位奇数→进位；保留位偶数时，`|x|>=1` 或 `<1e-9` 用精确二进制 `%.10f`，其余向下（覆盖 `0.12345678905→0.123456789`、`0.99999999995→1.0`、`1.99999999995→2.0`、`1.00000000005→1.0000000001`、`5.5e-10→6e-10`、`1.5e-10→2e-10`、`5e-11→1e-10`、`1e-11→0.0`）；
  - 科学分支 `<1e-15` 或 `>1e16`：10 位有效数字（含进位与去尾零），如 `1.2345678901234568e16→1.23456789e+16`、`1e-20→1e-20`、`9.876543210987654e16→9.876543211e+16`；
  - `-0.0→0.0`、非有限→null。
- 大整数列：全为 int 且都在 `[i64::MIN, u64::MAX]` → 保留整数（`18446744073709551615` 原样、`[18446744073709551615, 12]` 均为 int）；任一超出 `u64`/低于 `i64` → 列提升 float64 并按科学分支输出（`18446744073709551616→1.844674407e+19`、`123456789012345678901234567890→1.23456789e+29`）。
- 证据：`research_precision_edges`（13 个值）、`research_bigint`、lib 单测 `pandas_json_float_matches_review_edges`；既有 `research_precision` 仍逐字节一致且 golden 未重录。

### §3.4 腾讯全角数字字段 / 13 位时间戳；`_time`；`format_quotes_for_llm`
- 行情数值：`parse_python_float_text` 将全角数字 `０-９` 映射为 ASCII（Python `float()` 接受 Unicode Nd；其它 Nd 字符未覆盖）；`quotes_fullwidth_fields` 覆盖全角价格/涨跌幅/成交量。
- 13 位时间戳：`PyDateTime::parse_compact_timestamp` 在 14 位精确解析外，对 13/12 位按 CPython `strptime`（2 位字段优先的 1–2 位回溯）解析：`2026091815000→2026-09-18 15:00:00`、`2026918150000→2026-09-18 15:00:00`；`quotes_fullwidth_fields` 覆盖。
- `_time`：日期后任意单字符分隔符（`T`/`t`/空格/`_`/`-`/`+` 等）；小时-only（`T08`/`T8` 仅 basic）、basic 时间 `HHMM[SS]`、basic 日期、周日期；扩展时间字段必须恰为 2 位（`T8:00:00` 拒绝）；小写 `z` 拒绝；date-only 后 `+00:00`/`-05:00`/`Z` 按 CPython 解析为 naive 时间/午夜。`utils_time_forms_2` + 旧 `utils_time_forms` 全对拍。
- `format_quotes_for_llm`：`market_date` 空串/None 过滤后再取 `data_date`（空→null）；`requested/missing` 继续保留重复；`format_quotes_empty_date` 覆盖。

## 3. 仍未修 / 未验证（如实保留）

1. **D15 `get_calendar` 非归一化/带时区/整数日期**：仍未修；返回类型 `qagent_core::TradingCalendar` 不能承载非零点/时区，直接调用仍 `Invalid trading calendar`/`DateParseError`；downstream allocation 两侧均 `data_blocked`。未加差分 case。
2. **`DailyFrame` 整型 JSON `10` vs `10.0`**：仍未改类型。`DailyFrame` 全 f64；hfq/parse_history 的整数字符串 Python `to_numpy().tolist()` 会产出 int，Rust 产出 10.0。修改会波及 `qagent-core`/backtest 的 typed API，本轮未动；差分 fixture 继续用小数串，Rust 单测覆盖整数串（f64）。
3. **Sina 日历 malformed payload 对照 JS oracle**：本轮未补；`REVIEW-2` 的 721 变异中 61 日期差异/122 成败差异仍存在（合法 payload 已对拍；非法 base64 显式失败、dispatch/version/截断失败策略未逐一对齐 JS）。`tests/fixtures/calendar.txt` 仍只覆盖合法编码。
4. **`parse_history`/`pandas_timestamp` 灵活日期**：边界解析仍只支持已测形态（extended/basic/slash、非零点、tz 报 TypeError）；`REVIEW-2` 的 `hour-only`、非零填充 `2024-1-2`、basic datetime、逗号小数等未加；行日期 `YYYY/MM/DD`/`YYYY-M-D` 仍不认（`pandas_timestamp`）。`_time`/`_date` 的其它 CPython 形态（如 2 位年、部分时间省略、更多 Nd 数字）未穷举。
5. **notice/fund/research 残余形状**：notice `columns` 为 dict/数字、`codes` 数组内含非 dict；fund `Data` 为 dict 且值类型混杂（数组+标量广播仅部分实现，标量键支持）；research dict 不等长/全标量仅归为 `ValueError`；research `data` 为对象且含标量+数组的广播细节未差分；research JSON 整数超出 `i128` 时 `json_to_py` 回退 f64。
6. **腾讯/行情**：`QuoteItem.volume` 仍 `i128`（>1.7e38 饱和）；行情全角仅覆盖 `０-９`，其它 Unicode Nd 未映射；时间戳回溯只覆盖 12–14 位数字（`strptime` 其它宽松形态未穷举）；GBK 拒绝表基于 CPython 3.12.10 × encoding_rs 0.8.44。
7. **`_time` 扩展时间严格 2 位**：`2026-09-16T8:00:00` 现在与 Python 一样拒绝；`2026-09-16T08` 作为 basic 时间接受；如遇 CPython 其它边界（如 `T08:`、`T` 后空）未穷举。
8. **已知差异继续保留**：provider 严格 JSON 不接受 `NaN`/`Infinity` 字面量；AK 64MiB / quotes 32MiB / legacy 32MiB 安全上限；非 2xx 统一 `HTTPError`；超时为总超时（非 socket per-read）；`stock_news` 无 Cookie/浏览器指纹；`br/zstd` 不请求；`endTime` +08 年 vs 宿主本地年；`_` 毫秒截断；`parse_history` 公共签名含 `fetched_at`；`HttpAkSource` 300s 请求超时与 `DataClient::with_timeouts` 需同步配置；无真实端点/TLS/代理 live 探测（`REVIEW-2` 也确认未联网验证）。
9. **未单列差分的代码修复**：`pandas_numeric_raise` 空白/inf、numeric date、currentYear float/bool、`screen_etfs` custom `missing` 排序/空 `source` 仅代码与单测/旧 case 间接覆盖；后续如需可补 case。

## 4. 第三轮：REVIEW-2 剩余项（2026-12-21 晚）

### 验证数字（真实）
- `cargo test`：**55 passed, 0 failed, 0 ignored**（lib 12、`data_test` 21、`golden` 1、`http_adapter_test` 16、`transport_test` 5）。
- `cargo clippy --all-targets -- -D warnings` clean；`cargo fmt --check` exit 0。
- `differential.py`：**99 cases / 99 ok / 32 error cases / 0 mismatches**；99/99 行逐字节一致；
  `store_hash_checked: 3`；golden 99 行 / 285,199 字节；fixtures 112 个 / 2,035,776 字节。
  新增 7 个 case：`calendar_nonmidnight`、`calendar_tzaware`、`calendar_int_dates`、
  `history_integer_strings`、`parse_history_integer_strings`、`parse_history_date_forms`、
  `parse_history_bound_forms`；原 92 case 与 54 测试全部保留且逐字节一致（golden 旧行未改，仅追加）。

### 4.1 D15 `get_calendar` 非归一化/带时区/整数日期 —— 已解除 pass-through 缺口，未改 core
- 结论：不扩展 `qagent_core::TradingCalendar`（避免影响 backtest/paper/episode 的 typed 契约），
  改为在 `DataClient` 增加并行 API：
  - `get_calendar_index() -> Result<CalendarIndex, DataError>`：精确对应 Python `pd.DatetimeIndex`，
    保留非零点时间、tz-aware 偏移、整数/浮点 epoch ns（含 ns 小数）；NaT/重复（tz-aware 按
    instant）→ `Invalid trading calendar`；升序排序。
  - `get_calendar() -> Result<TradingCalendar, DataError>`：保持原严格边界（仅归一化、naive 日期），
    现在基于 `get_calendar_index()` 再拒绝非零点/带时区；allocation/backtest/paper 行为不变。
- 新类型导出：`client::{CalendarStamp, CalendarIndex}` → `lib` 重导出；`CalendarStamp::isoformat`
  对应 `pd.Timestamp.isoformat()`（9 位纳秒/6 位微秒/无小数、`±HH:MM`）。
- 差分：`calendar_nonmidnight`（09:30/15:00 naive）、`calendar_tzaware`（+08:00）、
  `calendar_int_dates`（`20260916` ns → `1970-01-01T00:00:00.020260916`；`1726444800000000000` →
  `2024-09-16T00:00:00`）全部逐字节一致；`get_calendar()` 旧 case 3 个仍一致。
- 未改 `qagent-core` 及下游 crate；不需要调整 backtest/paper/episode。

### 4.2 `DailyFrame` 整型历史 JSON `10` vs `10.0` —— JSON 投影已修，类型未动
- `HistoryFrame` 增加 `integer_columns: [bool; 5]`（不影响 `DailyFrame` 的 f64 类型/计算器）：
  - `get_history`：kline 适配器整数字符串 token 保留为 `Int`，列内全为 int 且无 null → int 列；
    任一 float/null → float 列；
  - `parse_history`：`pd.to_numeric` 语义（整数字符串/整数且无 float/null → int，否则 float）；
  - `HistoryFrame::to_pyjson`/`to_json` 对 int 列输出 JSON int，其它列保持 float。
- 差分：`history_integer_strings`（整数 kline）与 `parse_history_integer_strings`（整数 hfq 字符串）
  均与 Python `to_numpy().tolist()` 逐字节一致；原有小数/混合/ragged 旧 case 不变。
- 仍保留的边界：`DailyFrame` 本体、`HistoryFrame::rows()`（snapshot/allocation 用）仍是 f64；
  Python 若把整型历史帧直接喂给 `qagent` 做 snapshot/哈希，仍是 `10.0` vs `10` 差异；
  Rust 单测/合成市场用浮点帧，差分 allocation 未覆盖整型 kline 直接进 allocation。要彻底等价需
  跨 `qagent-core`/backtest 引入数值 dtype 表达，本轮未做（避免扩大改动面）。

### 4.3 Sina 日历 malformed payload 对 JS oracle —— **仍未做**（如实）
- 本轮未新增 malformed fuzz 脚本/驱动模式，也未改 `calendar_decode.rs`；`REVIEW-2` 的 721 变异
  中 61 日期差异 / 122 成败差异仍原样存在。合法 payload/非法 base64 显式失败策略未变。
- 原因：需要先给 driver 增加“批量 payload → decode 结果/错误类别”入口并搬入 JS oracle 的
  `w/r.l/N/i[e]=indexOf` 精确语义（非法字符 -1、>30 位长 run 递归、截断返回部分数组、dispatch
  默认 `[]`），属独立子任务，时间盒内未完成；不虚报。

### 4.4 `parse_history` / `pandas_timestamp` 日期形态 + Unicode Nd —— 已修部分
- `pandas_timestamp`：支持 `YYYY/M/D`、`YYYY-M-D` 非零填充、basic datetime、小时-only、
  comma 小数（复用 `parse_python_time`）、数值 epoch ns；tz 识别改为时间部分扫描（支持
  basic/slash）；`parse_history` 行日期与 `get_history` 共享。
- `parse_bound`：支持非零填充/slash 日期、basic `HH`/`HHMM`/`HHMMSS`、comma 小数、
  小时-only；保留原错误消息（`hour must be in 0..23` 等）与 tz-aware → TypeError；
  拒绝 week/W 形式。
- 差分：`parse_history_date_forms`（`2024/01/02` 等）、`parse_history_bound_forms`（9 组边界：
  `2024-1-2`、`2024/01/02`、`12`、`12:00:00,5`、`20240102T120000`、tz → TypeError、
  `24:00:00`、`.000`、end 带时间）全部一致。
- Unicode Nd：`parse_python_float_text` 映射 65 个 Unicode Nd 区块（全角、阿拉伯-印度、
  天城文等）到 ASCII；新增 lib 单测 `python_float_accepts_unicode_decimal_digits`
  （`float("١٢.٥")/("१२.५")/("１２.５") == 12.5`，`pandas_numeric_raise` 同样）。
- 仍保留：pandas `pd.to_datetime` 对同一 Series 的**格式推断**（首元素定格式，混用
  `2024/01/02` 与 `2024-1-3` 会 ValueError）未在 `parse_history` 复刻（当前按行宽松解析，
  已把差分 case 改为同格式；跨格式混排仍是潜在差异）；`_time`/`_date` 本身不接受非 ASCII
  数字（Python `fromisoformat` 是否接受未验证）；`is_integer_token` 仍只认 ASCII 数字；
  `pd.to_datetime` 其它形态（2 位年、月名、`24:00` 之外的系列怪癖）未穷举。

### 4.5 第三轮后仍未修清单（覆盖 §3 旧条目）
- Sina 日历 malformed payload fuzz/修项（§4.3）——未做，61/122 差异仍在。
- `DailyFrame` 类型/整型历史进 allocation snapshot（§4.2 边界）——未做。
- `get_calendar` strict 仍拒绝非归一化/带时区（设计如此）；需 Python 行为的调用方改用
  `get_calendar_index()`；downstream 的 `allocation` 仍应只消费 `get_calendar()`。
- `parse_history` Series 格式推断、月名/2 位年等；`_time`/`_date` 非 ASCII 数字；
  `is_integer_token` Unicode Nd；`pandas_numeric_raise` 之外的其它 Nd 数字（如 Unicode 空格）。
- `HistoryFrame::rows()`/snapshot 数值 dtype；`pandas_json_float` 平局规则仍是实测+混合启发式
  （已覆盖 REVIEW-2 表与 13 个边界值，极端尾数可能仍有未测差异）。
- §3 其余 known-diff（严格 JSON provider token、32/64MiB 上限、非 2xx `HTTPError`、总超时、
  stock_news Cookie/指纹、`br/zstd`、`endTime` 年份、`_` 毫秒、无 live 探测）保持。

## 5. 第四轮：malformed 日历 fuzz 对齐（2026-12-21 深夜）

### 验证数字（真实）
- `cargo test`：**55 passed, 0 failed**（lib 12、data 21、golden 1、http 16、transport 5）。
  `clippy --all-targets -D warnings` clean；`fmt --check` exit 0。
- `differential.py`：**103 cases / 103 ok / 34 error cases / 0 mismatches**；103/103 行逐字节一致；
  golden 103 行 / 286,407 字节；fixtures 112 个 / 2,035,776 字节（未增 fixture）。
  新增 4 个 malformed 日历 case：`calendar_malformed_truncated`（`LC/j8CI9C/`）、
  `calendar_malformed_illegal_char`（含 `#`）、`calendar_malformed_undefined`（`LC/`）、
  `calendar_malformed_wrong_dispatch`（`AAAA`）。
- 独立 fuzz（离线，`tests/calendar_fuzz.py`）：**721 payload，448 Python 成功 / 273 失败；
  status_mismatch 0、date_mismatch 0、detail_mismatch 0**（成功/失败状态、成功日期列表、失败
  Python 异常类名三类全一致）。对照 `REVIEW-2` 同类 721 变异的 61 日期差异 / 122 成败差异：
  本仓库确定性种子变异集中已降为 **0 / 0**（变异集合由脚本按同种子重新生成，非评审私有 721 列表）。

### 5.1 解码器重写（`calendar_decode.rs`）
按原 JS `hk_js_decode`（akshare `cons.py`）逐项复刻：
1. 非法字符 `indexOf` = `-1`：按 JS 位运算等价为全 1 位（`-1 & ...`），不再直接拒绝；
2. `w()` 截断：字段起点 `e >= n` 时提前返回已读完字段的短数组；字段内越界位按 0；
   `width == 0` 不做末尾检查，负 width 先查末尾再取 0；
3. `undefined` 传播：`w([12,6])` 短数组 → dispatch/version 缺失；`w([18])[0]` 缺失 → `NaN`/循环
   不执行 → JS 返回 `undefined` → `WrongReturnTypeException`；run 缺失 → `NaN` 倒计数 →
   `0 >= NaN` 为假，后续持续 `push`；`t` 未建立时进入 push 分支 → `TypeError`；
4. 长 run：字段宽度 `3*r.l` 递归按 `[30, width-30]` 拆分，用 JS f64 语义
   `u[0] + u[1]*2^30` 合并（超过 53 位按 double 舍入），`N()` 修正为 `e*(2*bool-1)`
   （此前 `sign=-1` 误算成 `-3e`）；
5. 日期：`r.d` 以 f64 模拟 `S(1)`/周末跳过；只有真正被 push 的日期才检查 pandas
   `Timestamp` 范围（1677-09-21..2262-04-11），越界映射 `OutOfBoundsDatetime`；解码结果
   允许重复（同 AKShare），`decode_payload` 统一追加 1992-05-04 + 排序；
6. `decode_calendar_response` 仅做 UTF-8 + AKShare 提取；新增 `decode_payload` 与 driver
   `--calendar-batch <payloads.json>` 供 fuzz。合法种子/旧 case 不变。

### 5.2 仍未做/边界
- fuzz 脚本的 721 变异是我方确定性生成器，不等于评审私有 721 集合；结果不能直接写回
  评审原集合的 61/122，但同构变异（截断/非法字符/长 run/错 header/随机）已全对齐。
- JS 极端宽度（`r.l` 累积到极大、`3*r.l` 超数百位）在 721 集内 0 差异；更大规模随机 fuzz
  （如 10k）未跑；NaN/非 ASCII payload 仅脚本含少量；`extract_payload` 的 `=`/`;`/`"` 组合
  仍由差分/既有 case 覆盖，未纳入 batch fuzz（batch 直接喂 payload，绕过 wrapper 提取）。
- 真实响应仍为合法字母表/完整 payload；本项只补齐 malformed 等价，不代表 live 验证。

### 5.3 `DailyFrame` 整型历史进 snapshot 的 dtype 方案（仅评估，未半途改）
- 现状：`DailyFrame`/OHLCV 计算器/`HistoryFrame::rows()`/snapshot 都是 f64；上一轮只让
  `HistoryFrame::to_pyjson` 输出 int 列，因此整型历史直接进 allocation 的 `_snapshot`/哈希仍是
  `10.0` vs Python `10`。现有 differential allocation 使用浮点合成帧，未暴露。
- **方案 A（推荐，最小改动面）**：保持 `qagent-core::DailyFrame` 为 f64 不变，只把
  `HistoryFrame.integer_columns: [bool;5]` 传到 allocation 的 snapshot/hash 投影：
  - 在 `qagent-data::allocation` 的 `MarketData` 接口新增可选/增量方法
    `get_history_with_dtypes -> HistoryFrame`（或直接扩展现有返回类型为 `HistoryFrame`），
    默认实现把 f64 视为全 float；`get_etf_allocation` 计算仍用 f64，生成 `_snapshot` 时对
    int 列写 JSON int；若 snapshot 构造在 `qagent-core`，新增一个**增量**入口
    `snapshot_with_integer_columns(&DailyFrame, [bool;5])`（旧 API 不变）或让 allocation
    自己构造 canonical payload 后调用现有哈希函数。
  - 影响：仅整型历史帧的 `_snapshot`/`snapshot_id` 与 Python 对齐；浮点帧输出/哈希字节不变；
    backtest/paper/episode 的 f64 API 零改动；需补一例整型 kline/hfq 的 e2e allocation 差分，
    并验证 snapshot_id 与原 Python `to_numpy().tolist()` 一致。
  - 风险：要确认 Python snapshot/hash 究竟消费哪些字段（若还含 `attrs` 或公式派生值，需逐项
    对齐）；整数与浮点 canonical JSON 的哈希路径不能混用 `1` vs `1.0`；若 `qagent-core`
    的 snapshot API 新增参数，需跑下游全部测试；旧快照哈希对 int 列会变化（原本即错误）。
- **方案 B（不推荐，大改）**：把 `DailyFrame` 列改为 `Int|Float` dtype 或泛型枚举，贯穿
  `qagent-core`、backtest、paper、episode、snapshot/hash。优点是一次到底；缺点是 API/序列化/
  计算泛型与所有下游测试都要改，周期长、回归面大，超出本轮且违背“不要半途改”。
- **方案 C（现状+文档）**：维持 f64 并在 `PORT-NOTES`/调用方声明“整型 provider 帧在 allocation
  snapshot 存在 known-diff；需整型等价时暂用 Python 回退”。风险是 shadow 哈希比较对整型历史
  会误报差异。

### 5.4 剩余小项结论（含实测）
- `_time`/`_date` 非 ASCII 数字：实测 Python `datetime.fromisoformat("２０２６-０９-１６")`、
  阿拉伯-印度数字均为 `ValueError`，因此 Rust 当前拒绝是正确行为，**不改**。
- Unicode Nd：实测 Python `float("١٢.٥")/("१२.५")/("１２.५") == 12.5`，但
  `pd.to_numeric("١٢.٥")` 全部 `ValueError`。因此保留 `parse_python_float_text` 的 Nd 映射
  （供 `_number`/行情 `float()`），并修正 `pandas_numeric_raise`/`pandas_coerce_text` 对
  Unicode 数字直接报错/NaN（此前会误接受）；lib 单测已改断言 pandas 侧拒绝。
  `is_integer_token` 仍仅 ASCII：pandas 对非 ASCII 数字本就不算整型，保持现状。
- `parse_history`/`pd.to_datetime` 剩余形态：实测 `pd.Timestamp("Jan 2 2024")`、
  `"2 Jan 2024"` → 2024-01-02，`"24-01-02"` → 2002-01-24；Rust `parse_bound`/`pandas_timestamp`
  仍未支持月名与 2 位年；同 Series 首元素定格式的推断也未复刻（跨格式混排仍可能差异）。
  `parse_history` 行/边界已覆盖 slash/非零填充/hour-only/basic/comma/数值 ns（上一轮）。

## 6. 第五轮：方案 A 落地 + 月名/2 位年（2026-12-22 凌晨）

### 验证数字（真实）
- `cargo test`（qagent-data）：**55 passed, 0 failed, 0 ignored**（lib 12、data 21、golden 1、
  http 16、transport 5）；`clippy --all-targets -D warnings` clean；`fmt --check` exit 0。
- `differential.py`：**108 cases / 108 ok / 34 error cases / 0 mismatches**；108/108 行逐字节一致；
  `store_hash_checked: 3`；golden 108 行 / 290,145 字节；fixtures 112 个 / 2,035,776 字节。
  新增 5 个 case：`alloc_integer_history`（e2e allocation/整型 snapshot）、
  `parse_history_month_names`、`parse_history_short_years`、`parse_history_short_years_mdy`、`parse_history_bound_month_names`；原 103 case/55
  tests 全部保留、旧 golden 行未改。
- `calendar_fuzz.py` 仍为 721 payload：**status_mismatch 0、date_mismatch 0、detail_mismatch 0**。
- 下游回归（`cargo test`）：**qagent-backtest 31 passed**、**qagent-paper 31 passed**、
  **qagent-episode 13 passed + 1 ignored**；0 failed。未改 `qagent-core`；上一轮给 `HistoryFrame`
  增加 `integer_columns` 字段后，`qagent-backtest/tests/backtest_test.rs` 的 `HistoryFrame` 字面量
  补了 `integer_columns: [false; 5]`（仅测试夹具，必要兼容改动）。

### 6.1 方案 A：整型历史进 allocation `_snapshot`/hash（已实施）
- 计算器/`DailyFrame` 仍全 f64；`fetch_symbol` 返回 `(DailyFrame, integer_columns)`，4 线程抓取、
  `BTreeMap<String, FetchedHistory>` 与 momentum/validate 逻辑不变。
- `allocation_inner` 构造 `_snapshot["prices"]` 时按 `integer_columns` 输出：整型列且值为整数 →
  `PyJson::Int`，否则 `PyJson::Float`；canonical JSON 与 `snapshot_id` 随之与 Python
  `to_numpy().tolist()` 一致。未改 `qagent-core`/backtest/paper/episode 的 API 或快照逻辑。
- 新增 `alloc_integer_history`：Python `PyMarket` 用 int64 的 OHLCV（整数斜率 10/8/6/-1，
  Volume 1000+i），Rust `SynthMarket.integer_history=true` 使用同斜率/整数 volume；两侧
  `get_etf_allocation` 输出（`data`、`snapshot_id`、`_snapshot`、`target_weights`、warnings）
  逐字节一致。
- 仍保留：`HistoryFrame::rows()` 仍返回 f64；只有 `get_etf_allocation` 的 `_snapshot`/hash 投影
  做了整型还原。若外部自定义 `MarketData`/其它 crate 直接从 `rows()` 造哈希仍看到 f64（当前
  下游无此路径）。

### 6.2 月名 / 2 位年日期形态（已修部分）
- `value::normalize_pandas_datetime` 新增：
  - 月名：`Jan 2 2024`、`2 Jan 2024`、`Jan 2, 2024`、`2-Jan-2024`、`2024-Jan-02`（大小写不敏感，
    可带时间/逗号）；`parse_history` 行日期（`pandas_timestamp`）与 `parse_bound` 边界共用。
  - 2 位年（dateutil 规则实测）：`24-01-02`/`24/01/02` → `2002-01-24`（首字段 >12 视为日），
    `02-01-24` → `2024-02-01`，`12-31-24` → `2024-12-31`，`1-2-24` → `2024-01-02`；
    00–68 → 2000–2068，69–99 → 1969–1999。
- 差分：`parse_history_month_names`、`parse_history_short_years`、
  `parse_history_short_years_mdy`、`parse_history_bound_month_names`（`Jan 2 2024` /
  `2-Jan-2024` / `Jan 1..5 2024` 三种边界）全逐字节一致。
- 仍保留：**同 Series 首元素定格式的格式推断**未复刻——Python `pd.to_datetime` 对混合写法
  （如 `2024/01/02` + `2024-1-3`，或 `Jan 2 2024` + `2 Jan 2024`）会因首元素格式不匹配而
  `ValueError` 或回退 dateutil 逐元素解析（有 UserWarning）；Rust 逐行宽松解析仍可能接受。
  月名与数字混排、带时区/时间歧义、2 位年的其它 dateutil 歧义未穷举。

## 7. 第六轮：Series 格式推断 + rows()/整型投影审计 + D15/strict 文档（2026-12-22 凌晨）

### 验证数字（真实）
- qagent-data：`cargo test` **55 passed, 0 failed, 0 ignored**（lib 12、data 21、golden 1、
  http 16、transport 5）；`clippy --all-targets -D warnings` clean；`fmt --check` exit 0。
- `differential.py`：**113 cases / 113 ok / 38 error cases / 0 mismatches**；113/113 行逐字节一致；
  `store_hash_checked: 3`；golden 113 行 / 292,704 字节；fixtures 112 个 / 2,035,776 字节。
  新增 5 个 case：`parse_history_format_mismatch_slash_dash`、
  `parse_history_format_mismatch_month_order`、`parse_history_format_extra_time`、
  `parse_history_format_consistent_nonpadded`、`parse_history_format_leading_null`。
- `calendar_fuzz.py` 721 payload：status 0 / date 0 / detail 0。
- 下游 `cargo test`：qagent-backtest **31 passed**（9+20+2）、qagent-paper **34 passed**
  （7+1+17+9）、qagent-episode **13 passed + 1 ignored**；0 failed。仍无 `qagent-core` 改动。

### 7.1 `pd.to_datetime(series)` 格式推断（已实现可对齐部分）
- 新 `value::pandas_series_timestamps`：取首个非 null/非空字符串推断格式（近似 pandas
  `_guess_datetime_format`），后续字符串必须匹配同一格式，否则返回 pandas 原文
  `ValueError`（`time data "..." doesn't match format "...", at position N.` 或
  `unconverted data remains when parsing with format "...": "...", at position N.` + 完整
  `You might want to try:` 建议块）；Null/空串按 NaT 跳过仍占 position。
- 支持推断的布局：`%Y-%m-%d`、`%Y/%m/%d`、`%Y%m%d`（1–2 位月/日、非零填充同类），
  可选时间 ` %H:%M` / ` %H:%M:%S` / `T` 分隔 / `.f%f`；月名布局 `%b %d %Y`、`%d %b %Y`、
  `%b %d, %Y`、`%d-%b-%Y`、`%Y-%b-%d`。短 2 位年（`24-01-02`）与其它不可推断写法的首元素
  → 不设格式，回退逐行宽松解析（pandas dateutil 逐元素，含 warning；warning 文本未建模）。
- 接入：`parse_history` 行日期（`paper_data.rs`）与 `get_history` 索引（`client.rs`）都改为
  Series 级 `pandas_series_timestamps`；`parse_bound` 是标量 `pd.Timestamp`，仍走逐值日期规范化
  （月名/2 位年/时间已有），不做 Series 推断。
- 差分覆盖：slash+dash → 消息逐字节一致（含 position 与建议块）；`Jan 2 2024` + `2 Jan 2024` →
  `"Jan 2 2024"` 推断 `%b %d %Y`、`"2 Jan 2024"` 报错；日期-only 首元素 + 带时间后元素 →
  `unconverted data remains ... " 12:00:00"`；`2024-1-3`+`2024-1-4` 同类非零填充成功；首元素
  null → 推断从第二元素开始、错误 position=2。
- 仍保留：`get_history` 的混合格式错误未单列差分（代码已接入同一函数，间接由单元/现有
  get_history case 覆盖）；带时区（`+08:00`/`Z`）、ISO8601 `T`+tz、周日期、月名+时间、带
  `%z` 的格式推断未建模，统一回退逐行解析（pandas 可能推断出 `%z` 并对后续不匹配报错）；
  月名大小写/逗号/空白细节、`dayfirst`、2 位年 dateutil 的其它歧义未穷举；pandas 的
  `UserWarning` 文本未输出。

### 7.2 整型历史 snapshot 其它入口排查
- 生产路径检索：`HistoryFrame.integer_columns` 只在 `client::get_history`/`paper_data::parse_history`
  生成，`allocation.rs` 的 `fetch_symbol → frames → _snapshot["prices"]` 消费（含 `screen_etfs`
  复用 `get_etf_allocation` 的 base 结果）；`HistoryFrame::to_pyjson/to_json` 已按列输出 int。
- `HistoryFrame::rows()` 仅测试（`data_test`、`http_adapter_test`）与文档使用，生产 snapshot 不再
  经由它；backtest/paper/episode 不读 `integer_columns`，仍消费 f64 `DailyFrame`。结论：影响
  `_snapshot`/`snapshot_id` 的生产入口已修；自定义 `MarketData` 若自行从 `rows()` 造哈希仍是
  f64（当前无此路径），已在文档标注；`alloc_integer_history` 覆盖 `get_etf_allocation`；
  `screen_etfs` 的整型历史变体未单列 e2e（其 base snapshot 逻辑相同），列入下一批可补。
- 代码级类型别名 `FetchedHistory` 避免 clippy 复杂类型告警；未改 `qagent-core`。

### 7.3 D15 / strict 边界文档清理
- `DataClient::get_calendar() -> TradingCalendar`：严格 typed 边界（仅归一化、naive、去重、升序），
  allocation 与 backtest/paper/episode 继续使用它；非零点/带时区/整数 epoch ns 会被拒绝
  （`Invalid trading calendar`），这是设计边界，不是缺陷。
- `DataClient::get_calendar_index() -> CalendarIndex`：Python `pd.DatetimeIndex` 的精确 pass-through
  （非零点、tz-aware、整数/浮点 epoch ns、ns 小数、NaT/重复按 instant 拒绝、升序）；需要 Python
  直接调用语义的调用方用它。`CalendarStamp::isoformat` 对齐 `Timestamp.isoformat`。
- `get_calendar_index` 目前仍是逐值宽松解析（未套用 `pandas_series_timestamps`；`trade_date` 列
  混合格式的 pandas 格式推断/错误位置未建模）；合法/常见 D15 三类（nonmidnight/tz/int）已有差分；
  malformed 日历由 `decode_calendar_response`（digest 对齐 JS）处理。
- 仍保留的严格边界：`get_calendar` 不承载非归一化/tz（类型限制）；`get_history`/`parse_history`
  的 Series 格式推断仅覆盖 §7.1 布局；`parse_bound` 仅标量、无 Series 推断；`DailyFrame` f64
  类型不变；所有 D15/strict 边界已在 `PORT-NOTES` 与本节列明。
