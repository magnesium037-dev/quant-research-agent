# `rust/qagent-data` 第二轮独立复审报告

复审日期：2026-12-21。范围：`src/qagent/data.py`、`src/qagent/paper_data.py` 直接端口（`rust/qagent-data`）在首轮 `REVIEW.md` 修复后的状态，对照原 Python + 真实 AKShare 1.18.96（`.venv`，Python 3.12.10、pandas 2.3.3、numpy 2.2.6）、`tests/test_data.py`、`tests/test_paper_data.py`、现有差分/golden、`REVIEW.md`、`REVIEW-FIXES.md`、`PORT-NOTES.md`、`rust/research/market-data.md`、`rust/DECISIONS.md`（ADR-002/005/007）。

复审方式：只读源码 + 离线实测。未修改 `src/qagent`、`rust/qagent-data/src`、`tests`、fixtures、golden、`rust/MAP.md` 或其它 crate；未 commit/push；仓库内唯一新增文件为本报告。Python 侧用 `.venv\Scripts\python.exe` + `PYTHONPATH=src`，只 patch 网络边界（`requests.get` / `urlopen`）与 `_now`；Rust 侧在仓库外临时目录建了独立 harness（`%TEMP%\qdata-review2\harness`，path 依赖 `qagent-data`，只读调用公共 API）。下文「实测」= 两侧都跑过；「代码推断」= 只读了代码路径；「未验证」= 本轮没有证据，不代表等价。

## 0. 结论（是否建议接入生产默认）

**暂不建议把 `qagent-data` 直接设为唯一生产默认数据层。** 首轮 P0 的主体（D1–D7、D9、D10、D13、D17 的主要情形、D18 的非对象容器）已确认修好：现有 70/70 差分与 53 项测试通过，我另外跑的 228 个新输入里，`allocation`/`screen` 的端到端（DataClient + AK 行 → calendar/history → 快照/哈希）也与原 Python 字节一致；GBK 穷举 24,201 输入 0 差异；代理（env）、gzip 解码、同主机重定向、无重试都在本机回环实测成立。

但第二轮仍找到**成功/失败分叉**与**公开 JSON 数值差异**，按 ADR-002「JSON 与错误原文精确」不能默认为可接受：

1. `stock_research_report_em` 某页 `"data": {}`（空对象，而不是 `null`/`[]`）时，Python 当作空页继续、返回其它页；Rust 直接 provider `ValueError`（整个调用失败）。`{"a":[1]}` / `["x"]` 等非常规页形状同样分叉（§3.1）。
2. research raw 的 `double_precision=10` 模拟与 pandas `to_json` 不一致：11 位小数的舍入边界（`0.12345678905` → Python `0.123456789` / Rust `0.1234567891`；`0.99999999995` → `1.0` / `0.9999999999`）、极端量级（`1.2345678901234568e16` → `1.23456789e+16` / 原值；`1e-20` → `1e-20` / `0.0`）、`-0.0`（`0.0` / `-0.0`）都不同（§3.2）。
3. 公告/新闻/基金/腾讯仍有若干形状与错误类型分叉（`ann_type` 非字符串或缺失时 Python 整次失败、Rust 跳过并成功；`total_hits` 为 100.5 时 2 页 vs 1 页；`stock_news` 数值标题 Python `AttributeError` vs Rust 成功；腾讯行情全角数字字段/13 位时间戳；见 §3.1/§3.4）。
4. D15（`get_calendar` 非归一化/带时区/整数日期）仍是**未修的类型边界**，直接调用 `get_calendar` 的消费者不等价；`DailyFrame` 全 f64 导致的整型历史 JSON（`10` vs `10.0`）也仍未修（§2 残余）。
5. 新浪日历解码器只对「合法字母表 + 完整 payload」与 JS 对齐；721 个变异/截断/非法字符 payload 中 61 个日期结果不同、122 个成功/失败状态不同（§3.6）。真实响应正常时风险低，但 malformed 行为不能宣称等价。
6. 真实端点/TLS/反爬尚未做 live 探测（本轮仍未联网验证服务端字段与可达性）；`stock_news` 的 Cookie/浏览器指纹、`br/zstd`、非 2xx 语义、字节上限仍是已知差异（§4）。

建议顺序：**先修/确认 §3.1–§3.4 的高价值项并补差分/单测 → 对 §4 的 known-diff 与 D15 逐项取得用户同意 → opt-in live 探测 → 再考虑默认切换**。若现在要接线，只建议先接 shadow/受控离线路径并保留 Python 回退；不要把 `ReqwestTransport` 路径当作唯一生产入口，也不要把本节列出的分叉用重录 golden 的方式变绿。相对首轮，`allocation`/`screen` 与约定形状下的数据适配层质量已经明显提高。

## 1. 基线与本轮新增验证

### 1.1 本机基线（实测）

| 检查 | 结果 |
|---|---|
| `cargo test --manifest-path rust\qagent-data\Cargo.toml --offline` | **53 passed**：lib 10、`data_test` 21、`golden` 1、`http_adapter_test` 16、`transport_test` 5；0 failed / 0 ignored |
| `rust\qagent-data\tests\differential.py`（离线，不写 golden） | `cases: 70; ok: 70; mismatches: 0; errors: 23`；`store_hash_checked: 3; golden_lines: 70` |
| `git status --porcelain` | `rust/qagent-data/` 下无改动（其它 crate/app-cases 的改动来自并行 agent，与本审无关） |

`differential.py` 的 Python 侧仍是原 `data.py`/`paper_data.py` + 原 `data._call` + 真实 AKShare 1.18.96 + 原 JS 日历解码器，只 mock HTTP/`_now`/allocation 市场函数；Rust 输出与其逐行字节比较。53 项测试中 `data_test` 覆盖原 16 个场景，`http_adapter_test` 覆盖 7 个适配器 + 腾讯两个端点，`transport_test` 用本机 `TcpListener` 覆盖同主机重定向、跨主机拒绝、总超时、非 2xx 单次请求、字节上限。

### 1.2 本轮新增的独立验证（仓库外，实测）

