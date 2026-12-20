# `rust/qagent-data` 独立复审报告

复审日期：2026-12-20。范围：`src/qagent/data.py`、`src/qagent/paper_data.py` 的直接 Rust 端口（`rust/qagent-data`），对照原 Python、`tests/test_data.py`、`tests/test_paper_data.py`、`tests/fixtures`、`tests/golden/expected.jsonl`、`tests/differential.py`、`rust/research/market-data.md`、`rust/DECISIONS.md`、`PORT-NOTES.md`。

复审方式：只读源码 + 离线实测。未修改 `src/qagent`、`rust/qagent-data/src`、`tests`、fixtures、golden、`rust/MAP.md`，未 commit/push。Python 侧用 `.venv\Scripts\python.exe` + `PYTHONPATH=src`，仅 mock 网络边界；Rust 侧在仓库外临时目录建了只读 harness 调用 `qagent_data` 公共 API（`C:\Users\29185\AppData\Local\Temp\qdata-review\harness`），未改仓库代码。下文所有「实测」均为这两侧的离线输出；标「代码推断」的条目未单独跑 Rust harness。

## 0. 结论（是否建议接线）

**不建议按当前状态直接接线为生产默认数据层。** 纯逻辑与离线可测部分（日历解码、`allocation`/`screen` 的 60 日动量、排序、权重、snapshot 规范化哈希、10 只 ETF 池、`parse_history` 的已覆盖路径）质量高、差分可信；但网络适配层和多类数据语义与原 Python 存在**可复现的实质差异**，其中若干会让原实现报错/Rust 成功、原实现成功/Rust 报错、原实现给 `null`/Rust 输出 `Infinity`（非法严格 JSON）、或把公告代码挂到错误行上。按 ADR-002 的「JSON/错误原文精确」口径，这些不能当作可接受差异，也不应通过重录 golden 变绿。

建议顺序：**先修 P0（见 §2.1）并补差分/单测 case → 再做一次 opt-in 在线探测（代理/TLS/重定向/反爬/字段实测）→ 最后才接线**。若现在必须接线，只应接纯逻辑/受控离线路径，并保留 Python 回退；不要把 `ReqwestTransport` 路径当生产唯一入口。`allocation`/`screen` 本身无需因本次复审降级，但它的 `get_calendar`/`get_history`/`get_quotes` 上游适配器修复前，整体仍不建议。

## 1. 复核查到的基线与可信范围

### 1.1 实测基线（本机、离线）

| 检查 | 结果 |
|---|---|
| `cargo test --manifest-path rust\qagent-data\Cargo.toml --offline` | 39 passed：lib 8、`data_test` 20、`golden` 1、`http_adapter_test` 10；0 failed / 0 ignored |
| `cargo fmt -- --check` | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | exit 0（无警告） |
| `differential.py`（默认，不写 golden） | `cases: 28; ok: 28; mismatches: 0; errors: 5`；`store_hash_checked: 3`；golden 28 行 |
| 日历解码 fuzz（本次新增，仓库外） | 318/318 个有效编码 payload 与 `py_mini_racer` 的原 JS `d()` 输出一致；覆盖 run-bit 长度 4–20（首段及中途增/减）、长连续段、长零 run/holiday、1990-12-19 基准日、1992–2026 日期；无 mismatch |
| GBK 解码 fuzz（本次新增，仓库外） | 24,196 个 1/2 字节输入：21,919 两者都成功且码点一致；127 两者都拒绝；**2,150 个 Python `gbk` 拒绝而 `encoding_rs::GBK` 接受**；0 个 Python 接受而 Rust 拒绝；0 个都成功但码点不同 |

### 1.2 差分/测试实际证明了什么

- `tests/differential.py` 的 Python 侧确实调用原 `qagent.data` / `qagent.paper_data` 和真实 `akshare 1.18.96` 解析（HTTP 用 fixture mock），calender 用原 JS 解码器、allocation 用原 `strategy.py`；Rust 侧输出逐行与 Python 输出比较。因此 **28 个 fixture 形状下的字段映射、warning 文案、错误类/文本、snapshot JSON 与 hash** 是可信的。
- `data_test.rs` 复现了原 13+3 个测试场景；`http_adapter_test.rs` 验证了各适配器在固定 fixture 下的 URL/query/header/超时/字节上限常量、分页次数和行映射；`golden.rs` 不依赖 Python 也能锁定 28 行输出。
- 日历纯 Rust 解码器对**有效 packed payload** 的算法是可用的；本审的 318 例 fuzz 进一步支持这一点（但 malformed 输入见 §5）。
- `allocation`/`screen` 使用 `qagent-core` 的 `validate_calendar`/`weekly_schedule`/`validate_frame`/`rank_momentum`；本审复核了这些函数的实现，未发现与 Python 语义的额外确定性差异（`W-FRI` 周末/短周/排序/权重/float 顺序已有差分与 core 单测覆盖）。
- `snapshot_id`：规范 JSON（`sort_keys`、compact、`ensure_ascii=False`、非有限拒绝）+ SHA-256 在差分中与 Python 输出的 `snapshot_id` 逐字节一致；`store_hash_checked: 3` 只证明 Python `Store.save_snapshot` 与 Python/Rust 输出 hash 一致，**没有** Rust→store 的互写测试。

### 1.3 差分/测试没有证明什么（重要）

- **没有比较出站请求本身**：`differential.py` 的 `fake_get` 忽略 `url/params/headers`；`http_adapter_test.rs` 只把 Rust 发出的 URL 与手写常量比较，未与 Python `requests`/`curl_cffi` 实际生成的 URL/header 对照。因此动态参数、`_` 时间戳、`endTime` 年份、header 集合、压缩/代理/TLS/重定向等全不在这 28 例内。
- **没有真实网络/传输层测试**：`ReqwestTransport` 的 `get` 没有任何测试执行；`http_adapter_test.rs` 全用 `ScriptedTransport`，字节上限、超时、重定向、TLS、代理、压缩、HTTP/2 都未验证。7 个 AKShare 端点与 Tencent 均未做 live probe；fixture 全部是合成形状。
- **没有真实 provider 数据形状**：null 字段/整列 null、缺 key、`data:null`、`data:{}`、`klines:"abc"`、多代码公告无 `A`、空 `columns`、短行、`0x80` 字节、>2 MB hfq、请求侧非 2xx JSON、非 UTF-8、JSONP 尾随多字节字符等都不在现有 fixture/差分里；本次复审正是从这些方向找到差异。
- **原始测试只覆盖一部分断言语义**：例如 `data_test` 的 reversed calendar 用预置 `calendar_error` 模拟，不是把逆序 calendar 真喂给 `MarketData`；`screen_etfs` 只测内置 synthetic `QuotesResult`（无重复/无未排序 missing/空 source）；`parse_history` 差分只有 1 个有效 + 5 个坏形状；`get_history` 只用十进制浮点字符串 fixture，整数列 dtype / `to_json` 精度 / 空串数值未覆盖。
- **没有验证类型边界行为**：原 Python 的动态类型校验（`bool` 作为 `limit/day`、非 `list` symbols、非 `str` keyword/symbol、naive `now`、`now` 的 tzinfo、`CALL_TIMEOUT` 为 float 时 `f"{...}s"` 文本、`parse_history` 的 `start/end` 非日期字符串等）在 Rust 类型系统中不可表达或已改变；接线层必须自行保证等价拒绝，不能把这些当作已证明。

## 2. 确认差异（可复现）

证据等级：**实测**＝Python 与 Rust harness 都跑过；**Python 实测 + Rust 代码**＝Rust 侧由代码路径确定、未另跑 harness（仍给出最小输入）。

### 2.1 接线阻断项（P0）

#### D1. Tencent hfq 响应超过 2 MB：Python 统一为 `unavailable or invalid`，Rust 为 `failed (TooLarge)`

- 输入：`get_tencent_history("510300","2024-01-01","2024-01-03")`，HTTP 200，body 为 2,000,001 字节（任意内容；如合法 hfq JSON 后补空格，或纯空格）。
- Python：`ValueError: Tencent hfq history unavailable or invalid`（`read(2_000_001)` → `>2_000_000` → `ValueError` → 被 `except Exception` 归一为 `unavailable or invalid`）。
- Rust：`ValueError: Tencent hfq history failed (TooLarge)`（`ReqwestTransport`/`ScriptedTransport` 因 `max_bytes=2_000_000` 直接返回 `TransportError("TooLarge")`；`paper_data.rs:211-224` 的 `history_failure` 不把 `TooLarge` 当 `ValueError`；`paper_data.rs:263` 的 `ValueError` 分支在传输已拒绝时不可达）。
- 2,000,000 字节整：两侧一致通过上限检查。**实测**（P1/P1b）。建议 case：`tencent_hfq_oversize`。

