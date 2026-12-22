# `rust/qagent-data` REVIEW-3 P0 修复记录（2026-12-22 晚）

对照 `REVIEW-3.md` §2.1–§2.4；原 Python/app、其他 crate、`qagent-core` 未改；未 commit/push；未联网。

## 验证数字（真实）
- qagent-data：`cargo test` **55 passed, 0 failed, 0 ignored**（lib 12、data 21、golden 1、
  http 16、transport 5）；`clippy --all-targets -- -D warnings` clean；`fmt --check` exit 0。
- `differential.py`：**119 cases / 119 ok / 39 error cases / 0 mismatches**；119/119 行逐字节一致；
  `store_hash_checked: 3`；golden 119 行 / 331,884 字节；fixtures 117 个 / 2,044,094 字节。
  新增 6 个 case：`history_mixed_int_volume`、`parse_history_mixed_int_volume`、
  `alloc_integer_history_mixed`、`research_numeric_unicode_digits`、
  `research_precision_ties_extended`、`calendar_quoted_payload`；原 113 case/55 tests 全部保留，
  旧 golden 行内容未变。
- `calendar_fuzz.py`（已把 `"`、`\\`、NUL 加入非法字符/种子，721 payload）：**status 0 /
  date 0 / detail 0**（Python 成功 447、失败 274）。
- 下游 `cargo test`：qagent-backtest **31 passed**（9+20+2）、qagent-paper **36 passed**
  （8+1+18+9）、qagent-episode **13 passed + 1 ignored**；0 failed。

## 1. P0 回归：整型投影按 numpy 公共 dtype（§2.1，已修）
- 规则统一为「5 列全 int（且无 null）才整帧 int，否则 5 列全 float」：
  - `client.rs::get_history`：`all_integer = all 5 columns all Int` → `[all_integer; 5]`；
  - `paper_data.rs::parse_history`：同样按 5 列全整型字面量判定 → `[all_integer; 5]`；
  - `client.rs::HistoryFrame::to_pyjson` 与 `allocation.rs` 的 `_snapshot["prices"]` 再做
    `integer_frame = flags.iter().all(|f| *f)` 投影（防手工构造 mixed flags 的逐列输出）。
- 修复效果：`OHLC float + Volume int` 的 `get_history`/`parse_history` 现在输出
  `[1.0,1.2,0.9,1.1,100.0]`；`alloc_integer_history_mixed` 的 `snapshot_id` 为
  **`f685720c3b2c5a1039136ad39a562036968d200683d0d64df82cf73b4b2a6d56`**（与 REVIEW-3 实测
  Python 值一致），首行 prices `[140.25, 141.5, 138.75, 140.75, 1040.0]`；原全 int
  `alloc_integer_history`（全 int → JSON int）与全 float e2e 继续通过。
- 仍保留：`HistoryFrame::rows()` 仍 f64（计算器/其它消费者），不影响上述 JSON/hash 投影；
  `screen_etfs` 复用 `get_etf_allocation` base，未单列 mixed 专属 case（逻辑相同）。

## 2. `pandas_json_float` 平局（§2.2，已修 REVIEW 列出的 8 个值；残余见下）
- 重写固定分支：默认使用**精确二进制 `%.10f` 式舍入**（`format!("{magnitude:.10}")`，含
  `86.18844394415→86.1884439441`、`72.39060875415→72.3906087541`、`0.29563323675→0.2956332367`、
  `15.68062271455→15.6806227145`、`1.23456789015→1.2345678901`、`1.00000000005→1.0000000001`、
  `10.00000000005→10.0`）；仅对实测中 ujson 走最短十进制的三个平局族保留最短规则：
  `|x|<1e-9` 且保留位奇数的 tiny tie（`5.5e-10→6e-10`、`1.5e-10→2e-10`）；
  小数部分全 9（`0.99999999995→1.0`、`1.99999999995→2.0`）；`0.123456789x5` 家族
  （`0.12345678905→…789`、`…15→…92`、`…45→…94`、`…95→…79`）。