- **独立差分 228 case**：`%TEMP%\qdata-review2\runner.py`。Python 侧调用原函数（network mock + 真 AKShare 解析；allocation/screen 用 `_call` 注入与真实适配器等价的 DataFrame 行），Rust 侧用 `qdata-review2-harness cases` 调用公共 API；两侧输出按相同紧凑 JSON 文本逐字节比较（含字段顺序/浮点文本/`NaN`/`Infinity`）。覆盖：腾讯行情解析与 `get_quotes`、腾讯 hfq/legacy daily、`parse_history`、fast/stock news、notice、fund、research、ETF history、Sina 日历（http + rows）、`_time`/`_date`、`pandas_json_float`/`pandas_numeric_*`、`format_quotes_for_llm`，以及 **DataClient 端到端 allocation/screen**（keyed AK 源返回 calendar + 10 只 ETF 的 61 日行，走真实 `get_calendar`/`get_history`/`validate_frame`/快照/哈希）。结果：228/228 有输出，78 个文本差异；逐条分类见 §2/§3（其中包含已知未修项与下述新差异；e2e allocation/screen 三例全等）。
- **GBK 穷举复核**：全部 256 个单字节 + `0x81..0xFE × 0x40..0xFE(除 0x7F)` 共 24,196 个双字节 + 5 个多字节样本 = 24,201 输入，`decode_gbk_strict` 与 CPython 3.12 `gbk` 对比：21,919 都成功且码点一致；**0 个 Python 拒绝/Rust 接受、0 个 Python 接受/Rust 拒绝、0 个码点不同**；4 字节 GB18030 序列两侧都拒绝。**D9 独立确认。**
- **新浪日历 malformed fuzz**：以 `calendar.txt` 的 payload 为种子，构造 721 个截断/随机变异/非法字符/长 run/错误 dispatch 的 payload，经真实 `hk_js_decode`（`py_mini_racer`）+ AKShare 包装（pandas）与 Rust `decode_calendar_response` 对比：合法种子两侧一致；61 个日期结果不同、122 个成功/失败状态不同（§3.6）。
- **请求 URL/参数/超时对照**：捕获原 Python 侧 `requests.PreparedRequest` / `curl_cffi` 的 `update_url_params+requote_uri` URL，与 Rust `ScriptedTransport` 记录的 `RecordedRequest` 对比：fast news、stock news（JSONP `param` 含中文/空格/`<em>` 的精确编码）、notice、research、ETF（含 `secid=1.430047`）、quotes、hfq、legacy daily **URL 全部逐字节相等**；`fund` 仅 `_` 时间戳不同（Python 取真实 `time.time()`，Rust 取注入时钟；生产同刻差异仅 round vs 截断 ≤1ms，且测试 harness 的时钟是 2026-09-17 而宿主是 12-21，故数值不同属预期）。超时：quotes/hfq 5s、ETF 15s 两侧一致；其余 AK 端点 Python 未传 timeout（只有外层 `_call` 30s），Rust 每请求 300s（设计为让外层先到）。
- **传输层本机回环实测**：① 环境变量 `HTTP_PROXY` → `ReqwestTransport::new()` 经本地 mock 代理拿到 200，代理确实收到 `GET http://example.invalid/proxytest HTTP/1.1`；`without_proxy()` 不走代理。② 本地 gzip 响应：Python `requests` 与 Rust `rawget` 均解压得到 32 字节原文。③ 连接拒绝：Python `urllib`→`URLError`，Rust→`URLError`（Tencent 文本一致）；Python `requests`（带 timeout）→`ConnectTimeout`，Rust→`URLError`（AK 映射为 `ConnectionError`）。④ 非 ASCII `Referer`（中文 keyword）：Python `requests`/`curl_cffi` 抛 `UnicodeEncodeError`，Rust reqwest 返回 `OSError`（AK 映射为 `ConnectionError`）。
- **已有 `tests/transport_test.rs`** 我重跑通过；另外用本机回环验证了 gzip 与 env 代理（仓库测试未覆盖这两项）。

### 1.3 差分/测试实际证明了什么（可信范围）

- **可信（实测）**：70 个既有 fixture 形状下的字段映射、warning 文案、错误类/文本、snapshot JSON/hash；本轮 228 个新输入中与「已对齐路径」相关的部分（见 §2 表）；GBK 全部 1/2 字节输入；合法日历 payload；各端点出站 URL 与 `params` 拼接；`allocation`/`screen` 的端到端（行→frame→snapshot/hash）与 60 日动量/排序/权重；`ReqwestTransport` 的同主机重定向/跨主机拒绝/总超时/非 2xx 不重试/字节上限/env 代理/gzip。
- **仍未证明（不要宣称）**：
  - 7 个 AK 端点 + 腾讯 2 个端点的**真实服务端字段/schema/单位/反爬/限流/HTTP2/真实 TLS/企业 CA/Windows 系统代理**；所有 fixture 与 payload 均为合成（本轮仍未发真实业务请求；见 §7 的事故说明）。
  - 真实响应中的 `NaN`/`Infinity` JSON token（serde_json 拒收）、非 UTF-8/br/zstd 响应、超大响应、3xx 跨域、cookie/指纹可达性。
  - 原 Python 的动态实参类型（`bool`/`float`/None/naive `now`/非 list/非 str 等）与 `CALL_TIMEOUT` 可改全局的行为（Rust 类型/常量边界）。
  - `endTime` 的宿主本地年份 vs 注入时钟 `+08` 年份（跨年或非 `+08` 宿主）、`_` 的 round/截断 1ms、`parse_history` 公开签名多出的 `fetched_at`。
  - `get_calendar` 非归一化/带时区/整数日期的直接返回（D15）与 `DailyFrame` 整型 JSON（见 §2 残余）。
  - 日历解码器在非法字符/截断/畸形 payload 上与 JS 的等价（§3.6 已证明**不等价**）。
  - Rust→store 的互写/读取（本轮未验；只验了快照输出与 `store_hash_checked: 3`）。

## 2. D1–D18 修复核验

「✅」= 本轮复核通过（既有差分 + 本轮变体）；「⚠️」= 主问题已修但仍有同类残余；「❌」= 仍未修。

