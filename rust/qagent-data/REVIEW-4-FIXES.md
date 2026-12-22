# `rust/qagent-data` REVIEW-4 修复记录（2026-12-22 晚）

对照 `REVIEW-4.md` §2.2–§2.5 与 §3；原 Python/app、其他 crate、`qagent-core` 未改；未 commit/push；未联网。

## 验证数字（真实）
- qagent-data：`cargo test` **55 passed, 0 failed, 0 ignored**（lib 12、data 21、golden 1、
  http 16、transport 5）；`clippy --all-targets -- -D warnings` clean；`fmt --check` exit 0。
- `differential.py`：**136 cases / 136 ok / 44 error cases / 0 mismatches**；136/136 行逐字节一致；
  `store_hash_checked: 3`；golden 136 行 / 337,685 字节；fixtures 120 个 / 2,044,690 字节。
  新增 17 个 case（119→136，原 119 全保留、旧 golden 行未变）：
  Series 8：`parse_history_full_month_names`、`…full_month_nocomma`、`…full_month_time`、
  `…abbr_dot`、`…mdy_4digit_year`、`…rfc2822`、`…tz_naive_mismatch`、`…month_time_mismatch`；
  calendar 7：`calendar_index_mixed_formats`、`…tz_naive`、`…mixed_offsets`、`…full_month`、
  `…jan`、`…short_year`、`…nanoseconds`；AK 2：`fast_news_empty_dict_lists`、
  `research_empty_dict_lists`。
- `calendar_fuzz.py` 721 payload 仍 **status 0 / date 0 / detail 0**（Python 447 成功/274 失败）。
- 下游 `cargo test`：qagent-backtest **31 passed**（9+20+2）、qagent-paper **36 passed**
  （8+1+18+9）、qagent-episode **14 passed + 1 ignored**（6+7+1）；0 failed。

## 1. Series 格式推断盲区（REVIEW-4 §2.3，已修）
- `normalize_pandas_datetime` / `normalize_month_name_datetime`：
  - 全月名（`January 2, 2024`、`January 2 2024`、`January 2, 2024 00:00:00`）；
  - 带点缩写（`Jan. 2 2024`，`month_name_number` 去尾点 + 全名/3 字母前缀匹配）；
  - 4 位年美式斜杠/短横（`02/01/2024`→`2024-02-01`，month-first，同 dateutil 默认）；
  - RFC 2822：`strip_rfc_weekday` 去 `Tue,` 等前缀后按月名布局解析（`Tue, 02 Jan 2024 00:00:00`
    → `2024-01-02 00:00:00`）。
- Series 推断：`infer_series_time` 识别 `Z`/`±HH:MM`/`±HHMM`/`±HH` 后缀并在格式串加 `%z`
  （`%Y-%m-%dT%H:%M:%S%z` 等）；`parse_numeric_format` 对 `%z` 格式要求每行带偏移，naive 行
  报 `doesn't match`（`parse_history_tz_naive_mismatch` 与 Python 逐字节一致）；
  `parse_month_format` 对日期部分匹配但多出时间 token 的行返回 `unconverted data remains` +
  `" 00:00:00"`（`parse_history_month_time_mismatch` 一致）。
- 证据：8 个新 case 全逐字节一致（成功日期/错误类/完整消息/位置）。`get_history` 共用同一
  `pandas_series_timestamps`，因此行日期形态一并受益。
- 仍保留：其它 dateutil 歧义（如 `01-24-24` 类的日/月优先级、2 位年+月名组合、RFC 带时区、
  ISO8601 混合 `T`/空格与秒省略的少量组合）未穷举；`%B` 全月名在 Series 推断中仍走 dateutil
  逐行回退（一致时成功），若出现全月名+混排错误，文案可能为宽松成功而非 pandas ValueError。

## 2. `get_calendar_index` 边界（REVIEW-4 §2.4，已修）
- 逐值解析改用 `normalize_pandas_datetime`（支持全月名、`Jan.`、`24-01-02`、RFC、
  `02/01/2024`），并在 `CalendarStamp` 保留 ISO 8/9 位小数（`nanosecond` 字段）：`…123456789Z`
  → `2024-01-02T00:00:00.123456789+00:00`。
