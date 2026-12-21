# `rust/qagent-data` 复审问题修复记录（对照 `REVIEW.md`，2026-12-20）

> 第二轮复审 `REVIEW-2.md` 的修复与剩余项见 [`REVIEW-2-FIXES.md`](REVIEW-2-FIXES.md)
> （2026-12-21；当前 92 差分 case / 54 测试；下文 §3 的部分“仍未修”已在第二轮修掉，
> 以 REVIEW-2-FIXES.md 为准）。

范围：`REVIEW.md` §2/§3/§5 的 P0/P1/P2 差异。原 Python 未改，`REVIEW.md` 未改，未 commit/push；
`rust/MAP.md` 未改；未做真实联网探测；未改其他 crate。`qagent-backtest` 的临时
`reqwest` 依赖可由其 owner 移除（`qagent-data/Cargo.toml` 现已同时启用
`rustls-tls-native-roots` + `rustls-tls-webpki-roots`，`http_adapter_test` 的 2 项超时断言也已修正）。
`src/time.rs` 中 backtest agent 加的周日期单测（F8）保留，lib 单测从 8 → 10。

## 1. 验证数字（真实）

- `cargo test --manifest-path rust\qagent-data\Cargo.toml`：**53 passed, 0 failed, 0 ignored**
  — lib 10、`data_test` 21、`golden` 1、`http_adapter_test` 16、`transport_test` 5。
- `cargo clippy --all-targets -- -D warnings`：clean（0 警告）；`cargo fmt --check`：exit 0。
- `differential.py`（离线；Python 侧保持原 `data._call` 包装 + 真实 AKShare 1.18.96 解析，仅 mock HTTP/时钟/策略依赖）：
  **70 cases, 70 ok, 23 error cases, 0 mismatches；70/70 行逐字节一致；golden 70 行 / 256,484 字节；
  `store_hash_checked: 3`**。
- fixtures：73 个文件 / 2,019,550 字节（含 2,000,001 字节的 hfq 超限样本；全部合成，无真实行情）。
- 新增差分 case（41 个，均在 `differential.py` 与原 Python 对拍）：
  `tencent_hfq_oversize`、`tencent_hfq_non_object`、
  `history_data_null/data_foo/klines_str/klines_obj/ragged_rows`、
  `fast_news_null_title/showtime/summary/code`、`fast_news_missing_code`、
  `stock_news_null_title/null_code/missing_code/multibyte_tail`、
  `null_containers`、`notice_multicode_without_a`、`notice_page_with_bad_columns`、
  `notice_missing_fields`、`notice_numeric_codes`、
  `research_all_null_forecast/mixed_numeric/precision/inf_raw/page2_data_null/missing_infocode/total_page_zero`、
  `fund_short_row/data_null/numeric_id`、
  `quotes_gbk_80/gbk_a140/gbk_fefe/fullwidth_code`、
  `parse_history_duplicate_nan/empty_numeric/nonmidnight_bound/bounds`、
  `format_quotes_dupes`、`utils_time_forms`、`utils_date_forms`。
- `tests/transport_test.rs`（本地 `TcpListener`，无外部网络）验证真实 `ReqwestTransport`：同主机
  重定向跟随 + header 透传、跨主机重定向拒绝、总超时 → `TimeoutError`、500 → `HTTPError`
  且只发 1 次请求、字节上限 → `TooLarge`。

## 2. P0 逐项状态