| 项 | 状态 | 依据 / 残余 |
|---|---|---|
| D1 hfq >2MB | ✅ | `hfq_exact_2m`（2,000,000 字节）两侧成功；`hfq_over_2m`（2,000,001）两侧 `ValueError: Tencent hfq history unavailable or invalid`；`hfq_404/timeout/urlerror/empty/非法 UTF-8` 的错误族与文本均一致。 |
| D2 hfq 非对象 | ✅ | `null`/`[]`/`"x"`/`data:[]`/`data:null`/`sh510300:null` → `failed (AttributeError)`；`data:{}`/`node:{}`/`hfqday:null|"abc"|{}|[]` → unavailable。`parse_history` 直接调用类/文本一致。 |
| D3 `fund_etf_hist_em` 空值/类型 | ✅ | 既有 `history_data_null/data_foo/klines_str/klines_obj/ragged_rows` 通过；本轮 `hs_*` 变体未发现反向问题。 |
| D4 整列 null / 缺 key | ✅ | 既有 `fast_news_null_*`、`stock_news_null_title`、`research_all_null_forecast`、`research_mixed_numeric` 全过；本轮 `fn_code_*`、`rs_*` 里缺 key/null 语义未见回归。 |
| D5 公告多代码无 A 错位 | ✅ | 既有 `notice_multicode_without_a` 通过（位置对齐复刻正确）；新 `codes` 非数组形状见 §3.1 D8。 |
| D6 公告页 columns 缺失 | ⚠️ | `columns` 为缺失/null/空数组/非数组时整页跳过，与 Python 一致（既有 `notice_page_with_bad_columns` 通过）。**残余**：`columns` 为**非空字符串**时 Python 取 `columns[0]`（首字符）并保留该页（后续列 `公告类型` 为 null），Rust 仍整页跳过（`nt_columns_str_page1`）；同一页 `codes` 与 `columns` 同时缺失时 Python 先在 `codes` 循环抛 `KeyError`，Rust 先查 `columns` 并 `continue`（`nt_codes_columns_missing`）。 |
| D7 新闻 code / infoCode | ⚠️ | fast/stock news 的 null/缺失/数字 code，research `infoCode` 缺失/null 均与既有差分一致；本轮 `fn_code_null/code_missing`、`sn_code_null/missing` 也一致。**残余**：stock news `code` 为 int/bool 时 Python 为 `UFuncTypeError`、Rust 为 `TypeError`（`sn_code_num/bool`）；stock news `title`/`content` 列为数值（`123`）时 Python `.str` accessor 抛 `AttributeError`，Rust 返回成功并给 `Untitled`/null（`sn_title_num`）。 |
| D8 research 数值/JSON | ⚠️ | 列 dtype 提升（bool/int/float/混合）、`Inf/Infinity/1e999/NaN` → null、`stockCode` 数字保留、既有 `research_precision/mixed/inf_raw` 均通过；`pandas_numeric_column` 的 bool+int、int+null、int 字符串、list/dict 值等新输入也与 pandas 一致。**残余**：`pandas_json_float` 与 pandas `to_json(double_precision=10)` 不等价（§3.2）：舍入边界、`|x|≥1e16` 或 `|x|<1e-10`、`-0.0`、超大整数/JSON 大整数。 |
| D9 GBK 严格解码 | ✅ | 24,201 输入穷举 0 差异；4 字节两侧拒绝；`q_gbk_80/a140/fefe/4byte` 经 `get_quotes` 的 `Tencent realtime quotes failed (UnicodeDecodeError)` 一致（`gq` 相关未列差异）。直接 `parse_tencent_quotes` 的 `UnicodeDecodeError.message` 文本不同（§3.5 F3），类/外部行为不受影响。 |
| D10 容器 null 错误类型 | ⚠️ | 既有 `null_containers`、`research_page2_data_null`、`fund_data_null` 通过；本轮 `data:null`/`list`/`number` 的 fast/stock/notice/research 均一致。**残余**：research 页 `"data": {}`（空对象）Python 视为空页、成功，Rust `ValueError`（`rs_page2_empty_dict`）；`{"a":[1]}`、`["x"]` 等同类（§3.1）；`fastNewsList:{}`/`cmsArticleWebOld:{}` 两者都失败但类不同（`KeyError` vs `ValueError`）。 |
| D11 `parse_history` 顺序/空串/边界 | ⚠️ | 重复+NaN、空串数值、非午夜边界、`bogus`/`2024-13-01`/`2024-W01-1`/`2024/01/02`/`+08:00` 边界、`24:00:00` 等既有 case 通过；噪声列先于范围、数值先于重复的顺序也复刻。**残余**：`pandas_numeric_raise` 对空白/带空白的 `inf` 语义（§3.3 B）；`parse_bound` 仍缺 hour-only/非零填充日期/逗号小数/基本 datetime/月份名（§3.3 C2）；行日期 `2024/01/02`、`2024-1-2` 仍被 Rust 拒绝（`ph_date_slash/short`、`hfq_date_slash/short`）。 |
| D12 公告缺 key / 数字字段、fund 短行/RID | ⚠️ | 缺 `title`/`notice_date`/`art_code` → `KeyError`；数字 `stock_code` → `UFuncTypeError`；数字 `short_name`/`报告ID` 保留数字；fund 短行补齐、9 列/全短/空 `ValueError` 均通过（既有 case）。**残余**：多代码公告 `ann_type` 为 int/缺失时 Python `AttributeError`/`KeyError`、Rust 跳过该 code 并可能成功（`nt_ann_type_int/missing`）；`codes` 为对象时 Python `KeyError`、Rust `TypeError`（`nt_codes_dict`）；公告/基金日期为数字时 Python 走 epoch ns（`1970-01-01`）或混合类型 `TypeError`，Rust 为 null/成功（`nt_date_int/float`、`fd_date_int/mixed`）。 |
| D13 JSONP 多字节尾 | ✅ | 既有 `stock_news_multibyte_tail` 通过；本轮 `sn_jsonp_no_tail`/`sn_jsonp_tail_emoji` 两侧一致；未再发现切片 panic。编码/压缩层面的差异仍属已知未验证项（§4）。 |
| D14 `_time`/`_date` | ⚠️ | 既有 `utils_time_forms`/`utils_date_forms` 快照通过；`_date` 的 week/basic/斜杠/边界与 `_time` 的 7 位小数、逗号小数、basic datetime、`Z`/`z`、date+offset 怪癖均对齐。**残余（本轮新增具体输入）**：`_time` 仍不支持 `2026-09-16T08`（hour-only）、`20260916T08`、`2026-09-16T08Z`、小写 `t`、下划线分隔 `2026-09-16_08:00:00`（Python 接受、Rust null；`utils_time_forms`）；直接后果：`fn_showtime_hour_only` Python 保留该新闻、Rust 以未知时间丢弃并追加 warning。`parse_bound` 另有 §3.3 C2。 |
| D15 `get_calendar` 直接返回 | ❌ | 仍未修（类型边界）：`cal_rows_nonmidnight`/`cal_rows_tz` Python 返回非零点/带时区索引，Rust `Invalid trading calendar`；`cal_rows_int` Python `1970-01-01`、Rust `DateParseError`；`cal_rows_slash` Python 接受、Rust 拒绝。下游 allocation 两侧都 `data_blocked`（既有差分）；直接消费者不等价。 |
| D16 ETF 数值 token 与 secid | ⚠️ | `secid`：`430047` 的 Rust URL `secid=1.430047` 与 Python PreparedRequest 逐字节一致（4/7/8/9 → 1 的 `get_market_id` 规则确认）；ragged、`"1_0"`/`"Inf"` 路径既有 case 通过；`hs_tok_*` 经真实适配器均与 Python 收敛到同一最终错误（未列差异）。**残余**：全整型行 `hs_int_rows`/`hfq_row_int` → Python JSON `10`、Rust `10.0`（`DailyFrame` f64；PORT-NOTES 已述，但不在 `REVIEW-FIXES.md` 的残余清单里）；`hs_date_slash/short` 仍被 Rust 拒绝；`hs_date_tz` Python `TypeError: Invalid comparison between dtype=datetime64[ns, UTC+08:00] and Timestamp`，Rust `ValueError: Invalid or duplicate daily dates`。 |
| D17 Quotes 边角 | ⚠️ | 全角代码匹配（`gq_fullwidth_code` 未列差异）、`format_quotes_for_llm` 重复保留（`fq_dupes` 未列差异）、`screen_etfs` 自定义 missing 排序/空 source 已修（既有）。**残余**：腾讯字段为全角数字时 Python `float()` 解析成功、Rust 为 null（`q_fullwidth_fields`/`gq_fullwidth_fields`）；`1e40` 成交量仍饱和（`q_vol_1e40`）；`format_quotes_for_llm` 直接调用时 `market_date: ""` Python 视为 falsy → `data_date:null`，Rust 保留 `""`（`fq_empty_market_date`）。 |
| D18 `_fetch_tencent_daily` | ⚠️ | 非对象 payload → 未捕获 `AttributeError`（`td_list_payload` 一致）；非 list 行跳过、日期解析、`qfqday` 缺失→`unadjusted fallback` 与既有 case 一致。**残余**：`qfqday` 为真值非列表（字符串/对象）时 Python 迭代字符/键后可能返回 `[]`，Rust 报 unavailable（`td_dict`）；`row` 为 dict 且键数 ≥6 时 Python `row[0]` 抛未捕获 `KeyError`，Rust 跳过（代码推断，建议 case `td_row_dict6`）；收盘值为全角数字时 Python `float()`=11.0、Rust 跳过（`td_unicode_close`）。该 helper 当前无生产调用方，风险低。 |