#### D2. Tencent hfq 非对象 JSON：Python `failed (AttributeError)`，Rust `unavailable or invalid`

- 输入：HTTP 200 body 分别为 `null`、`[]`、`"x"`，调用 `get_tencent_history("510300","2024-01-01","2024-01-03")`。
- Python：三种都是 `ValueError: Tencent hfq history failed (AttributeError)`（`payload.get` 不存在）。
- Rust：三种都是 `ValueError: Tencent hfq history unavailable or invalid`（`parse_history` 对非对象 `payload` 走 `get_raw`→`None`，返回 `unavailable()`）。
- 直接调用 Rust `parse_history` 也更宽松：Python `AttributeError: 'list' object has no attribute 'get'` / `'NoneType' object has no attribute 'get'`；Rust 对 `[]` 返回 `ValueError("Tencent hfq OHLCV unavailable...")`；对 `{"data":[]}` Python 报 `'list' object...`，Rust 报 `'NoneType' object...`（经 `get_tencent_history` 二者都归一为 `failed (AttributeError)`，但直接 API 文本不同）。**实测**（P2/P2b）。建议 case：`tencent_hfq_non_object`。

#### D3. `fund_etf_hist_em` / `get_history` 的 `data`/`klines` 空值与类型

输入均为 HTTP 200 JSON，调用 `get_history("510300","2024-01-01","2024-01-05","hfq")`：

| 输入 | Python 原实现（真实 `_call`） | Rust 当前 |
|---|---|---|
| `{"data": null}` | `ValueError("ETF history is empty or missing required columns")` | `AKShare fund_etf_hist_em failed (KeyError); no data available` |
| `{"data": {"foo": 1}}` | `AKShare fund_etf_hist_em failed (KeyError); no data available` | `ETF history is empty or missing required columns` |
| `{"data": {"klines": "abc"}}` | `AKShare fund_etf_hist_em failed (ValueError); no data available` | `AKShare fund_etf_hist_em failed (TypeError); no data available` |
| `{"data": {"klines": {}}}` | `ETF history is empty or missing required columns` | `AKShare fund_etf_hist_em failed (TypeError); no data available` |

原因：Python `if not (data_json["data"] and data_json["data"]["klines"])` 对 `null`/`{}` 走 falsy 短路为空 DataFrame，对缺 `klines` 的**非空** `data` 才 `KeyError`；对 `"abc"` 会迭代字符 `"a","b","c"`，`DataFrame` 1 列再赋 11 列名 → `ValueError`。Rust `get()` 把 JSON null 当缺失（→ KeyError），缺 `klines` 一律当空，非数组一律 `TypeError`。**实测**（P4 + Q4）。建议 case：`history_data_null`、`history_data_foo`、`history_klines_str`、`history_klines_obj`。

#### D4. `required_columns` 把「整列为 null」当 provider 失败（Python 接受）

规则：Python 的 DataFrame 只要至少一行有该 key（或列被显式构造）就存在列，全部值为 `null/NaN` 仍可继续；Rust 的 `ak.rs:301-314 required_columns` 要求每个 key **至少一行非 null**，否则 `ProviderError("KeyError")`。

实测输入与结果：

| 输入（HTTP 200） | Python | Rust |
|---|---|---|
| fast news 行 `{"title": null, "summary":"s","showTime":"2026-09-16 08:00:00","code":"c1"}` | 1 item，`title="Untitled"`，raw `标题:null` | `AKShare stock_info_global_em failed (KeyError); no data available` |
| fast news 行 `showTime:null` | `items: []`，warnings 含 unknown + no-records | 同上 `failed (KeyError)` |
| fast news 行 `summary:null` | 1 item，`content` 回退为 title | 同上 `failed (KeyError)` |
| stock news 行（`code` 正常，`title:null`） | 1 item，`title="Untitled"`，raw `新闻标题:null` | `AKShare stock_news_em failed (KeyError); no data available` |
| research 行 `predictNextTwoYearEps:null`（其余齐全） | 1 item，raw 中 `2028-盈利预测-收益:null` | `AKShare stock_research_report_em failed (KeyError); no data available` |

同样适用于 fast news 的整列 null `摘要`、stock news 的整列 null `文章来源`、research 的任一预测/评级/行业列整列 null；也适用于所有行**缺 key** 与**显式 null** 的区分（Python 对缺 key 才 `KeyError`；Rust 两种都 `KeyError`）。**实测**（P5/P5b/P5c/P6b/P7 + Q5/Q5b/Q5c/Q6b/Q7）。建议 case：`fast_news_all_null_title`、`fast_news_all_null_showtime`、`fast_news_all_null_summary`、`stock_news_all_null_title`、`research_all_null_forecast`。

#### D5. 公告多代码且无 `A` 类 `ann_type`：Python 行错位，Rust 丢弃该行

- 输入：`total_hits=2`；page1：
  - AN001 `"多代码无A"`，`codes=[{stock_code:"600520",ann_type:"B"},{stock_code:"600521",ann_type:"C"}]`；
  - AN002 `"单代码"`，`codes=[{stock_code:"000001",ann_type:"A"}]`（`len(codes)==1`）。
- Python（真实 AKShare）：`temp_code_list` 不追加 AN001、追加 AN002，`pd.DataFrame(temp_code_list)` 只有 1 行，`concat(axis=1)` 按位置对齐 → AN001 得到 `代码=000001`、`网址=https://data.eastmoney.com/notices/detail/000001/AN001.html`；AN002 得到 `代码=null`、`网址=null`（2 条都返回）。
- Rust：直接 `continue` 跳过 AN001；只返回 AN002，`代码=000001`、`网址=.../000001/AN002.html`（1 条）。
- 若没有任何条目含可用代码，Python 在 `big_df["代码"]` 处 `KeyError`；Rust 全跳过→空→`KeyError`（同为 provider failure）。
- 这不是「更正确的实现」可以顺手改的：按 ADR-002 精确等价，需复刻 `temp_code_list` 位置对齐（或明确作为 known-diff 经用户同意）。**实测**（P8）。建议 case：`notice_multicode_without_a`。

#### D6. 公告页内任一条目 `columns` 缺失/空：Python 跳过整页，Rust 只跳过该条

- 输入：`total_hits=200`；page1 为 `[AN010(columns=[]), AN011(正常)]`；page2 为 `[AN012(正常)]`。
- Python：`[item["columns"][0] for item in page1]` 抛 `IndexError`，被 `except: continue` 捕获 → **整个 page1 被丢弃**；结果只有 page2 的 `AN012`（1 条）。
- Rust：AN010 单独 `continue`，AN011 保留 → 返回 `AN011` + `AN012`（2 条）。
- 若 page1 只有异常项、page2 正常，两者都只剩 page2（不显差异）；只要坏项和正常项同页就分叉。**实测**（P9）。建议 case：`notice_page_with_bad_columns`。

#### D7. 新闻 `code` 缺失/为 null：Python 给 null/`None.html` 或 provider 失败，Rust 虚构 `nan.html`

| 输入 | Python | Rust 当前 |
|---|---|---|
| stock news 单行 `code` 缺 key（另一行有 code） | 该行 `url=null`，raw `新闻链接:null` | 该行 `url="http://finance.eastmoney.com/a/nan.html"` |
| stock news 单行 `code:null`（另一行有 code） | 该行 `url=null`，raw `新闻链接:null` | 同上 `nan.html` |
| stock news 所有行缺 `code` key | `AKShare stock_news_em failed (KeyError); no data available` | 每行 `nan.html`（成功） |
| fast news 行 `code:null` | `url="https://finance.eastmoney.com/a/None.html"`（f-string 的 `None`，**不是** `nan`） | `url="https://finance.eastmoney.com/a/nan.html"` |
| fast news 所有行缺 `code` key | `AKShare stock_info_global_em failed (KeyError); no data available` | `nan.html`（成功） |
| research 行缺 `infoCode` key | `AKShare stock_research_report_em failed (KeyError); no data available` | 成功，`url="https://pdf.dfcfw.com/pdf/H3_nan_1.pdf"` |

原因：Python 的 `f-string`（fast news）把 `None`→`"None"`、缺失行 NaN→`"nan"`；`"str" + Series`（stock news）对 NaN/None 得 `NaN`（后变 `null`）；整列缺 key 在列选择/加法处 `KeyError`。Rust 一律 `unwrap_or("nan")` 拼字符串。**实测**（P6/P27/P26/P32 + Q5b/Q5c/Q6 + probe3 的 null code；Rust 的 P26/P27/P32 实测）。建议 case：`stock_news_missing_code`、`fast_news_null_code`、`fast_news_missing_code_key`、`research_missing_infocode`。