| 项 | 状态 | 修复 | 证据 |
|---|---|---|---|
| D1 hfq >2MB | ✅ | `get_tencent_history` 把 transport `TooLarge` 与 >2,000,000 body 归入 `ValueError` → `Tencent hfq history unavailable or invalid`；transport 仍按 2,000,000 截断读取 | `tencent_hfq_oversize`；`tencent_hfq_oversize_bytes_map_to_unavailable` |
| D2 hfq 非对象 JSON | ✅ | `parse_history` 复刻 `payload.get("data",{}).get(market,{}).get("hfqday")`：非对象容器按 Python 类型名抛 `AttributeError`（`'list'/'NoneType'/'str' object has no attribute 'get'`）；`get_tencent_history` 归一为 `failed (AttributeError)` | `tencent_hfq_non_object`；`tencent_hfq_non_object_payloads_are_attribute_errors` |
| D3 `fund_etf_hist_em` 空值/类型 | ✅ | 按 Python `if not (data and data.klines)` 语义：`data:null`/`{}`、`klines:null/[]/{}/""` → 空 DataFrame → `ETF history is empty...`；truthy 非对象 data / 缺 `klines` → `KeyError`/`TypeError`；字符串 `klines` 逐字符 → `ValueError`；非字符串行 → `AttributeError`；`data:null` 不再 KeyError | `history_data_null/data_foo/klines_str/klines_obj` |
| D4 整列 null / 缺 key | ✅ | `required_columns` 改为「key 至少在一行出现（可为 null）即列存在；所有行缺 key 才 KeyError」；raw 单元格保留 null；`_item` 照常产出 `Untitled`/回退/未知时间告警 | `fast_news_null_title/showtime/summary`、`stock_news_null_title`、`research_all_null_forecast`、`research_mixed_numeric` |
| D5 公告多代码无 A 错位 | ✅ | 复刻 `temp_code_list` 位置对齐：符合条件（唯一代码或首个 `A*`）的 code 行按序组成较短列表，第 i 行取第 i 个（不足为 null），不 `continue` 丢行；后续行代码/URL 如原实现错位/null | `notice_multicode_without_a` |
| D6 公告页 columns 缺失 | ✅ | 页内任一条目 `columns` 缺失/null/空/非数组 → 整页跳过（`continue`），后续页继续；`codes` 失败仍是 provider 错误 | `notice_page_with_bad_columns` |
| D7 新闻 code / infoCode 缺失 | ✅ | fast news：key 存在且 null → `None.html`、本行缺 key → `nan.html`、全缺 → KeyError；stock news：code null/缺 → `新闻链接=null`、全缺 → KeyError、数字 code → TypeError；research：infoCode 全缺 → KeyError、本行缺 → `H3_nan_1.pdf`、null → `H3_None_1.pdf` | `fast_news_null_code/missing_code`、`stock_news_null_code/missing_code`、`research_missing_infocode` |
| D8 research 数字/JSON 语义 | ✅ | 新增 `pandas_numeric_column`：列级 dtype 提升（bool-only→bool；全 int/bool/整数字串→int；否则 float64）、null/非法/非有限→null、`to_json(double_precision=10)` 舍入；raw 字段保留原始 int/str（`stockCode` 数字保持数字）；`Inf/Infinity/1e999/NaN` 均 → null，不再输出非法 JSON token | `research_mixed_numeric/precision/inf_raw`；`research_raw_rounds_nonfinite_to_null_and_uses_pandas_precision` |
| D9 GBK 严格解码 | ✅ | `encoding_rs::GBK` 是 CP936 超集；新增 `src/gbk_reject.rs`：离线枚举全部 24,196 个 1/2 字节输入，对拍 CPython 3.12 `gbk` 与 encoding_rs，嵌入 2,149 个被 Python 拒绝的字节对（+ `0x80`）为有序表；`decode_gbk_strict` 对非法对/截断/4 字节序列返回 `None` → `UnicodeDecodeError` | `quotes_gbk_80/a140/fefe`；`invalid_gbk_bytes_are_rejected_like_cpython`；`gbk_reject` 单测 |
| D10 容器 null 错误类型 | ✅ | research 页 `data:null` 按空页并入（保留其他页）；fund `Data:null` → provider `ValueError`；fast news `data:null`、stock news `result:null`、notice `data:null` → provider `TypeError`；缺 key 仍 `KeyError` | `research_page2_data_null`、`fund_data_null`、`null_containers` |
| D13 JSONP 多字节尾 panic | ✅ | `strip(chars)` 后按**字符**删最后码点（`char_indices`），不再按字节切；`parse_date_prefix` 等切片改为 ASCII/边界安全；新增非 ASCII 日期/边界 no-panic 单测 | `stock_news_multibyte_tail`；`stock_news_multibyte_tail_is_a_json_error_not_a_panic`；`non_ascii_dates_and_bounds_never_panic` |