**另外两处文档不一致（非行为）**：`PORT-NOTES.md` 仍写 `AK_MAX_BYTES = 8 MiB`、quotes `16 MiB`、依赖 `rustls-tls`，而当前代码是 AK `64 MiB`、quotes `32 MiB`、features 为 `rustls-tls-native-roots` + `rustls-tls-webpki-roots` + `system-proxy` + `gzip` + `deflate`；`REVIEW-FIXES.md` 的「仍未修」清单没有列入整型历史 JSON（只在 `PORT-NOTES.md` 提及）。建议同步，否则后续接线会按旧预算/特性判断。

## 3. 新差异（本轮发现；均给可复现输入与建议 case）

以下数字均来自 §1.2 的 228-case 差分；复现命令见 §7。除非特别说明，都是**实测**（原 Python + 原 AKShare 解析 vs Rust 公共 API）。

### 3.1 成功/失败分叉与容器/字段形状（优先）

1. **research 页 `data: {}`（空对象）** — `get_research_reports("600519")`，`TotalPage=2`；第 1 页一条正常 report，第 2 页 `{"TotalPage":2,"currentYear":2026,"data":{}}`。
   - Python：`pd.DataFrame({})` 为空帧，`pd.concat` 保留第 1 页 → 成功返回 1 条。
   - Rust：`stock_research_report_em` 对非 `Array`/`Null` 的 `data` 返回 `ProviderError("ValueError")` → `AKShare stock_research_report_em failed (ValueError); no data available`。
   - 同类：第 2 页 `data: {"a":[1]}`（Python 多出一行全 null/`H3_nan_1.pdf`、成功；Rust `ValueError`）；`data: ["x"]`（Python 多出一行、成功；Rust `TypeError`）。建议 case：`research_page2_empty_object`、`research_page2_dict_lists`、`research_page2_list_non_dict`。
2. **fast news / stock news 空对象与 dict-of-lists** — `fastNewsList: {}` → Python `KeyError`（`pd.DataFrame({})` 无列）、Rust `ValueError`；`fastNewsList: {"title":["t"],"summary":["s"],"showTime":["2026-09-16 08:00:00"],"code":["c1"]}` → Python 成功 1 条、Rust `ValueError`。`cmsArticleWebOld` 同理（`{}`：KeyError vs ValueError；dict-of-lists：Python 成功、Rust ValueError）。建议 case：`fast_news_empty_object`、`fast_news_dict_lists`、`stock_news_empty_object`、`stock_news_dict_lists`。
3. **fund `Data` 为 dict-of-lists** — `{"Data":{"a":["510300"],"b":["公告"],"c":["名称"],"d":[""],"e":[""],"f":["2026-09-10"],"g":[""],"h":["R1"]}}`：Python `pd.DataFrame` 1 行并成功；Rust `ValueError`。（全标量的 8 键 dict 两侧都 `ValueError`。）建议 case：`fund_dict_lists`。
4. **公告 `ann_type` 非字符串或缺失（多代码条目）** — 页 2 条目 `codes=[{"stock_code":"600520","short_name":"x","ann_type":1},{"stock_code":"600521","short_name":"y","ann_type":"A"}]`，页 1 正常、页 3 正常（`total_hits=200`）：Python 在 `code["ann_type"].startswith("A")` 抛 `AttributeError` → provider `AttributeError`；Rust 跳过 int 项、选到 `A`，成功返回并把该条挂到 `600521`。把 `ann_type` 整个删掉时 Python `KeyError`，Rust 仍成功（`nt_ann_type_int/missing`）。影响：Rust 在 Python 整次失败时返回数据。建议 case：`notice_ann_type_nonnumeric`、`notice_ann_type_missing`。
5. **公告 `columns` 为非空字符串** — 页 1 条目 `columns:"abc"`，页 2 正常（`total_hits=200`）：Python `item["columns"][0]` 取 `"a"`、`pd.DataFrame(["a"])` → 该页保留、`公告类型` 为 null；Rust 判为非数组 → 整页跳过，少 1 条（`nt_columns_str_page1`）。建议 case：`notice_columns_string`。
6. **公告同页 `codes` 与 `columns` 同时缺失** — 页 1 条目只有 `art_code/title/notice_date`，页 2 正常：Python 在 `temp_code_list` 循环先 `item["codes"]` → `KeyError` 整次失败；Rust 先检查 `columns` → 跳过页 1 并返回页 2（`nt_codes_columns_missing`）。建议 case：`notice_codes_columns_missing_same_page`。
7. **公告 `codes` 为非数组对象** — `codes={"a":1}`：Python `len()==1` → `item["codes"][0]` → `KeyError`；Rust `TypeError`（`nt_codes_dict`）。同类 `codes="abc"`：Python `KeyError`?（本轮 `nt_codes_str` 两侧都失败，未列差异）；建议只补 `codes_object`。
8. **公告 `total_hits` 为小数/负数** — `total_hits=100.5`：Python `math.ceil(100.5/100)=2` 页，返回 2 条；Rust `count_int` 截断为 100 → 1 页，只返回第 1 页（`nt_total_100_5`）。`total_hits=0.5`：Python 1 页并成功；Rust 0 页 → `KeyError`（`nt_total_0_5`）。`total_hits=-1`：Python 0 页 → `KeyError`；Rust 主动 `ValueError`（`nt_total_neg`）。建议 case：`notice_total_hits_fractional`、`notice_total_hits_negative`；修法应保留浮点除法与 `math.ceil`（含 0.5→1），并用 truncation 只对「页数」而不是 `total_hits`。
9. **公告/基金日期为数字或混合类型** — `notice_date: 20260916` 或 `20260916.0`：Python `pd.to_datetime(int)` 当 epoch ns → `1970-01-01`，raw `公告日期:"1970-01-01T00:00:00.000"`，`published_at:"1970-01-01T00:00:00+08:00"`；Rust `coerce_date_iso` 非字符串 → null，且多一条 unknown-time warning（`nt_date_int/float`）。基金同理（`fd_date_int`）；基金混合 `"2026-09-10"` 与 `20260909`：Python `sort_values` 抛 `TypeError` → provider `TypeError`，Rust 排序后成功（`fd_date_mixed`）。建议 case：`notice_date_numeric`、`fund_date_numeric`、`fund_date_mixed`（若决定复刻 pandas 的数值 epoch 语义；否则列出 known-diff）。
10. **`TotalPage` 为 bool** — `TotalPage: true`：Python `range(1, True+1)` 执行 1 页并成功；Rust `strict_int` 仅 `Int` → `TypeError`（`rs_totalpage_bool`）。`currentYear` 为 `2026.0`/`true`：Python 列名 `2026.0-盈利预测-收益`/`True-...` 并成功，Rust `TypeError`（`rs_currentyear_float/bool`；`REVIEW-FIXES` 已把 `currentYear` 非 int 列为残余，本轮给出实测证据）。建议 case：`research_totalpage_bool`、`research_currentyear_float`。
11. **research 行自带 `index` 字段** — 行含 `"index": 5`：Python `reset_index` 后 `big_df["index"]+1` → `序号: 6`；Rust 固定 1..N → `1`（`rs_index_key`）。建议 case：`research_index_field`（低概率，可按 known-diff 处理）。
12. **stock news 数值标题/内容** — `title: 123, content: 456`：Python `.str.replace` 抛 `AttributeError: Can only use .str accessor with string values!` → provider `AttributeError`；Rust `clean_news_cell` 非字符串 → null → 成功、`title:"Untitled"`（`sn_title_num`）。fast news 的数值标题两侧一致（`fn_title_num` 未列差异）。建议 case：`stock_news_numeric_title`。
13. **stock news 数值 `code` 的错误类** — `code: 123`/`true`：Python `"str" + Series` → `UFuncTypeError`；Rust → `TypeError`（`sn_code_num/bool`）。建议 case：`stock_news_numeric_code`。
14. **公告 `columns[0]` 内 `column_name` 为数字** — 两侧都成功并把数字写入 raw（`nt_column_name_num` 未列差异），无需处理。
15. **fund `报告ID` 浮点/基金短行** — 既有 case 通过；`fd_report_float` 两侧一致（未列差异）。