#### D8. Research raw 行的数字/字符串/JSON 语义

`get_research_reports` 的 `raw` 是公开输出；Python 经 `data._records(frame)`（`frame.to_json(orient="records", date_format="iso", force_ascii=False)` + `json.loads`）转换，Rust 逐字段 `numeric_or_null`/`string_or_null` 构造：

| 输入（单条/两条 report） | Python raw | Rust raw |
|---|---|---|
| `predictThisYearEps = 0.1234567890123` | `0.123456789`（pandas `to_json` 默认 `double_precision=10`，按小数位截断/舍入） | `0.1234567890123` |
| `count` 为 12 与 11.5 混列 | 整列 float64：`12.0`、`11.5` | `12`（Int）、`11.5` |
| `predictThisYearEps` 为 30 与 30.5 混列 | `30.0`、`30.5` | `30`、`30.5` |
| `stockCode: 600519`（数字） | `股票代码: 600519`（int） | `"600519"`（str） |
| `count: true`（bool） | `近一月个股研报数: true` | `1.0`（float） |
| `predictThisYearEps: 1e999`（或 `Infinity`，或字符串 `"1e999"`/`" Inf "` 经 coerce） | `2026-盈利预测-收益: null`（`to_json` 把非有限写 null） | `2026-盈利预测-收益: Infinity`（**非法严格 JSON**） |

原因：Python `_records` 的 `to_json` 默认 `double_precision=10`，且 `pd.to_numeric(errors="coerce")` 会做列 dtype 提升、非有限转 null；Rust 按 cell 保留 Int/Float，`numeric_or_null` 对非有限返回 `Float(inf)`，`qagent_core::PyJson::dumps()` 是 `allow_nan=True` 语义（输出 `Infinity`/`NaN`），只有 `canonical_dumps` 拒绝非有限。注意：`allow_nan=False` 的 Python 调用方会在 `json.dumps` 处报错；但原实现这里输出的是合法 null，Rust 直接产出非法 JSON token。

**实测**（P7b/P7c/P17/P19/P23 + Q7b/Q7c/P23）。建议 case：`research_mixed_numeric`、`research_precision`、`research_inf_raw`、`research_numeric_fields`。

#### D9. GBK 解码：Rust 接受 2,150 个 Python `gbk` 拒绝的字节对

- 范围：全部单字节 0x00–0xFF + 双字节 lead 0x81–0xFE × trail 0x40–0xFE（除 0x7F），共 24,196 个输入。
- 结果：21,919 两者都成功且 Unicode 码点一致；127 两者都拒绝；**2,150 个 Python 拒绝、Rust 接受**（如 `80` → Python `UnicodeDecodeError`，Rust U+20AC `€`；`a140` → Python 拒绝，Rust U+E4C6；`fefe` → Python 拒绝，Rust 接受）；无 Python 接受而 Rust 拒绝、无两者都接受但码点不同。
- 对 public 行为的影响：含 `0x80` 的 quotes 响应（哪怕在首字段/名称里）Python 整包 `ValueError: Tencent realtime quotes failed (UnicodeDecodeError)`；Rust 解成 `€` 后解析成功或 `partial_success`（P13/P15/P29）。
- `PORT-NOTES` 说「strict GBK via encoding_rs；Python gbk 只对少数 invalid/special 字节不同」——方向与规模都不符：`encoding_rs::GBK`（WHATWG GBK）是 Python CP936 `gbk` 的**超集**，不会在两个方向都严格。**实测**（fuzz + P13/P15/P29）。建议 case：`quotes_gbk_80`、`quotes_gbk_a140`、`quotes_gbk_fefe`。

#### D10. 容器为 `null` 时错误类型不同（Python 多为 TypeError/ValueError，Rust 全为 KeyError）

| 输入 | Python | Rust（实测/代码） |
|---|---|---|
| research 第 2 页 `data:null`（第 1 页正常） | 成功，返回第 1 页 item（null 页按空 DataFrame） | `AKShare stock_research_report_em failed (KeyError); no data available`（实测 P24） |
| fund `Data:null` | `AKShare fund_announcement_report_em failed (ValueError); no data available`（空 DataFrame 赋 8 列名） | `AKShare fund_announcement_report_em failed (KeyError); no data available`（实测 P30；Python probe4） |
| fast news `data:null` | `AKShare stock_info_global_em failed (TypeError); no data available` | 推断 `failed (KeyError)`（`get` 过滤 null） |
| stock news `result:null` | `AKShare stock_news_em failed (TypeError); no data available` | 推断 `failed (KeyError)` |
| notice `data:null` | `AKShare stock_individual_notice_report failed (TypeError); no data available` | 推断 `failed (KeyError)` |

**实测**（P24/P30 + probe4；fast/stock/notice 的 Rust 侧按 `get()` 过滤 JSON null 的代码路径推断）。建议 case：`research_page2_data_null`、`fund_data_null`、`news_null_containers`。

### 2.2 重要但默认数据未必触发（P1）

#### D11. `parse_history` 的检查顺序、空串数值、非午夜边界与日期边界文本

- 重复日期 + 非数字 token：Python 先 `apply(pd.to_numeric, errors="raise")` → `ValueError: Unable to parse string "NaN" at position 1`；Rust 先查重复 → `Invalid Tencent hfq OHLCV or date range`。
- 越界日期 + `"NaN"`：两侧都先报 `Unable to parse string "NaN" at position 1`（Python numeric 先；Rust 越界在 numeric 后/大 if 内）——此例一致；但「重复 + NaN」和「坏 start + NaN」顺序不同（坏 start + NaN：Python 数值错误；Rust 先 `parse_bound` 报 DateParseError）。
- 空串数值 `""`：对 Tencent `parse_history`，Python `to_numeric` → NaN，随后统一 `if` 判为 `Invalid Tencent hfq OHLCV or date range`；Rust `pandas_numeric_raise` 直接 `Unable to parse string "" at position 0`（`get_tencent_history` 会把两类 `ValueError` 都归一为 `unavailable or invalid`，所以只在直接调用 `parse_history` 可见）。对 AK `get_history`，经真实 HTTP 适配器时空串在 Python 是 coerce→null、在 Rust 是适配器→`Null`，最终都报 `Nonpositive, zero-volume, or nonfinite history`；仅当 `DataClient` 注入自定义 `AkSource` 直接回传字符串 `""` 时，Rust 才会报 `Unable to parse string "" at position 0`（P12c），这不是生产 `HttpAkSource` 路径。
- `start` 为非午夜时间如 `"2024-01-02 12:00:00"`：Python `pd.Timestamp(start)` 使 00:00 的 `2024-01-02` 小于 start → 拒绝为无效范围；Rust `parse_bound` 取日期部分，**接受**并返回数据。
- 边界解析与文本：Python `pd.Timestamp("bogus")` → `DateParseError: Unknown datetime string format, unable to parse: bogus`（**无** `, at position 0`），`"2024-13-01"` → `month must be in 1..12: 2024-13-01`；Rust 统一 `Unknown datetime string format, unable to parse: <x>, at position 0`（含 position，月/日错误被包成 Unknown format）。边界支持面也不同（`pd.Timestamp` 与 Rust `parse_bound` 是两套解析器）：
  - `"2024-W01-1"`：Python `pd.Timestamp` 拒绝（DateParseError）；Rust `parse_bound` 先走 `parse_py_date` 接受 ISO week 日期，返回数据成功（P31）。
  - `"2024/01/02"`：Python `pd.Timestamp` 接受；Rust 拒绝为 DateParseError（P31）。
  - `"2026-09-16+00:00"`：Python `pd.Timestamp` 拒绝（DateParseError）；Rust `parse_bound` 取日期 `2026-09-16`，随后因数据 2024 年越界报 `Invalid Tencent hfq OHLCV or date range`（P31）。
  - `"2024-W01"`：两侧都拒绝，但 Python 文案无 `, at position 0`，Rust 有（P31）。
- `parse_history` 对 `{"data":[]}` 的 AttributeError 消息与 D2 同。
- 注意：经 `get_tencent_history` 调用时 `start/end` 已由 `_date` 归一为 `YYYY-MM-DD`，因此上述多数只在直接调用公开 `parse_history` 时可见；但 Rust 把 `parse_history` 公开导出，属于 API 面。**实测**（P2/P3/P31 + probe2 Q3 + probe3 的 `pd.Timestamp`）。建议 case：`parse_history_duplicate_nan`、`parse_history_empty_numeric`、`parse_history_nonmidnight_bound`、`parse_history_bad_bound`。

#### D12. Notice 缺 key / 数字字段；Fund 短行与数字 RID