## 3. P1 / P2 修复与仍未修项

已修：
- **D11**：`parse_history` 复刻检查顺序（日期解析 → `to_numeric(errors="raise")` → 重复/NaT/tz/非零点/区间/有限正数/OHLC，区间在数值之后、`pd.Timestamp` 边界解析在区间判断处；坏边界先于越界）；`pd.Timestamp` 边界解析覆盖扩展/基本/斜杠日期、可选时间（含非零点）、`month/day/hour/minute/second` 错误文案、`bogus`/week 日期 `DateParseError`（无 `, at position`）、tz-aware 边界 `TypeError: Invalid comparison between dtype=datetime64[ns] and Timestamp`；空串数值 → `NaN` → 统一 `Invalid Tencent hfq OHLCV or date range`；`"NaN"`/下划线仍拒绝；基本/周/斜杠/分钟精度与 `_time` 的 CPython 行为对齐（含 7 位小数截断、逗号小数、basic datetime、date-only+offset 的 naive time 怪癖、小写 `z` 拒绝、date-only 偏移秒忽略）；`_date` 支持 week-only；`PyDateTime` 偏移秒 `isoformat`；`parse_compact14` 拒绝 year 0000。差分 `parse_history_*`、`utils_time_forms`、`utils_date_forms`。
- **D12**：公告缺 `title`/`notice_date`/`art_code` → provider KeyError；数字 `stock_code` → `UFuncTypeError`；数字 `short_name`/`报告ID`/`基金代码` 保留数字；fund 短行按 pandas 补 null 成功、9 列/全短/空 → `ValueError`。差分 `notice_missing_fields`、`notice_numeric_codes`、`fund_short_row`、`fund_numeric_id`。
- **D16**：`secid` 市场号按 `get_market_id`（5/6→1，0/1/2/3→0，其它首位→1）；ETF kline 变长行按最宽行补齐、最大宽度≠11 → `ValueError`；`pd.to_numeric(coerce)` 对 `"1_0"`/`"NaN"`/`1e999`/`Inf` 语义对齐（`Infinity`→inf→null、下划线/溢出→NaN→null）；差分 `history_ragged_rows`；`etf_history_secid_uses_akshare_market_id_rules`。
- **D17**：quotes 正则改 Unicode `\d{6}`（全角代码匹配，`fields[2]` 相等）；`format_quotes_for_llm` 的 `requested_symbols`/`missing` 不再去重（`sorted`），`returned_symbols` 保留重复；`screen_etfs` 对自定义 `MarketData` 的 `missing` 排序、空 `source` 不再回退默认值；差分 `quotes_fullwidth_code`、`format_quotes_dupes`（`screen_custom_*` 为代码修复，未单列差分）。
- **D18**：`fetch_tencent_daily` 非对象 payload/容器 → 未捕获 `AttributeError`（原样 Python 行为）；其余不变。
- **D14**：`_time` 支持面扩展见 D11；`_date` 周日期/基本/斜杠；剩余未穷举格式仍为边界（见下）。