### 3.2 数值与精度（D8 残余；公开 JSON 值不同）

`pandas_json_float` 目前是「`{:.10}` 定点 + 去尾零 + 回读」，实测与 pandas 2.3.3 `to_json(double_precision=10)` 在以下输入上不同（`pandas_float_edges`，以及经 `get_research_reports` 的 `rs_precision_ties`/`rs_precision_extreme`）：

| 输入（research `count` 或 `predictThisYearEps`） | Python pandas → raw | Rust `pandas_json_float` |
|---|---|---|
| `0.12345678905` | `0.123456789` | `0.1234567891` |
| `0.99999999995` | `1.0` | `0.9999999999` |
| `1.99999999995` | `2.0` | `1.9999999999` |
| `5.5e-10` | `6e-10` | `5e-10` |
| `1.5e-10` | `2e-10` | `1e-10` |
| `1.2345678901234568e16` | `1.23456789e+16` | `1.2345678901234568e+16` |
| `1.2345678901234568e29` | `1.23456789e+29` | `1.2345678901234568e+29` |
| `1e-20` / `1e-300` / `5e-324` | `1e-20` / `1e-300` / `5e-324` | `0.0` / `0.0` / `0.0` |
| 整数列 `18446744073709551615`、`18446744073709551616` | 两者都 `1.844674407e+19`（float64） | `18446744073709551615`、`18446744073709551616`（i128 精确） |
| JSON 大整数 `123456789012345678901234567890` | `1.23456789e+29` | `1.2345678901234568e+29` |
| `-0.0` | `0.0` | `-0.0` |

- 触发频率：在 `[0.01,100]` 内随机 11 位小数值 4000 个，5 个（0.125%）与 `%.10f` 不同；12 位 4000 个有 1 个不同；13/14 位样本 0 个不同。也就是说，只要 provider 给 11 位以上小数且落到舍入边界，research raw 就会与 Python 不同。
- 归因：Python 的 `_records` 对 `frame.to_json(..., double_precision=10)` 的输出做 `json.loads`；pandas 2.3.3 的这个 ujson 浮点格式不是 `%.10f`。Rust 的 `pandas_json_float` 是按 `%.10f` 写的，边界与量级策略不一致。
- 建议 case：`research_precision_boundary`（上表前 4 行 + `1.5e-10`/`-0.0`）、`research_precision_extreme`（`1e-20`/`1e16`/大整数），以及单测直接锁 `pandas_json_float`。修法建议：以 pandas 2.3.3 实测为 oracle 反推 ujson 规则（或直接移植其 double 格式逻辑），不要用 `{:.10}` 近似；至少把 `-0.0` 归一为 `0.0`。若决定不复刻，按 ADR-002 需列 known-diff 并经用户同意。

### 3.3 日期/时间与数值 token

- **B. `pandas_numeric_raise` 空白/带空白 inf**（`ph_num_space/space2/inf_space/inf_lead`；`pandas_raise_tokens`）：
  - `" "`、`"  "`：Python `pd.to_numeric(series, errors="raise")` 抛 `ValueError: Unable to parse string "  " at position 0`；Rust 先 `trim` 成空串并返回 `NaN` → 后续统一为 `Invalid Tencent hfq OHLCV or date range`。经 `get_tencent_history` 两者都归一为 `unavailable or invalid`，但直接 `parse_history` 与自定义 `AkSource` 的 `get_history` 可见。
  - `" Inf "`、`" inf"`：pandas 解析失败（`ValueError`）；Rust 去空白后当 `inf` 接受 → 统一 invalid。注意 `pandas_numeric_coerce` 同样把 `" Inf "` 当 inf，而 pandas coerce 给 NaN；`get_history` 最终都 null/失败，仅 helper 级差异。
  - `"1e999"`、`"1e400"`、`"1_0"`、`"１２"`、`"nan"`、`"N/A"`、`" 12 "`、`".5"`、`"5."` 等两侧一致（本轮验证）。
  - 建议 case：`parse_history_whitespace_numeric`、`parse_history_inf_whitespace`；修法：raise 模式下仅真正空串 `""` → NaN；`" "`/`"  "` 报错；`inf` 只在无前后空白且为 `inf`/`infinity` 时接受（与 pandas 对齐）。