- 证据：`research_precision_ties_extended` 8 值（上述 5 个 REVIEW 示例 + `0.12345678915`、
  `0.12345678945`、`1.00000000005`）全部与 Python 一致；旧 `research_precision_edges` /
  `research_precision` 仍逐字节一致；lib `pandas_json_float_matches_review_edges` 通过。
- **残余**：ujson 仍有少量「最短平局」优先的随机值未被三族覆盖（此前 5000 随机冲突扫描中约
  22 个 short-follow；如 `17.94391556275` Python `17.9439155628`、当前 Rust `17.9439155627`）。
  要完全闭合需移植 pandas vendored ujson 的 double 格式化（dtoa）；本轮未做，REVIEW 的
  465 例中非名单内若含此类值仍可能差异。

## 3. `pandas_numeric_column` Unicode Nd（§2.3，已修）
- `pandas_numeric_column` 字符串分类在空串/下划线检查后新增「非 ASCII 且为 Unicode 十进制
  数字（Nd）」→ NaN；`parse_python_float_text` 的 Nd 映射仍仅供 Python `float()`（行情/`_number`）。
- 新 case `research_numeric_unicode_digits`：`["１２","١٢","१२","12"," 12 ","1_0","1e3","１２.５","١٢.٥"]`
  → raw `[null,null,null,12.0,12.0,null,1000.0,null,null]`，与 Python 逐字节一致。
- `pandas_numeric_raise`/`pandas_coerce_text` 的 Nd 拒绝保持；lib 单测
  `python_float_accepts_unicode_decimal_digits` 仍断言 `float()` 接受、`to_numeric` 拒绝。

## 4. 含 `"` 的日历 payload（§2.4，已修）
- 根因：`decode_trade_dates` 把负 width 钳为 0（`if run_length <= 0 { 0 } else { 3*r.l }`），
  而 JS 计算 `3*r.l` 为负：负 width 为 truthy，`w` 先做 `e>=n` 末尾检查，流末尾返回 `[]` →
  `undefined`→NaN countdown；Rust 钳成 0 后 `w(0)` 末尾仍返回 0，少走了 NaN 分支。
  改为 `width = 3.0 * run_length`（负值保留），`w` 的负 width 末尾检查语义不变。
- 结果：`calendar_quoted_payload`（含 `"` 的 721 独立样例）
  - 直接 payload：JS `WrongReturnTypeException` = Rust `WrongReturnTypeException`（与评审一致）；
  - 经 AKShare wrapper（`.replace('"',"")` 后）：Python `OutOfBoundsDatetime`（2262-04-14），
    Rust 现同样 `OutOfBoundsDatetime`（此前误返回 2081-02-17）；差分 case 错误类/原文一致。
- `calendar_fuzz.py` 的 `ILLEGAL` 已加入 `"`、`\\`、NUL 并加入该种子；721 集仍 0/0/0。
- 仍保留：评审私有独立种子集未在本地逐条复跑（本地同构 721 现 0/0/0）；wrapper 层
  `=`/`;`/`"` 混合的批量 fuzz 未单独展开（`extract_payload` 有差分 case 覆盖），但含 `"` 的
  wrapper/stripped 两路径已对齐。

## 5. 剩余 known-diff / 边界
- ujson 随机平局 short-follow 残余（见 §2）；需真正 dtoa 移植才能宣称所有 tie 闭合。
- 日历私有独立 fuzz 集、wrapper 级批量 fuzz 未逐条复跑；D15 strict 边界、Series 格式推断的
  tz/ISO8601/月名+时间等布局未建模；`_time`/`_date` 非 ASCII 数字拒绝为正确行为。
- 既有 known-diff（严格 JSON token、32/64MiB 上限、非 2xx `HTTPError`、总超时、stock_news
  Cookie/指纹、`br/zstd`、`endTime` 年份、`_` 毫秒、无 live 探测）保持。