- `get_calendar_index` 先取首个非空字符串做 `series_format_for_text`（与 `parse_history` 同一
  套 `infer_series_format`），逐行 `validate_series_date`：
  - `["2024-01-02","2024/01/03"]` → `time data "2024/01/03" doesn't match format "%Y-%m-%d",
    at position 1.`（与 Python 一致）；
  - `["2024-01-02T00:00:00+08:00","2024-01-03"]` → `doesn't match "%Y-%m-%dT%H:%M:%S%z"`；
  - 混合偏移（`+05:30`/`+08:00`）→ `Tz-aware datetime.datetime cannot be converted to
    datetime64 unless utc=True, at position 1`（与 Python 一致，逐行解析后按首个偏移比较）。
- 7 个新 case 全一致；既有 calendar 3 个（nonmidnight/tz/int）与 `get_calendar` strict 3 个不变。
- 仍保留：`get_calendar()` 仍拒绝非归一化/带时区（strict 设计）；`get_calendar_index` 混合
  naive/aware 但首元素不可推断（如全月名 + 偏移混排）未做专门校验；`get_calendar_index` 的
  日期-only 带偏移（`2024-01-02+00:00`）等 quirks 未穷举。

## 3. AK 空 dict-of-lists（REVIEW-4 §2.5，已修）
- `pandas_rows_from_json` 改为返回 `(rows, columns)`：dict 保留全部键名（即使值为空数组），
  array 保留对象键并集；`required_columns(rows, columns, keys)` 允许「0 行但有列名」通过
  （无行且无列仍 KeyError）。
- research 跨页累积 `raw_columns`，不再因 `raw_items.is_empty()` 直接 KeyError（仅当无行也无列）；
  空帧继续走列构造，输出 `items: []` + warning；fast news 同样成功空结果。
- 新 case `fast_news_empty_dict_lists`、`research_empty_dict_lists` 与 Python 逐字节一致
  （含 warnings）。既有 `fast_news_empty_object`、`research_page_empty_dict` 等仍 KeyError 一致。
- 仍保留：stock news 空 dict-of-lists 未单列 case（同函数同规则，差分未覆盖）；fund 的
  `Data` 空 dict-of-lists 仍按 8 列赋值 ValueError（既有设计，未变）。

## 4. `pandas_json_float` 随机平局（REVIEW-4 §2.2：评估后列为 known-diff）
- 结论：**本轮不移植 ujson dtoa**。理由：pandas 2.3.3 的 ujson double 格式化是 vendored
  David Gay dtoa（~2k LOC C）+ 固定/科学分支与 `double_precision` 组合；仅凭实测无法导出
  封闭规则（REVIEW-3 三族之外的 short-follow 平局依赖完整二进制到最短/精确十进制路径）。
  移植成本高、需逐位对齐 C 源码并重跑大规模扫描，超出本轮 10–20 分钟范围。
- 量化确认：按当前 Rust 规则做 Python 等价模拟扫描 4,008 值（2,500 随机 11 位 + 1,500 强制
  `…5` 平局 + 8 定向），差异 **12（0.30%）**；REVIEW 的 4,090 集为 **27（0.66%）**（生成器
  混合不同）；全部为 `[0.01,100]` 固定分支的 11/12 位 `…x5` 尾数平局，科学分支/大整数/常见
  2–6 位小数/provider 实际形态不受影响。REVIEW 示例中 `2.15765265855`（Py `…86`）、
  `24.87265750185`（Py `…18`）、`1.84063480115`（Py `…12`）、`0.12414154995`（Py
  `0.12414155`）仍为已知差异；`86.18844394415`、`1.23456789015`、`0.29563323675`、
  `0.12345678905` 等已对齐。
- 因此：不新增会失败的 golden case；在 `PORT-NOTES`/本文件将此列为 known-diff，建议接入时保留
  Python 回退或接受该平局差异；若需唯一默认，再单独立项移植 dtoa。

## 5. 剩余 known-diff / 边界
- `pandas_json_float` 随机平局残余（见 §4；约 0.3–0.7% 的 11/12 位强制平局）。
- 评审私有独立日历集（1,391 扩展）与 wrapper 级批量 fuzz 未在本地逐条复跑；仓库 721 仍 0/0/0。
- Series 推断未穷举的日期歧义（§1）；`get_calendar_index` naive/aware 混合非推断形态（§2）；
  stock news/fund 空 dict-of-lists 未单列 case（§3）。
- 既有 known-diff（严格 JSON token、32/64MiB 上限、非 2xx、总超时、错误类名、D15 strict、
  Cookie/指纹、`br/zstd`、`endTime`、`_` 毫秒、无 live 探测）保持。