- **C. `parse_bound` 的 pandas 形式**（`ph_bound_*`；`ph_date_slash/short`）：
  - 接受但 Rust 拒绝（进而 `DateParseError`）：`2024-01-02T12`（hour-only）、`2024-1-2`（非零填充）、`2024-01-02 12:00:00,5`（逗号小数）、`20240102T120000`（基本 datetime）、`Jan 2 2024`（月份名），以及 `end` 侧的 `2024-01-03T12`/`2024-1-3`。其中 hour-only / 非零填充 / 基本 datetime 在 Python 侧分别导致「late bound → invalid range」或成功（`end` 侧），Rust 统一 `DateParseError`。
  - `parse_history` 行日期同样：`2024/01/02`、`2024-1-2` Python 接受，Rust `DateParseError`；`get_tencent_history` 与 `get_history` 的行/索引日期也受影响（`hfq_date_slash/short`、`hs_date_slash/short`、`ph_date_slash/short`）。
  - 注意：`get_tencent_history`/`get_history` 的 `start/end` 先经 `_date` 归一为 `YYYY-MM-DD`，所以这些只在**直接调用 `parse_history`** 或 **provider 行日期**处可见；`get_calendar` 的 `YYYY/MM/DD` 是 D15 同族。
  - 时区：`ph_bound_tz`（`2024-01-02T12:00:00+08:00`）两侧都是 `TypeError`（文本一致）；`hs_date_tz`（索引带时区）Python `TypeError: Invalid comparison between dtype=datetime64[ns, UTC+08:00] and Timestamp`，Rust `ValueError: Invalid or duplicate daily dates`。
  - 建议 case：`parse_history_hour_only_bound`、`parse_history_short_date_bound`、`parse_history_basic_datetime_bound`、`parse_history_flexible_date_row`、`history_slash_date_index`、`history_tz_index_error_class`；若坚持不做 pandas 全格式，至少在 `parse_history` 文档/类型层声明支持的子集并列为 known-diff。
- **D. `_time` 接受面残余**：见 §2 D14 与 `utils_time_forms`；建议 case `utils_time_hour_only`、`utils_time_lower_t`、`utils_time_underscore_sep`、`fast_news_hour_only_showtime`。
- **E. `_date`/`parse_bound` 的 `0000`/周日期边界**：本轮 `utils_date_forms` 未列差异（`0000-01-01`、`9999-W52-6`、`2024-W53-1` 等均一致）；保持。

### 3.4 腾讯解析（D17/D18 邻近）

- **全角数字字段**：`v_sh510300="...~１０~...~１２３~...~１２~..."`（`fields[3]="１０"`、`[6]="１２３"`、`[32]="１２"`）：Python `float()` 接受 Unicode 数字 → `latest_price:10.0, volume:123, change_pct:12.0`；Rust `parse_python_float_text` 仅 ASCII → 三个 `null`（`q_fullwidth_fields`；`get_quotes` 同 `gq_fullwidth_fields`）。建议 case：`tencent_quote_fullwidth_numbers`。修法：`_number` 侧按 Python `float()` 支持 Unicode 十进制数字（或至少明确 only-ASCII 为 known-diff；注意 D17 已为 symbol 支持全角）。
- **行情时间戳非 14 位**：`fields[30]="2026091815000"`（13 位）或 `"2026918150000"`（月份/日/秒单字符）→ Python `strptime` 接受（`2026-09-18 15:00:00`/`2026-09-18 15:00:00`）；Rust `parse_compact14` 要求恰好 14 位 ASCII 数字 → `market_date/quote_time=null`（`q_ts13/q_ts13b`；`gq_ts13`）。建议 case：`tencent_quote_short_timestamp`。真实端点通常给 14 位；低概率。
- **`_fetch_tencent_daily`**：`qfqday` 为真值非列表（`"abcdefg"`）→ Python 迭代字符全部 `len<6` → 返回 `[]`；Rust 返回 unavailable（`td_dict`）。`qfqday` 行 dict 且 ≥6 键 → Python `row[0]` 未捕获 `KeyError`；Rust 跳过（代码推断）。收盘全角 `"１１"` → Python `11.0`，Rust 跳过（`td_unicode_close`）。无生产调用方，建议仅记录/单测。
- **`get_quotes` 直接调用 `parse_tencent_quotes` 的 GBK 错误文本**：Python `'gbk' codec can't decode byte 0x80 in position 228: incomplete multibyte sequence`；Rust `'gbk' codec can't decode bytes in position: invalid byte sequence`（`q_gbk_80/4byte`）。`get_quotes` 只用类型名，故外部文本一致；若把 `parse_tencent_quotes` 当公共 API，需复刻 CPython 文案或文档化。

### 3.5 错误类型/文本（非成功分叉，但按 ADR-002 属差异）

- **fund ETF（`timeout=15`）连接失败**：`ConnectTimeout`（Python requests，本机拒绝连接/连接超时实测为 `ConnectTimeout`）vs Rust `ReadTimeout`（超时）或 `ConnectionError`（连接拒绝）→ provider 文本 `failed (ConnectTimeout)` vs `failed (ReadTimeout)`/`failed (ConnectionError)`（`hs_connect_timeout`）。读超时路径两侧都 `ReadTimeout`（`hs_timeout` 一致）。建议 case：`etf_connect_timeout_error_name`；修法：transport 区分 connect/read/total 错误并映射为 `ConnectTimeout`/`ReadTimeout`，连接失败在带 timeout 的请求上按 requests 行为区分。
- **stock news（`curl_cffi`）超时**：Python 抛 `curl_cffi...Timeout` → `failed (Timeout)`；Rust 映射 `ReadTimeout`（`sn_timeout`）。连接拒绝两侧都 `ConnectionError`（`sn_connection` 在改为 `URLError` 后一致）。建议 case：`stock_news_timeout_error_name`。
- **中文 keyword（`Referer` 含非 ASCII）**：`get_news(keyword="贵州茅台")` → Python `requests`/`curl_cffi` 在发送前 `UnicodeEncodeError`（`'latin-1' codec can't encode...`）→ provider `failed (UnicodeEncodeError)`；Rust reqwest 头值非法 → `OSError` → provider `failed (ConnectionError)`（本机拒绝端口验证了两侧都在联网前失败）。即原实现在中文 keyword 下也不可用，但错误类需对齐或接线层限制 keyword 为 ASCII/代码。建议 case：`stock_news_nonascii_keyword_error_class`（mock 不好表达时放 `http_adapter_test`/本地回环）。
- **非 2xx**：`hs_status_404`（`requests` fake 返回 404 的合法 JSON）：Python 照常解析成功；Rust `failed (HTTPError)`。已知 known-diff，但此前没有差分证据，建议纳入 known-diff 列表或改语义。
- **解析 `parse_tencent_quotes` 的 GBK 文本**见 §3.4。
- **`format_quotes_for_llm` 的 `market_date: ""`**：Python 过滤 falsy → `data_date:null`；Rust 过滤 `None` 才丢 → `data_date:""`（`fq_empty_market_date`）。真实行情不会给空串，仅直接 API；建议 `format_quotes_empty_market_date`，修法一行（过滤空串）。
- **DNS 失败映射**（代码推断，未稳定实测）：`map_reqwest_error` 对 DNS/其他非 connect 错误返回 `OSError`；Tencent 侧 Python `urlopen` 通常包成 `URLError` → `failed (URLError)`，Rust 为 `failed (OSError)`；AK 侧 `OSError`→`ConnectionError`，与 `requests` 的 `ConnectionError` 一致。建议未来统一 `is_connect`/DNS 映射。