仍未修 / 明确保留为边界（不要宣称已解决）：
1. **D15 `get_calendar` 非归一化/带时区/整数日期**：Python 直接放行（返回非零点/带时区 `DatetimeIndex` 或 epoch ns），Rust 返回类型是 `qagent_core::TradingCalendar`（只存归一化 `Date`），因此仍以 `Invalid trading calendar` / `DateParseError` 拒绝。下游 `get_etf_allocation` 两侧都 `data_blocked`；但直接调用 `get_calendar` 的消费者不等价。未加差分 case（会 mismatch）。接线若需要该行为，需引入宽松日历返回类型或在上层转换。
2. **D17 超大成交量（`1e40`）**：`QuoteItem.volume` 及 `PyJson::Int` 都是 `i128`，超出范围饱和；Python `int(float)` 任意精度。未修、无 case。正常成交量不受影响。
3. **D16 `get_history` 的 `YYYY/MM/DD` 日期索引**：`pandas_timestamp`（用于 `get_history`/`get_calendar`）仍只认 ISO/basic/NaT；斜杠/周日期只在 `parse_bound` 与 `_date` 支持；pandas 会接受斜杠。未修。
4. **D14 其它 `fromisoformat` 形式**（如更短的 partial time、`\u` 扩展、fold/DST、IANA tz）与 `_date`/`parse_bound` 的完整 pandas 灵活日期格式（`Jan 2 2024` 等）未穷举；只保证已列差分/单测形式。`PyDateTime` 固定偏移，不含 DST/fold 规则。
5. **D8 `currentYear` 非 int**：Python float 会产生 `2026.0-...` 列名；Rust 以 `TypeError` 拒绝。`total_hits` 负值 Rust `ValueError`（Python 可能走空页 KeyError）；未差分。
6. **D12 残余非典型形状**：公告 `codes`/`columns[0]` 内元素非 dict、fund `Data` 为 dict/scalar、`klines` 为非空 object 等仅做近似映射（Provider 错误族可能不同）；未穷举。
7. **D13 响应编码/压缩**：stock news 仍严格 UTF-8 解码（Python `r.text` 按 charset）；`brotli`/`zstd` 未启用（不会请求）；gzip/deflate 已启用但无离线本地 gzip 测试；反爬 Cookie/浏览器指纹未复刻（仍为 Chrome UA + Referer + accept，live 可达性未验证）。
8. **严格 JSON provider token**：serde_json 拒绝 `NaN`/`Infinity` 字面量（Python `json.loads` 接受），provider 若返回非标准 token 会变 `JSONDecodeError`；未修。
9. **`_fetch_tencent_daily` 32 MiB 上限、quotes 32 MiB、AK 响应 64 MiB**：安全用上限，Python 无上限；非 2xx 仍统一 `HTTPError`（Python 多数解析错误体）。均为 known-diff 安全边界，未获用户逐项确认。
10. **超时语义**：仍为每请求总超时（Tencent 5s、AK 默认 300s 让外层 `_call` 30s 先到、fund 15s）；Python 是 socket connect/read 超时，慢速滴流行为不同。`HttpAkSource` 默认 request timeout 300s；`DataClient::with_timeouts` 只改外层 `_call` 与 quote timeout，接线须同时用 `HttpAkSource::with_timeout` 配置（或直接用默认 300s）。未做慢滴流对拍。
11. **网络 live 行为**：未做任何真实请求。`system-proxy`（env + Windows/macOS 系统代理）、native+webpki roots（`tls_built_in_native_certs(true)` + `tls_built_in_webpki_certs(true)`）、同主机重定向、`retry::never`、gzip/deflate 均为代码/本地测试结论；真实代理/企业 CA/公网 TLS/HTTP2/限流/字段仍待 opt-in 探测。
12. **错误类型名映射近似**：AK transport 超时 → provider `ReadTimeout`（不区分 requests 的 ConnectTimeout/ReadTimeout、stock_news curl_cffi 的 Timeout 名）；TLS/连接错误 → `ConnectionError`（Python 可能 `SSLError`）；本地测试只验证 Tencent `TimeoutError` 与 AK `HTTPError`/`ConnectionError` 路径。
13. **`endTime` 年份**：仍用注入 clock 的 `+08:00` 年份；Python 用宿主本地年份（非 +08 宿主跨年时可能差一年）；`_` 毫秒截断 vs Python `round` 最多差 1ms；未改。
14. **`parse_history` 公共签名**：增加 `fetched_at` 参数；直接调用者需传与 data 层一致的时钟（原内部用 `_now()`）。
15. **线程 panic**：已知 panic 路径已消除（JSONP 字节切、非 ASCII 日期切片）；`call_ak` 仍将意外 worker panic 映射为 `failed (ProviderError)`（sender 断开），不是 Python 的原始异常类型名。
