# `rust/qagent-data` 第二轮复审修复记录（对照 `REVIEW-2.md`，2026-12-21）

范围：`REVIEW-2.md` §3 的高价值项；原 Python、`REVIEW-2.md`、其他 crate、`rust/MAP.md` 未改；
未 commit/push；未联网（所有新 case 均离线对拍）。首轮 `REVIEW-FIXES.md` 的未修项仍适用，除非下文更新。

## 1. 验证数字（真实，2026-12-21）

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