- 公告条目缺 `title` / `notice_date` / `art_code` key：
  - Python：分别因最终列选择/URL 拼接 `KeyError` → `AKShare stock_individual_notice_report failed (KeyError); no data available`。
  - Rust：成功；分别产出 `title="Untitled"`、`published_at=null`（并多一条 unknown-time warning）、`网址=".../nan.html"`。
  - 缺 `codes`/`columns` 单页时两侧都可能 `KeyError`；但 `columns` 混页见 D6。
- 公告 `stock_code`/`short_name` 为数字：Python 在 `url + big_df["代码"]` 抛 `UFuncTypeError` → `AKShare stock_individual_notice_report failed (UFuncTypeError); no data available`；Rust 把数字 `python_str` 成字符串成功，URL 用数字文本。
- Fund `Data` 某行只有 7 个 cell、另一行 8 个：Python `pd.DataFrame` 会把短行补 NaN 到 8 列并成功（短行 `报告ID:null`）；Rust 要求每行恰 8 个 → `AKShare fund_announcement_report_em failed (ValueError); no data available`。9 个 cell：两侧均 provider `ValueError`。
- Fund `报告ID` 为数字 123：Python raw `报告ID: 123`（int）；Rust `"123"`（str）。沪深公告 `代码`/`名称` 同理。
**实测**（P25/Q20/Q22b/Q22c/P20 + Rust P25/P20/P22/P30 等）。建议 case：`notice_missing_fields`、`notice_numeric_codes`、`fund_short_row`、`fund_numeric_id`。

#### D13. Stock news JSONP 尾随多字节字符触发 Rust 切片 panic；错误被包装成 ProviderError

- 输入：响应体 `jQuery35101792940631092459_1764599530165({})\u3000`（尾随 U+3000，或多字节中文/非 ASCII 空白）。
- Python：`strip(chars)` 后 `[:-1]` 按**字符**删最后一个码点 → `json.loads` 失败 → `AKShare stock_news_em failed (JSONDecodeError); no data available`。
- Rust：`ak.rs:456` `&trimmed[..trimmed.len()-1]` 按**字节**切片，落在多字节字符中 → worker 线程 panic；sender drop → `call_ak` 走 `Disconnected` → `AKShare stock_news_em failed (ProviderError); no data available`，stderr 有 panic（实测 P28）。
- 另外：正常尾随 `)\n` 两者都会失败（Rust 去掉 `\n` 留 `)`，Python 同）；`)\u3000` 才暴露 panic。Rust 用 `String::from_utf8` 严格 UTF-8 而 Python `curl_cffi.r.text` 按响应 charset 解码；压缩/编码不同也会分叉。
**实测**（P28）。建议 case：`stock_news_multibyte_tail`（并加 panic 安全测试；ADR-002 不应把 panic 当错误）。

#### D14. `_time` / `_date` 解析支持面差异

Python `_time` 基于 `datetime.fromisoformat(str(value).replace("Z","+00:00"))`（3.12 很宽松）；Rust 仅支持扩展 ISO 日期 + `T`/空格 + `HH:MM[:SS[.f]]` + `±HH[:MM]`/`Z`、无时区补 `+08:00`。实测：

| 值 | Python `_time` | Rust `parse_python_time` |
|---|---|---|
| `2026-09-16T08:00:00.1234567` | `2026-09-16T08:00:00.123456+08:00`（截断 6 位） | `None` |
| `2026-09-16T08:00:00,5` | `...T08:00:00.500000+08:00`（逗号小数） | `None` |
| `20260916T080000` | `2026-09-16T08:00:00+08:00`（basic） | `None` |
| `20260916` | `2026-09-16T00:00:00+08:00` | `None` |
| `2026-09-16T08:00:00+08:00:00` | `...T08:00:00+08:00`（秒级偏移被接受） | `None` |
| `2026-09-16T08:00:00z`（小写 z） | `None` | `2026-09-16T08:00:00+00:00`（**Rust 接受**） |
| `2026-09-16Z` | `2026-09-16T00:00:00+08:00`（Python 把 date+offset 解析成 naive！） | `2026-09-16T00:00:00+00:00` |
| `2026-09-16+00:00` | `2026-09-16T00:00:00+08:00`（同上） | `2026-09-16T00:00:00+00:00` |
| `2026-W01-1` / `2026-W01` | `2025-12-29T00:00:00+08:00` | `None` |
| 数值 `20260916` | `2026-09-16T00:00:00+08:00`（`str(value)`） | `None`（`python_str(Int)` 不匹配） |
| `2026-09-16 08:00` | `2026-09-16T08:00:00+08:00` | 同 |

`_date`（`date.fromisoformat`）：`2024-W01` / `2024W01` Python 接受（周一），Rust `parse_py_date` 要求带 weekday → `Invalid isoformat string`。这些形式真实数据源目前通常不会给（showTime/date 多为扩展 ISO），但 provider 格式变动或调用方传 basic/week 日期时会改变保留/丢弃、`published_at` 和排序。**实测**（P10 + probe2 Q10）。另外 `PyDateTime::parse_compact14` 接受 year `0000`（`days_in_month` 对 0 年），Python `strptime` 会拒绝（代码推断，边缘）；`parse_offset`/`isoformat` 不支持偏移秒（Python 可输出 `+05:30:30`），`PyDateTime` 的 `fold`/DST 语义需接线层先解析为 instant+固定偏移。

#### D15. `get_calendar` 直接返回非归一化/带时区日期（Python 放行，Rust 拒绝）

- 输入：`trade_date` 全为 `"2024-01-02T09:30:00", "2024-01-03T09:30:00"` 或全为 `"2024-01-02T00:00:00+08:00", ...`。
- Python `get_calendar`：只查 `has_duplicates`/`hasnans`，返回带时间/时区的 `DatetimeIndex`（不报错）。
- Rust `get_calendar`：`pandas_timestamp` 发现 `!midnight`/`tz_aware` → `ValueError("Invalid trading calendar")`。
- 下游 `get_etf_allocation` 里 `validate_calendar` 两者都会拒绝非午夜/带时区，最终都 `data_blocked` + warning `Invalid trading calendar`；所以影响主要是直接调用 `get_calendar` 的消费者（backtest/paper 等接线时）以及非午夜混合格式的错误文本（Python 可能是 pandas 格式推断的 `ValueError: time data ...`，Rust 是 `Invalid trading calendar`）。
- `trade_date` 全为整数 `20240102, 20240103`：Python `pd.to_datetime` 当 epoch ns → 返回 1970 非午夜 index；Rust 返回 `DateParseError("Unknown datetime string format, unable to parse: 20240102, at position 0")`。
- `2024/01/02`：Python `pd.to_datetime` 接受；Rust 拒绝（日期解析族）。
**实测**（P11 + probe2 Q11）。建议 case：`calendar_nonmidnight`、`calendar_tzaware`、`calendar_int_dates`。

#### D16. ETF 历史数值 token 与 `secid` 市场号

- 空串数值 `""`（开盘等字段）：经真实 HTTP 适配器，Python `to_numeric(coerce)` → NaN → `to_json` null → `get_history` 得 NaN → `Nonpositive...`；Rust adapter 把空串写成 `Null` → 同样走 NaN → `Nonpositive...`，**生产路径一致**。差异只出现在注入自定义 `AkSource` 直接返回 `""` 时（P12c vs Q12，见 D11）；Tencent `parse_history` 的 `""` 见 D11。
- `"1_0"`：Python adapter `to_numeric(coerce)` → NaN → null → `Nonpositive...`；Rust adapter `parse_python_float_text` 接受下划线 → 10.0 → `get_history` **成功**。**Python 实测 + Rust 代码推断**（probe5 + P17）。
- `" Inf "`/`"inf"`/`"1e999"`（kline）：Python coerce `" Inf "`→NaN、`"Infinity"`→inf、`"1e999"`→NaN，最后都被 finite 检查拒为 `Nonpositive...`；Rust `" Inf "`/`"inf"`/`"1e999"` 都解为 inf → 也在 `get_history` finite 检查被拒，**最终文案一致**（但 research raw 输出不同，见 D8）。
- `"Infinity"`/`"1e999"` 在 research 的 raw 差异见 D8。
- `secid`：AKShare `get_market_id` 对以 `0/1/2/3/5/6` 开头者按 `5/6→1`、其余 `0`，**其余（4/7/8/9）→1**；Rust `if starts_with(5|6) 1 else 0` → 4/7/8/9 用 `0.symbol`，与 Python 请求 `secid` 不同。`get_history` 只校验六位数字；对非池内代码（如 430xxx/8xxxxx/9xxxxx）会打到不同市场。**代码推断**，未在测试中覆盖。
- 行形状：Python `pd.DataFrame([item.split(",") ...])` 对变长行按最长行补 NaN；只要最长行 11 列就能通过列赋值（短行尾部为 null）。Rust 要求每行恰 11 段，混合 10/11 行时 Python 可能成功、Rust `failed (ValueError)`。**代码推断**，建议补 `history_ragged_rows`。
- 抓取日期格式：`pd.to_datetime(errors="coerce")` 接受 `YYYY/MM/DD` 等；Rust 只接受 ISO（与 D14/D15 同族）。