### 3.6 新浪日历解码（malformed payload）

- 合法 payload：与既有 fixture/首轮 318 例及本轮种子一致；`decode_calendar_response` 的提取（`split("=")[1].split(";")[0].replace('"',"")`）在空/无等号时与 Python 类一致（`cal_no_equals` 两侧 IndexError；`cal_empty` 两侧 ValueError）。
- 721 个变异 payload（截断、随机字符、非法字符、长 run、`A` 串、错误头）：**61 个日期列表不同、122 个成功/失败状态不同**。典型：
  - 非法字符：`LC/j8CI9C/ZA#AAADAAW...`（`#` 不在字母表）：Python JS `c.indexOf(ch)=-1` 仍返回一段日期（`1992-05-04,2024-01-02,...`）；Rust `BitReader::new` 直接 `ValueError`。
  - 截断：`LC/j8CI9C/`：Python 返回 2024-01-02..2024-02-08；Rust 只返回 `1992-05-04,2024-01-02`。原因：JS `w()` 在流末尾返回短数组/`undefined`（`w([3*r.l])[0]` → `NaN` 倒计数会一直 push 到范围末尾），Rust 把缺位读成 0。
  - `LC/` → JS 返回 `undefined`，`py_mini_racer` 抛 `WrongReturnTypeException`；Rust `ValueError`（错误类不同）。
  - 非法字符导致 JS 解出超范围日期（如 2081/2262 外）→ pandas `OutOfBoundsDatetime`；Rust 可能返回另一段合法日期（`ERR/OK`）。
- 影响：真实新浪响应应为合法字母表且完整，正常路径风险低；但 `REVIEW-FIXES`/`PORT-NOTES` 说「malformed 未穷举」现在可具体化为「不等价」，不要宣称解码器对所有 payload 等价。建议：在 `PORT-NOTES`/差分说明中写清「仅完整合法 payload」；若要复刻，需移植 JS `indexOf(-1)`、`w()` 截断语义与 `undefined → NaN` 计数；不建议为此投入，除非要解析历史/异常响应。建议单测：`calendar_truncated_matches_js`（标注 known-diff）或把 malformed 明确为拒绝。

## 4. 网络/传输层复核

- **代理**：`ReqwestTransport::new()`（`use_system_proxy=true`）在本机回环实测读取 `HTTP_PROXY`/`http_proxy` 并发往 mock 代理，返回 200；`without_proxy()` 不读取环境代理且绕过（`rawget` 不走代理）。`hyper-util` 源码也显示 `from_env`（`ALL_PROXY`/`HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` 大小写）再叠加 Windows/macOS 系统代理；`win::with_system` 仅在 env 为空时用注册表 `ProxyServer`，且 `ProxyEnable=0` 时直接返回。Windows 系统代理注册表路径本轮未在本机开启验证（只验证 env 路径与源码）；生产若依赖注册表代理，建议 opt-in 实测。
- **TLS/CA**：`rustls-tls-native-roots` + `rustls-tls-webpki-roots`，`tls_built_in_native_certs(true)` + `tls_built_in_webpki_certs(true)` 已编译；未做真实 HTTPS/企业 MITM 测试。`SSL_CERT_FILE`/`REQUESTS_CA_BUNDLE` 不生效（与 Python 习惯不同），需文档化。
- **重定向**：同主机 ≤10 跳、仅 http/https 被跟随并透传 header（`transport_test` 通过 + 本轮重跑）；跨主机被拒绝（返回 `URLError`，AK 映射为 `ConnectionError`，Tencent 为 `failed (URLError)`）；Python `requests` 默认跨主机跟随、`urllib` 10 跳。属 `REVIEW` 已述的安全差异，本轮确认仍存在且是**有意**的；未做 11 跳/跨域 live 测试。
- **重试**：`.retry(reqwest::retry::never())`；`non_2xx_is_http_error_and_is_not_retried` 通过（500 只发 1 次）。
- **超时**：总时限语义（Tencent 5s、ETF 15s、其他 AK 300s + 外层 30s）；`transport_test` 超时用例通过。慢滴流与 Python per-read 超时的差异仍是 known-diff；`HttpAkSource::call_timeout` 与 `DataClient::with_timeouts` 需同步配置的注意事项仍成立（默认值一致）。
- **压缩**：本地 gzip 响应实测 Rust 解压得到 32 字节原文（与 Python `requests` 一致）；`deflate` 同理走 reqwest；`br`/`zstd` 未启用、不会请求（Python `curl_cffi` 会请求 `br,zstd`，`requests` 请求 `gzip,deflate`）；`stock_news` 若服务端仍回 br/zstd 则 Rust 会按未压缩解析 → 已知未验证。
- **HTTP 版本/Header**：Rust 仅 HTTP/1.1；AK `requests`/`curl_cffi` 可能 HTTP/2、浏览器指纹；`stock_news` Python 发送完整 Chrome 头（含硬编码一次性 Cookie、`sec-ch-ua*`、`accept-language`、`br/zstd`），Rust 只发 UA/Referer/accept；其余 AK 端点 Python 发送 `python-requests/x` 默认头，Rust 不带。反爬/可达性仍未 live 验证，不可宣称生产可达。
- **字节上限**：代码为 AK 64 MiB、quotes 32 MiB、legacy daily 32 MiB、hfq 2,000,000；Python 仅 hfq 有 2M 上限。`hfq` 上限实测对齐；其余为 known-diff 安全边界（`REVIEW-FIXES` 已列，仍未经用户逐项确认）。非 2xx 且超限时 `http_get` 先读 body 再判状态（超限报 TooLarge 而非 HTTPError）仍是已知顺序差异。
- **非 2xx**：见 §3.5；AK 侧 `requests` 不 `raise_for_status` 而 Rust 统一 `HTTPError`，证据 `hs_status_404`。

## 5. `allocation`/`screen` 专项