#### D17. Quotes 边角：全角数字代码、超大成交量、`format_quotes_for_llm` 重复保留

- 全角数字 `v_sh５１０３００="..."`：Python 正则 `\d` 是 Unicode 数字，匹配并把 `symbol` 设为 `"５１０３００"`（P14）；Rust `[0-9]` 仅 ASCII，跳过整行。
- 成交量 `1e40`：Python `int(float("1e40"))` 是任意精度大整数；Rust `number as i128` 饱和到 `i128::MAX`（`1e30` 两者一致）；负/小数 `-1.9` 都截为 `-1`。
- `format_quotes_for_llm` 直接调用：Python `sorted(requested)`/`sorted(missing)` 保留重复；Rust `sorted_unique` 去重（get_quotes 内部本来就 unique，故正常路径不触发）。P21：Python `requested=["510300","510300"]`、`missing=["510500","510500"]`；Rust 各剩一个。
- 响应超过 16 MiB：Python 无上限；Rust `TransportError("TooLarge")` → `Tencent realtime quotes failed (TooLarge)`。**代码推断**。
**实测**（P14/P21）。建议 case：`quotes_fullwidth_code`、`quotes_volume_huge`、`format_quotes_dupes`。

#### D18. `_fetch_tencent_daily`（legacy 内部入口）

- body 为 `[]`：Python `payload.get` → `AttributeError: 'list' object has no attribute 'get'`（未捕获，直接抛出）；Rust 返回 `ValueError("Tencent adjusted daily history unavailable; unadjusted fallback is forbidden")`。
- 响应无 16 MiB 上限 vs Python 无上限；非 2xx/HTTPError 两侧都是 `failed (HTTPError)`；非 list 行如 `"abcdef"` 两侧都跳过并保留后续有效行（P16 一致）。无生产调用方，风险低。
**实测**（P16/P16b）。

### 2.3 边角/低风险（P2）

- **`screen_etfs` 自定义 `MarketData` 边界**（真实 `DataClient` 不触发）：Python `result["missing"] = sorted(quotes.get("missing", []))` 会排序；Rust 直接透传 `quotes.missing`。Python `quotes.get("source", default)` 在 key 存在且为空串时保留空串；Rust 空串视为缺失改用 `QUOTE_SOURCE`。Python `format_quotes_for_llm` 重复语义见 D17。
- **`get_etf_allocation` 的 `now` 类型/警告**：Python `now` 为 naive/非 datetime/utcoffset None → 结果 `data_blocked`，warning `now must be a timezone-aware datetime`；Rust `Option<PyDateTime>` 都是 aware，无法表达，必须在接线层拒绝。`bool`/非 int 的 `limit`/`days` 同理。
- **`get_news`/`get_quotes` 等动态类型**：原 Python `type(limit) is int` 拒绝 `True`/`3.0`；Rust `i64` 签名不表达。`symbols` 非 list、`keyword` 非 str、`days` bool 等同样。
- **`get_history`/`parse_history` 整数列 JSON**：若 provider 行全部为整数字符串/整数（无小数），Python 列 dtype 为 int64，`to_numpy().tolist()` 输出 JSON 整数；Rust `DailyFrame` 全 f64，输出 `.0`（P12b）。真实 K 线通常 OHLC 浮点、成交量整数，`to_numpy()` 混合 dtype 会提升为 float64，因而实际多数量输出一致；但全整数合成/异常数据会差。`get_history` 的 `frame.to_json` 不经过 `_records`，不涉及 double_precision。
- **`get_calendar`/`get_history` 的 provider 日期为数值/int**：Rust `pandas_timestamp` 非字符串直接 DateParseError；Python `pd.Timestamp`/`to_datetime` 会当 epoch ns（P11/P12 的 int case）。
- **`_records` 的 `to_json` 对 notice/fund 的日期/字符串**：日期格式 `YYYY-MM-DDT00:00:00.000` 两侧标准 ISO 一致；若 provider 给 `2026/06/30`、`20260630`、带时区等，Python `pd.to_datetime(...).dt.date` 可解析/转换，Rust `coerce_date_cell` 只认日期前缀 ISO → 变成 null/`published_at=null`（D14/D15 同族）。
- **`get_research_reports` `currentYear` 类型**：Python `f"{current_year}-..."`/`current_year+1` 对 float/字符串会得到 `"2026.0-..."` 或 TypeError；Rust `int_field` 截断/解析为 i64，列名/`endTime` 可能不同（代码推断）。
- **`parse_history` 公开签名**：Rust 增加显式 `fetched_at` 参数；Python 内部用 `_now()`。接线时若直接从 `parse_history` 拿 attrs，必须传入与 data 层一致的时钟，否则 `attrs.fetched_at` 不同。
- **`PyDateTime::isoformat` 偏移秒**：Python `datetime.isoformat()` 支持 `±HH:MM:SS`；Rust 固定 `±HH:MM`（`parse_offset` 也不收秒级偏移），极端固定偏移（历史时区/自定义 tzinfo）会不同；市场时区固定 +08:00，正常路径无影响。
- **`PyDateTime::parse_compact14` year 0000**：Rust 允许 year 0（`days_in_month(0,..)`），Python `strptime` 拒绝 → Rust 产生 `0000-01-01` 而 Python None（代码推断，Tencent 正常不会给）。
- **严格 JSON token**：Python `json.loads` 接受 `NaN`/`Infinity`/`-Infinity`（`requests.json()`/`json.loads` 默认）；`serde_json` 解析会直接失败。若 provider JSON 出现非标准 token，Python 可继续、Rust 变 provider `JSONDecodeError`（代码推断；与 D8 的 raw 输出方向相反）。
- **`decode_calendar_response` 严格 UTF-8**：Python `requests.text` 按响应 charset/检测解码；Rust `from_utf8` 失败 → `UnicodeDecodeError` provider。Sina payload 为 ASCII 时相同；若响应带非 UTF-8 注释/编码不同会分叉（未 fuzz）。
- **`decode_trade_dates` malformed**：空 payload/`s>1`/dispatch≠139 → Rust `ValueError`；JS 对 `s>1`/dispatch 回退 `[]` 后 pandas 赋值也 `ValueError`（一致）；非字母表字符 JS `indexOf(-1)` 可能解出垃圾而非显式 ValueError，Rust 显式 `ValueError`；truncated payload 两侧行为未系统 fuzz（本次只证明有效 payload 318/318 一致）。**代码推断 + 有效 fuzz**。

## 3. 网络 / SSRF / 代理 / TLS / 超时 / 字节上限（重点，均未在测试中覆盖）

`transport.rs` 的 `ReqwestTransport` 没有任何测试执行；`tests` 全部注入 `ScriptedTransport`。以下按已锁定的 `reqwest 0.12.28` 特性与源码核对，**未做 live 探测**：

1. **代理**：`Cargo.toml` 用 `default-features=false` + `rustls-tls`/`blocking`。`reqwest` 的 `system-proxy` 默认特性被关闭；`hyper-util` 的 `from_env()` 仍读取 `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`/`NO_PROXY`（大小写），但**不读取 Windows 系统代理/注册表/PAC**（`client-proxy-system` 未启用）。原 Python `urllib`/`requests` 在 Windows 上会通过 `urllib.request.getproxies()` 读系统代理解析；若本机按系统代理联网（本仓库文档记录过 ProxyError），Rust 侧会直连，可能失败、绕过既定出口或行为不同。建议：生产接线前明确代理来源，给 `ReqwestTransport` 增加可配置 `.proxy()`/`.no_proxy()` 或检测 env；`with_endpoints` 不应作为生产代理配置。
2. **TLS/CA**：`rustls-tls = rustls-tls-webpki-roots`，使用 `webpki-roots` 内置 Mozilla 根，**不使用系统证书库**（`rustls-tls-native-roots` 未启用）。Python `urllib`（Tencent）用系统/OpenSSL 信任库；`requests`（多数 AKShare）用 certifi；`curl_cffi`（stock_news）用自带 CA。企业代理 MITM/自签根证书在 Windows 系统库可信时，Python urllib 可通、Rust 会 TLS 握手失败；公共证书正常。TLS 校验默认开启（不关闭 verify），无证书 pinning（与原实现一致但冒风险）。TLS 错误映射：AKShare 侧 Python `requests` 抛 `SSLError`（provider 文本 `failed (SSLError)`），Rust `is_connect` 映射 `URLError`→`ConnectionError`；Tencent `urlopen` 抛 `URLError` 包装，Rust 可能 `ConnectionError`/`URLError`，错误类型文本可能不同。
3. **重定向**：`ReqwestTransport` 用 `Client::builder()` 默认重定向策略（最多 10 次），**没有主机/协议 allow-list，也未禁止跨域重定向**；`http_get` 对最终 2xx 才检查，中间 3xx 自动跟随。原始端点固定，但 `http://api.fund.eastmoney.com/f10/JJGG` 是明文；若该端点/网络被劫持可 302 到任意内网/外部主机（SSRF/数据污染面），且 UA/Referer 会被转发。`market-data.md` 的实现建议明确提到「禁止跨域重定向」，实现未落实。Python `requests` 默认 30 次、`urllib` 10 次；11–30 次链式重定向会 Python 成功、Rust 失败。建议显式 `redirect::Policy::custom` 只允许同一/白名单主机（或禁跳转，按需处理 fund http→https），并记录 3xx 最终目标。
4. **超时语义**：`reqwest` `.timeout(request.timeout)` 是**整请求总时限**（DNS+连接+TLS+响应体）；Python `urlopen(timeout=5)`/`requests.get(timeout=15)` 是**连接/每次读取**时限，无总时限。慢速滴流（每读 <5s）下 Python 可远超 5s（Tencent 无外层 `_call` 时限，可能无限拖），Rust 5s 总超时。AK 的 `fund_etf_hist_em` 15s：Python 抛 `ReadTimeout`/`ConnectTimeout`（provider 文本 `failed (ReadTimeout)`），Rust 映射 `TimeoutError`（`failed (TimeoutError)`）——类型名不同。其余 AK 端点 Python 无请求 timeout，仅 `_call` 30s 外层；Rust 每请求 30s + 外层 30s，传输层若先到 30s 可能把外层 `TimeoutError("AKShare x exceeded 30s")` 变成 provider failure `AKShare x failed (TimeoutError); no data available`，存在竞态。`DataClient::call_timeout` 与 `HttpAkSource::call_timeout`/`quote_timeout` 是分开的配置；`with_timeouts` 不会同步更新已构造的 `HttpAkSource`，接线时须同时设置（测试只调前者）。建议为来源分别设 connect/read/total 并明确映射。
5. **重试**：当前特性不含 `http2`/`http3`，reqwest 默认 retry 分类器 `ProtocolNacks` 的 `is_retryable_error` 仅在 h2/h3 错误下返回 true，故当前构建实际不重试；但若后续给 reqwest 开启 `http2`/`http3`，默认会对 GOAWAY/REFUSED_STREAM 最多重试 2 次，违背「单次请求、不重试」。建议在 `Client::builder()` 显式 `.retry(reqwest::retry::never())` 或禁用 h2 并加测试。
6. **字节上限**：`AK_MAX_BYTES = 8 MiB`（每个 AK 响应）、quotes `16 MiB`、Tencent hfq `2,000,000`（正确）、legacy daily `16 MiB`。Python 侧只有 hfq 的 2M 上限；AK 单页响应（尤其 research `pageSize=5000`）若 >8 MiB，Python 可解析、Rust 直接 `TooLarge`→provider failure；quotes/daily 同理。另 `http_get` 先读 body 再看 status，非 2xx 且 body 超限时 Rust 报 `TooLarge` 而 Python `urlopen` 先抛 `HTTPError`。上限是安全改进但属行为差异，应作为 known-diff 明确并经用户确认。
7. **非 2xx 语义**：AKShare 的 `requests.get` 多数不 `raise_for_status`，直接 `.json()`；若 4xx/5xx 返回 JSON（带 data/空 data），Python 可能正常返回/空数据；Rust `http_get` 一律 `HTTPError` → provider `failed (HTTPError)`。这是 `PORT-NOTES` 承认的有意差异，但会影响真实错误/限流页面（例如 429 JSON）。Tencent 的 `urlopen` 对非 2xx 抛 `HTTPError`，Rust 一致（映射 `failed (HTTPError)`），但 hfq/quote 的超限/状态顺序仍如 D1。
8. **压缩/HTTP 版本/Header**：
   - reqwest 未启 `gzip`/`brotli`/`deflate`/`zstd`，不会发送 `Accept-Encoding`，期望 identity；若服务器仍压缩（或以后启用特性但未配解压）会按原始字节解析失败。Python `requests` 自动发 `gzip, deflate` 并解压；`curl_cffi` 发 `gzip, deflate, br, zstd` 并解压。
   - `http2` 默认特性关闭，仅 HTTP/1.1；`curl_cffi`（stock_news）可能用 HTTP/2/浏览器指纹，是否可达未验证。
   - 除 Tencent/stock_news/fund 外，Rust 不带 UA；Python `requests` 会带 `python-requests/x`。`stock_news` Rust 只带 Chrome142 UA、Referer、`accept: */*`；Python `curl_cffi` 还带 `accept-language`、`accept-encoding`、`cookie`（一次性）、`sec-ch-ua*`、`connection`、`host`、`pragma`、`cache-control` 等。反爬/风控下可达性未验证；不得在源码硬编码过期 Cookie（当前未做，正确）。
   - 无显式 `cache-control`/`pragma` 等；无 `User-Agent` 可能被某些 Eastmoney 端点区别对待。
9. **SSRF 面**：正常路径 URL 固定且参数经编码（keyword 只是 query JSON，不进入 host/path；symbol 仅六位数字），直接注入 host 不可行；风险在 3xx 重定向、`Endpoints::with_endpoints` 公共测试钩子被误用、DNS rebinding/内网 IP 不校验。若接线层把用户输入传给 `with_endpoints` 或允许代理返回任意重定向，需加 host/scheme 白名单（并拒绝私网/环回/链路本地 IP）与重定向次数上限。
10. **TLS 校验/证书固定**：默认开启证书与主机名校验（好）；`rustls` 不读 `SSL_CERT_FILE`/`REQUESTS_CA_BUNDLE` 等 Python 习惯配置；部署证书/代理需显式配置 root store。`fund` 的 `http://` 明文是原实现行为，Rust 保留；明文下代理/中间人可篡改公告/汇率等数据，风险与原实现相同，不因移植消除。

## 4. 动态参数、时间/时区、随机、线程

- **动态端点参数**：
  - `stock_research_report_em` 的 `endTime`：Python AKShare 用 `datetime.datetime.now().year + 1`（**宿主本地时区**）每次调用生成；Rust 用注入 `Clock` 的 UTC 转 `+08:00` 年份。在 12-31 UTC 晚间或宿主非 +08:00 时年份不同（如 UTC 2026-12-31 20:00 是上海 2027，Python UTC 宿主给 2027、Rust 给 2028；上海宿主两者一致）。差分不比较 URL，故未暴露；`http_adapter_test` 用 FixedClock 2026 硬编码 2027。接线要确认运行环境 TZ 或统一语义。
  - `fund_announcement_report_em` 的 `_`：Python `round(time.time()*1000)`（系统 wall clock，Python round 半偶/四舍五入）；Rust `epoch_millis()` 用注入 Clock 的 `instant_micros()/1000` 截断（最多差 1ms）。若测试/生产对 `_` 缓存键敏感会有差异；当前测试只断言前缀。研究 `currentYear` 响应字段优先于时钟；FIXED。
  - `stock_news_em` 的 `cb`/`_` 是固定常量；`req_trace` 固定；与 Python 一致。
  - `notice` 的 `begin_time/end_time` 保持 Python 的 `YYYYMMDD`（未改为 `YYYY-MM-DD`）；live 是否被服务端接受仍未验证（market-data.md 的未验证点）。