- 既有 11 个差分 case 全过；`snapshot_id` 与 Python `Store.save_snapshot` 的 3 次校验通过；`store_hash_checked: 3`。
- 本轮新增 **DataClient 端到端**（`alloc_e2e_rebalance`、`alloc_e2e_wait`、`screen_e2e`）：keyed AK 源返回 calendar（`2026-05-01..2026-10-02` 的工作日）与 10 只 ETF 的 61+ 行 `日期/开盘/最高/最低/收盘/成交量`；经 `DataClient::get_calendar` → `get_history`（AK 行 → `DailyFrame`）→ `validate_frame` → 动量/权重/快照/哈希 → `screen_etfs` 合并本地 mock 行情。三例与 Python 输出**逐字节一致**（含 `snapshot_id`、`target_weights` 顺序、`cash_weight`、warnings、`_snapshot`）。说明「适配器行 → allocation」端到端在约定形状下已通。
- 仍未验证/保留：
  1. 真实 AK 行形状（含 null/短行/数值类型）进入 allocation 的失败路径与 warning 文本；本轮只用合成行。
  2. 4 并发完成顺序、超时后迟到结果、worker panic 对 allocation 的影响（无单测；代码审阅未发现新问题）。
  3. 自定义 `MarketData` 的 `now`/非 `ValueError` 错误边界、`screen_etfs` 非 `ValueError` 上抛、`get_quotes` 自定义 `missing` 排序（真实路径已修，但自定义接口仍待单测）；`missing`/warnings 与 `data` 的顺序依赖 `BTreeMap`（与 Python `sorted` 一致）。
  4. `AllocationResult::to_json()` 仍走 `PyJson::dumps`（allow_nan=True）；`canonical_dumps` 在 hash 路径拒绝非有限。若未来自定义 `MarketData` 塞入 NaN 到 `data`/weights，`to_json` 会输出非法 JSON token；建议在 `to_json` 前做 finite 校验或文档化（`REVIEW` §5.7 已提，未变）。

## 6. 建议新增 case 与修复顺序

**先修（影响成功/失败或真实数值）**：
1. `research` 页 `data` 为对象/非 dict 列表：`research_page2_empty_object`、`research_page2_dict_lists`、`research_page2_list_non_dict`；修 `stock_research_report_em` 把 `{}` 当空 DataFrame、支持 dict-of-lists（与 pandas 一致）。
2. `pandas_json_float` 对齐 pandas 2.3.3：`research_precision_boundary`、`research_precision_extreme`、`pandas_float_edges`；把 `-0.0`→`0.0`、极值/边界按 pandas 实测规则重写。
3. `parse_history`/`pandas_numeric_raise`：`parse_history_whitespace_numeric`、`parse_history_inf_whitespace`、`parse_history_hour_only_bound`、`parse_history_short_date_bound`、`parse_history_basic_datetime_bound`、`parse_history_flexible_date_row`。
4. 公告形状：`notice_columns_string`、`notice_codes_columns_missing_same_page`、`notice_ann_type_nonnumeric`、`notice_ann_type_missing`、`notice_total_hits_fractional`、`notice_total_hits_negative`、`notice_date_numeric`、`notice_codes_object`。
5. 新闻/基金容器：`fast_news_empty_object`、`fast_news_dict_lists`、`stock_news_empty_object`、`stock_news_dict_lists`、`fund_dict_lists`、`stock_news_numeric_title`、`stock_news_numeric_code`。
6. 腾讯：`tencent_quote_fullwidth_numbers`、`tencent_quote_short_timestamp`、`format_quotes_empty_market_date`；legacy `td_dict`/`td_unicode_close` 可只做单测。
7. 错误映射：`etf_connect_timeout_error_name`、`stock_news_timeout_error_name`、`stock_news_nonascii_keyword_error_class`；并把 `hs_status_404`（非 2xx）作为 known-diff 或改语义。

**其次（文档/已知差异确认）**：
- D15（`get_calendar` 非规范化/带时区/整数）、整型历史 JSON（`history_int_columns`/`hfq_row_int`）、`get_history`/`parse_history` 的 YYYY/MM/DD 与短日期、`currentYear` 非 int、`TotalPage` bool、`index` 字段、公告/基金数字日期、`format_quotes` 空串、`1e40` 成交量、日历 malformed、非 2xx、字节上限、`endTime` 宿主体/`+08`、`_` round/truncate、`parse_history` 签名、panic→ProviderError。
- 若要宣称「直接端口完成」，应在 `PORT-NOTES`/`REVIEW-FIXES` 的 residual 清单中补齐本轮新增项，并在 `rust/MAP.md` 登记时附本报告。

**测试位置**：主要放 `tests/differential.py`（原 Python 输出为 golden，先确认不污染旧行）与 `tests/data_test.rs`/`http_adapter_test.rs`（形状/错误类/数值边界）。`tests/differential.py` 当前 `fake_get` 忽略 `status`，新增非 2xx 证据需扩展 fake（本次用临时 runner 验证，不改仓库脚本）。

## 7. 复现材料与说明

- 仓库外临时目录 `C:\Users\29185\AppData\Local\Temp\qdata-review2\`：
  - `runner.py`：228 case 生成 + Python 执行 + 调用 Rust harness + 对比；输出 `cases.json`、`py_out.jsonl`、`diffs.txt`。
  - `harness/`（`Cargo.toml` + `src/main.rs`；`CARGO_TARGET_DIR` 复用首轮 harness 的 target）：`cases` / `gbkfile` / `calfile` / `rawget` / `sysget` 模式。
  - `extra_checks.py`：`gbk`（穷举）、`cal`（721 payload）、`url`（PreparedRequest/curl_cffi vs RecordedRequest）、`net`（非 ASCII 头、env 代理）。
  - `exp_*.py`、`net_more.py`：pandas `to_numeric`/`to_json`/`Timestamp`/`fromisoformat` 表，`urllib`/`requests`/`curl_cffi` 本机超时/拒绝/错误类型，gzip 回环。
  - 运行：`cd <repo>; $env:PYTHONPATH='src'; .venv\Scripts\python.exe %TEMP%\qdata-review2\runner.py`；`.venv\Scripts\python.exe %TEMP%\qdata-review2\extra_checks.py all`。
- **事故披露**：`screen_e2e` 初版遗漏 mock `data.get_quotes`，曾对 `https://qt.gtimg.cn/q=...` 发出一次真实 HTTPS 请求（返回了实时名称/价格）；该次输出未用于本报告任何结论，随后已改为本地 mock 行情并重跑，三例 e2e 结论均来自 mock 重跑。除此之外本轮没有真实外网请求：代理/头部/拒绝连接/gzip 测试只连本机回环或已关闭端口；`example.invalid` 只经本机 mock 代理；GBK/日历/228-case 全部离线。本轮未改源码/tests/fixtures/golden/Python，未 commit/push。
- 两个后续建议的快速验证（未跑，避免联网）：真实端点 live probe（opt-in、原始字节存仓库外）；Windows 系统代理/企业 CA 的本机验证。