- **时间/时区**：市场时区固定 `+08:00`，`_now`/`fetched_at` UTC，`DateTime` 固定偏移模型；`MARKET_OFFSET` 计算与 Python `timezone(timedelta(hours=8))` 一致。差异点见 D14/D15；`now` 的 DST/fold 需接线先转固定偏移 instant（`PyDateTime` 不携带 tz 规则）。多次调用 `_now()`（`fetched_at`、`today`、报价 stale 检查、`get_quotes` 的 `_now`）在真实时钟跨日/跨秒时可能取不同值；与原 Python 一样非原子，但测试必须用固定 Clock（现有 differential 已固定）。
- **随机**：数据层无随机数；`req_trace`/`cb`/`_` 均为固定常量（除 fund 的 `_` 来自时钟）。`allocation` 并发结果按 BTreeMap 排序，无随机顺序。
- **线程**：
  - `_call`：Python 启动 daemon 线程再 `join(30)`；超时抛 `TimeoutError`，迟到结果丢弃。Rust `std::thread::spawn` + `mpsc::recv_timeout`，超时后线程 detached（迟到结果发到已丢弃 receiver 即丢弃）；与 Python 同构。区别：worker panic 时 Rust sender 先 drop → `Disconnected` → `ProviderError` 文本 `failed (ProviderError)`，而 Python 会把 `AttributeError`/`ValueError` 等按类型名上报；D13 已实测一条 panic 路径。`Bridge` 未设线程栈大小/名称；`CALL_TIMEOUT` 用 `Duration` 而非 Python 可改的全局 float，超时文案对整数/小数格式化已对齐（0.05s 实测一致）。
  - `get_etf_allocation`：Python `ThreadPoolExecutor(max_workers=4)`；Rust 手工 4 个 scoped 线程 + `VecDeque` 队列，结果 BTreeMap。每个 `get_history` 又经 `call_ak` 再 spawn 一个线程，故峰值约 8 线程，Python 也是 4 worker × 1 `_call` 线程，结构相同。失败符号 `missing`/warnings 排序一致；Python `as_completed` 顺序不影响输出。差异：Rust 若 worker 线程 panic，`thread::scope` 会把 panic 传回调用者（不会转成 `failed[symbol]` 类型名）；自定义 `MarketData` 实现不应 panic。`screen_etfs` 只捕获 `ValueError`/`TimeoutError` 类错误转 `partial_success`，其他 `Err` 上抛；与 Python 抛异常一致（类型名由 Rust `DataError` 决定，见 D18/适配器错误类型差异）。
  - `Clock` 注入：`SystemClock` 的 `SystemTime` 精度截到微秒（与 Python `datetime.now` 微秒一致）；`FixedClock` 用于测试；`HttpAkSource` 也持有自己的 `clock`，接线时不要让 `DataClient` 与 `HttpAkSource` 使用不同的 clock（否则研究 `endTime`、fund `_` 与 `fetched_at` 会来自两个时钟）。
- **`_safe`**、`_records` 等内部函数按需实现；`_safe` 原实现未使用。

## 5. `allocation` / `screen` 专项

- 已确认可信：60 日窗口、`LOOKBACK=60`/`TOP_K=2`/`0.99`、`W-FRI` 周信号（含短周/非交易日剔除）、`calendar[position-60:last_completed+1]` 的 `expected`、同源 `hfq` 检查、`attrs.adjust` 语义、4 并发、失败集合排序、`data_blocked` 字段（`missing` 排序、warnings `"{symbol}: {err}"`、`target_weights={}`、`cash_weight=null`、`snapshot_id=null`）、逐行字段顺序、rank/weight 插入顺序、`cash_weight = 1 - sum` 的 f64 顺序、snapshot 字段顺序/日期/calendar 切片/prices 顺序、规范 JSON 与 SHA-256、`screen_etfs` 的 `method`/`evaluated`/过滤/报价合入/`partial_success`/`no_selection`——28 例差分中 11 例相关（7 个 alloc + 4 个 screen）全部字节一致；`qagent-core` 的实现与 `strategy.py` 逐行对照未发现新差异。
- 未验证/风险点：
  1. **未做真实 `DataClient`+allocation 端到端差分**：差分 patch 了 `get_calendar`/`get_history`/`get_quotes`，没有从 HTTP fixture → `HistoryFrame` → `validate_frame` → snapshot 的联动路径；若适配器行映射/类型在真实响应上出错（D3/D4/D16 等），allocation 会直接 `data_blocked` 或 warning 文本不同，现有 case 不会发现。
  2. **`get_history` 的 adjust 缺失/类型**：原 Python `frame.attrs.get("adjust","hfq")` 对无 `adjust` 的 attrs 默认 `hfq`；Rust `HistoryFrame.attrs.adjust` 是必填 String，无「缺省 hfq」的表示（接线代码若自己构造 frame 需填 `"hfq"`）。真实 `DataClient` 总填，故仅自定义 MarketData 边界。
  3. **`now` 的 naive/非 datetime 路径**（原 Python 会 data_blocked + warning）不可表达（见 P2）。
  4. **`screen_etfs` custom `MarketData`**：`missing` 不排序/不去重、空 `source` 回退差异（P2）；真实 `DataClient` 下 `missing` 已排序且 source 非空，故正常路径一致。
  5. **`get_etf_allocation` 的失败错误类型**：D3/D10/D12 等适配器错误类型与原 Python 不同时，`warnings` 中 `"{symbol}: {err}"` 会从例如 `KeyError`/`TypeError` 变成 `AKShare ... failed (KeyError); no data available` 等，whole result 文本会不同（如果失败发生在 `get_history` 内，`_call` 的 wrapper 文案会被带入 warning；Python 原实现同样经 `_call`，但适配器发起的 provider 错误类/文本要一致才等价）。这属于上游错误映射问题的下游表现。
  6. **同分/tie、长节假日跨周、跨年/时区边界、自定义 `now` 时区偏移**：差分只覆盖 `2026-09-21/23`、短周、正常 bdays；未单独 fuzz 这些。代码审阅未见问题，但建议补 `alloc_tie_scores`、`alloc_long_holiday`、`alloc_utc_date_boundary` 三个 case。
  7. **`snapshot` 非有限**：`validate_frame` 的 finite 检查在 Rust `validate_frame`/`rank_momentum` 都做；`canonical_dumps` 再拒绝，正常不产出 `NaN`/`Infinity`。但 `AllocationResult::to_json()` 通过 `PyJson::dumps`（allow_nan=True）——如果未来有人在 validate 之前塞入非有限值（如新的 `MarketData`），会输出非法 token 而不是报错；建议在 `AllocationResult::to_json`/hash 路径保持 canonical 拒绝。
  8. **线程/并发测试缺失**：没有测试断言最大 4 个并发、失败发生在不同完成顺序、超时后晚到结果丢弃对 allocation 的影响；仅代码审阅确认。
  9. **`screen_etfs` 默认 `limit=3`** 与 `get_etf_allocation` 默认 `now=None`、`get_history` 默认 `adjust="hfq"` 等 Python 默认值在 Rust 签名中改为必填/显式；接线处必须补默认，否则调用面不等价。

## 6. 未覆盖清单（不要声称已验证）

- 7 个 AKShare 端点 + Tencent 2 个端点的**实时可用性、字段当前 schema/单位、反爬、Cookie/指纹、HTTP/2、压缩、重定向、TLS/CA、代理、限流/错误页**；`begin_time/end_time` `YYYYMMDD` 是否被上游接受、research `pageSize=5000` 是否服务端截断、fund `http` 行为、Sina packed payload 当前版本/覆盖范围、Tencent 字段含义/单位。
- 真实录制字节（repo 内 fixture 全部合成）；真实响应中 null/缺 key/数字类型/短行/GBK 非法字节/>2MB/>8MB 等形状；本报告用人工构造输入 + 本地 mock 覆盖。
- `ReqwestTransport` 真实 socket 行为（无单测）；`ScriptedTransport` 自己实现了上限/错误，不能代表 reqwest。
- malformed 日历 payload（非法 base64、截断、其他 dispatch/version、非 UTF-8）的完整 fuzz；本审只对有效 payload 做了 318 例对拍。
- 原 Python 与 `akshare 1.18.96` 的所有 pandas 版本相关边缘（dtype 提升、`to_json double_precision`、混合格式推断、`NaT`、`tz-aware` 比较）；本机 pandas 2.3.3、Python 3.12.10。
- 原 Python 的动态实参类型（bool/float/None/naive now/非 list/非 str/list 元素等）；`_call` 的未知 API 名动态路径；`CALL_TIMEOUT` 非整数秒时的文本；负/零 timeout。
- allocation 与 `DataClient` 的联动、Rust→`store` 写入/互读、`screen_etfs` 自定义 `MarketData` 的异常类型/排序边界、`format_quotes_for_llm` 重复入参、thread panic/超时迟到结果。
- JSONP 尾随空白/多字节、非 UTF-8/压缩响应、provider JSON 中 `NaN`/`Infinity` token；`stock_news_em` 中文关键词时的 `Referer` 头编码（Python `curl_cffi`/Rust `HeaderValue` 行为都未验证）。
- `get_etf_allocation` 的 `now` 带 DST/ZoneInfo/fold、`PyDateTime` 偏移秒、历史时区。
- `parse_history` 公开 API 的全部错误路径（本次新增 5 类）；`parse_py_date` 的 week-only/边界年份。
- 所有 `PORT-NOTES` 中「Not covered / deliberate boundaries」列出的内容（live probe、app/CLI wiring、store 互写、pandas dtype 等）；本审确认其中部分描述与实际代码不完全一致（见 §2/§3）。

## 7. 建议新增 case（按测试位置）

### 7.1 `tests/differential.py`（保持原 Python 输出为 golden，不改录制）

建议新增（每条都应与原 Python 对拍，不重录旧行）：

1. `tencent_hfq_oversize`：2,000,001 字节响应；当前会 mismatch（D1）。
2. `tencent_hfq_non_object`：`null`/`[]`/`"x"`；当前 mismatch（D2）。
3. `history_data_null`、`history_data_foo`、`history_klines_str`、`history_klines_obj`（D3）。
4. `history_tzaware_dates`、`history_int_rows`、`history_ragged_rows`（D15/D16/P2）；空串数值只在自定义 `AkSource` 边界（放 `data_test`），真实 HTTP 适配器两侧最终一致。
5. `fast_news_all_null_title`、`fast_news_all_null_showtime`、`fast_news_all_null_summary`、`fast_news_null_code`、`fast_news_missing_code_key`（D4/D7）。
6. `stock_news_all_null_title`、`stock_news_missing_code`、`stock_news_null_code`、`stock_news_multibyte_tail`（D4/D7/D13）。
7. `notice_multicode_without_a`、`notice_page_with_bad_columns`、`notice_missing_fields`、`notice_numeric_codes`（D5/D6/D12）。
8. `research_all_null_forecast`、`research_mixed_numeric`、`research_precision`、`research_inf_raw`、`research_numeric_fields`、`research_page2_data_null`、`research_missing_infocode`、`research_total_page_zero`（D4/D7/D8/D10）。
9. `fund_short_row`、`fund_data_null`、`fund_numeric_id`、`fund_short_row_padded`（D10/D12）。
10. `parse_history_duplicate_nan`、`parse_history_empty_numeric`、`parse_history_nonmidnight_bound`、`parse_history_bad_bound`（D11）。
11. `quotes_gbk_80`、`quotes_gbk_a140`、`quotes_gbk_fefe`、`quotes_fullwidth_code`、`quotes_volume_1e40`（D9/D17）。
12. `format_quotes_dupes`、`screen_custom_missing_order`、`screen_custom_empty_source`（D17/P2）。
13. `calendar_nonmidnight`、`calendar_tzaware`、`calendar_int_dates`、`calendar_week_only`（D14/D15）。
14. `utils_time_basic`、`utils_time_fraction7`、`utils_time_comma`、`utils_time_lowercase_z`、`utils_time_date_offset`、`utils_date_weekonly`（D14）。

### 7.2 `tests/http_adapter_test.rs`

- `tencent_hfq_oversize_bytes_maps_to_unavailable`：断言 2,000,001 字节 → `unavailable or invalid`（D1），不要只断言 `max_bytes == Some(2_000_000)`。
- `http_requests_match_python_prepared_urls`：用一个离线脚本把原 AKShare 各接口的 `requests.PreparedRequest.url`/headers 与 `HttpAkSource` 录制的 `RecordedRequest` 对比；至少覆盖 research `endTime`（跨年/非 +08 TZ）、fund `_`、stock_news `param` 精确文本、notice `begin_time` 格式、etf `secid`（含 4/7/8/9 开头代码）。
- `non_2xx`：AK 端点 404/429 返回合法 JSON 时 Python 解析 vs Rust `HTTPError`；单独记录为 known-diff 或改语义。
- `redirect`/`proxy`/`tls`/`timeout`：若 `ReqwestTransport` 将来允许测试基址/代理，应加本地 wiremock/本地 TCP 测试：3xx 超限、跨域重定向拒绝/允许、gzip 响应（若启用解压）、慢读、总超时 vs 分读、连接失败/超时错误名；否则至少加 `#[ignore]` 的 opt-in live 探测。
- `routes`: `get_history` `data:null`/`klines:null`/`klines:"abc"`、`0x80` quote、全角代码、research inf raw 等（部分也可放 `data_test`/differential）。
- `stock_news_em` multibyte tail 不 panic（D13）。

### 7.3 `tests/data_test.rs`

- 所有 D1–D17 的单元级断言（尤其 `required_columns`、null 容器、notice 多代码/空 columns、GBK 0x80、research raw 精确类型/精度/Infinity、`parse_history` 顺序/边界）。
- `get_calendar` 非午夜/时区直接行为（D15）。
- `parse_history` 公开 API 的 `fetched_at` 参数和边界文本（D11）。
- allocation：`alloc_tie_scores`、`alloc_long_holiday`、`alloc_utc_date_boundary`、`DataClient` 联动 end-to-end（若有 fixture）。

### 7.4 不应做的事

- 不要为了让上述 case 变绿而修改原 Python、fixtures 或 golden；这些差异按 ADR-002 属于实现缺口或需用户批准的 known-diff。若决定不复刻 Python 的 bug（D5/D6）或有意改语义（D1/D4/D8/D9），应在 `MAP.md`/PORT-NOTES 逐项列出并获用户同意，而不是悄悄重录。

## 8. 接线建议（最终）

1. **先修 P0**：D1、D2、D3、D4、D5、D6、D7、D8、D9、D10。优先级最高：D8（非法 JSON `Infinity`）、D4（真实 null 字段导致整次失败）、D5/D6（公告错位/漏页）、D7（虚构 URL）、D9（GBK 多接受 2,150 对）、D1-D3（错误文本/错误族）。
2. **保持 golden 来源为原 Python**：新增 case 后由 `differential.py --write-golden` 只在确认原 Python 输出正确后刷新；不要改旧录制。D5/D6 若认为原实现 bug 不应复刻，走 known-diff 审批。
3. **网络 preflight 通过前不要宣称生产可用**：`ReqwestTransport` 无测试、无 live probe；至少做一次 opt-in 探测，保存原始字节到仓库外/忽略目录，核对：7 个 AK 端点 + Tencent quote/hfq 的当前响应；代理 env vs 系统代理；CA/企业代理；fund http 重定向；stock_news 在无 Cookie 的普通 reqwest 下是否可达；gzip/br 响应；超时/非 2xx；字节上限。
4. **明确代理/TLS/重定向策略**：建议给 `ReqwestTransport` 增加显式 proxy 配置（读取系统代理/env 的选项）、CA 配置、重定向白名单/禁跨域；至少把「Windows 系统代理不生效」列为运行前置条件并在 CLI/文档中说明。若按原环境依赖系统代理，当前实现应视为不可用。
5. **对齐错误映射与上限**：`ReadTimeout`/`ConnectTimeout`/`SSLError`/`HTTPError`/`TooLarge` 与 Python `requests`/`urllib` 的实际类型名逐项映射；8/16 MiB 上限、非 2xx 行为写成 known-diff 并获用户确认；`HttpAkSource`/`DataClient` 两套超时同步配置。
6. **接线层职责**：提供 Python 默认参数（`get_news` keyword/days/limit、`get_history` adjust、`get_disclosures` kind/start/end/limit、`get_research_reports` limit、`screen_etfs` limit=3、`get_etf_allocation` now=None）；在构造 `PyDateTime` 前校验 `now` 是 timezone-aware datetime；用同一 `Clock` 喂 `DataClient` 和 `HttpAkSource`；`get_news` 的 `days`/`limit` 等校验非 bool/int 类型；决定是否在接线处把 `get_history` 的 `secid` 市场号修正/保持原样。
7. **验收**：修完后重跑 `cargo test`（含新增 case）、`fmt/clippy`、`differential.py`（28+new 全 ok、golden 不丢旧行）、opt-in live probe 报告；再按 ADR-005 决定是否从 Python 回退切换。此次复审不把任何差异标为“已接受”。

## 9. 复现材料（仓库外临时文件，未提交）

- Python：`C:\Users\29185\AppData\Local\Temp\qdata-review\probe.py`、`probe2.py`、`probe3.py`、`probe4.py`、`probe5.py`、`p29.py`；运行：`cd <repo>; $env:PYTHONPATH='src'; .venv\Scripts\python.exe <path>`。
- Rust harness：`C:\Users\29185\AppData\Local\Temp\qdata-review\harness`（`cargo build --offline` 后运行 `qdata-review-harness.exe all|cal <file>|gbk <file>`；只依赖 `qagent-data` path、`serde_json`、`serde`、`encoding_rs`；`target` 在临时目录，不写仓库）。
- fuzz：`C:\Users\29185\AppData\Local\Temp\qdata-review\fuzz.py`（日历编码器 + JS oracle + Rust `cal`；GBK 24,196 输入对比；分析 `gbk_analyze.py`）。
- 复现时所有 Python 侧都 mock 了 `requests.get` / `urlopen` / `_call` 或 `_now`，无网络请求；`get_calendar` 的 JS oracle 用 `.venv` 的 `py_mini_racer` + `akshare.stock.cons.hk_js_decode`；Rust 侧只读调用公共 API。仓库内唯一新增文件为本报告。
