# qagent 行情/信息目录数据层：Rust 重写调研

调研日期：2026-12-19。范围：`src/qagent/data.py`、`paper_data.py`、`tests/test_data.py`、`tests/test_paper_data.py`、`docs/DEVELOPMENT.md`，以及 `strategy.py` / `backtest.py` / `paper.py` / `episode.py` 对这些接口的调用方式。

约束与核实方式：

- 本调研未发起任何真实行情、新闻、公告或日历请求；仓库源码与测试是行为契约的唯一权威。
- Python 侧 AKShare 版本由 `pyproject.toml`（`akshare>=1.18,<2`）和 `uv.lock`（`akshare 1.18.96`）锁定；下文 AKShare 端点、参数、字段解析均直接读取本机 `.venv/Lib/site-packages/akshare/` 中 1.18.96 源码，不依赖记忆或二手博客。
- Rust crate 事实来自 crates.io API、docs.rs 页面、GitHub 仓库与 crates.io 分发包源码（已解包核对函数实现、参数、字段和依赖）。版本号为 2026-12-19 查询结果。
- 腾讯 `qt.gtimg.cn` / `web.ifzq.gtimg.cn` 未找到官方接口文档。字段含义只写 qagent 源码和测试能确认的部分；其余标为未验证。
- 标“未验证”的内容不得在实现时当作事实使用，需先做一次记录原始响应的 opt-in 探测。

---

## 1. 现有能力与调用点

`data.py` 白名单 `APIS`（七个接口，来自 `src/qagent/data.py:23-25`）：

| 能力 | 函数 | AKShare 接口 | 主要调用方 |
|---|---|---|---|
| 财经快讯 / 个股新闻 | `get_news(keyword='', days=7, limit=20)` | 空关键词 `stock_info_global_em`；非空 `stock_news_em` | `agent.py` 工具、`planning.py` |
| 实时批量快照 | `get_quotes(symbols)` | 非 AKShare：腾讯 `qt.gtimg.cn` | `agent.py`、`screen_etfs`、`planning.py`（建方案/复盘） |
| ETF 后复权日线（默认源） | `get_history(symbol, start, end, adjust='hfq')` | `fund_etf_hist_em` | `backtest.py`、`paper.py`、`episode.py`、`get_etf_allocation` |
| ETF 后复权日线（腾讯源） | `paper_data.get_tencent_history(...)` | 非 AKShare：腾讯 `web.ifzq.gtimg.cn` | `paper.py`、`episode.py` 当 `history_source='tencent'` |
| 交易日历 | `get_calendar()` | `tool_trade_date_hist_sina` | `backtest.py`、`paper.py`、`episode.py`、`get_etf_allocation`、`data.screen_etfs` |
| 公司公告目录 | `get_disclosures(symbol, kind='company', start='', end='', limit=20)` | `stock_individual_notice_report` | `agent.py` |
| 基金定期报告目录 | `get_disclosures(..., kind='fund')` | `fund_announcement_report_em` | `agent.py` |
| 研报目录 | `get_research_reports(symbol, limit=20)` | `stock_research_report_em` | `agent.py` |
| 固定池周轮动目标 | `get_etf_allocation(now=None)` | `fund_etf_hist_em` + `tool_trade_date_hist_sina`；组合计算在 `strategy.py` | `planning.py`、CLI allocation、`screen_etfs` |
| 观察视图 | `screen_etfs(limit=3)` | `get_etf_allocation` + 腾讯快照 | `agent.py` |

固定 ETF 池 `ETF_UNIVERSE`（`data.py:17-22`）：`510300 沪深300`、`510500 中证500`、`159915 创业板`、`588000 科创50`、`512480 半导体`、`512880 证券`、`513100 纳斯达克100`、`513500 标普500`、`518880 黄金`、`511260 十年期国债`。`strategy.py`：`LOOKBACK=60`、`TOP_K=2`、`REBALANCE='weekly'`、`INVESTED_WEIGHT=.99`，策略/池版本均为 1。

`docs/DEVELOPMENT.md:27,37,44,79` 明确的产品口径：只取有界公开数据；失败/空结果不伪装成数据；目录不等于正文；实时快照不是 Level-2；严格错误；单次有界请求、不重试；只接受同一来源的后复权（hfq）研究价格，不回落未复权或前复权，不缩池填造；缺日由日历校验拒绝；`_snapshot` 落库后从模型可见载荷移除。

---

## 2. 通用输入、错误与缺失语义

### 2.1 输入校验（`data.py`）

| 校验 | 规则 |
|---|---|
| `symbol` | `isinstance(str)` 且 `re.fullmatch(r"[0-9]{6}")`，否则 `ValueError("symbol must be a six digit code")` |
| `limit` | 类型必须恰为 `int`（`type(limit) is int`）且 `1..50`；`screen_etfs` 为 `1..5` |
| `days` | `type(days) is int` 且 `1..365`；`keyword` 必须是 `str` 且长度 `<= 100`，否则 `ValueError("Invalid news query")` |
| 日期 | `date.fromisoformat(value).isoformat()`，必须 `YYYY-MM-DD` 且真实存在 |
| `get_disclosures` | `start`、`end` 均为空或日期；两者都非空时 `start <= end`；`kind in {"company","fund"}` |
| `get_quotes` | 必须是 `list`，长度 `1..20`，元素去重后数量等于原长度；逐个转 `str` 后按 `[0-9]{6}` 校验；错误信息 `"Specify 1..20 unique ETF symbols"` |
| `get_history` / `get_tencent_history` | `start <= end` 且 `adjust == "hfq"`，否则 `ValueError("Require start <= end and hfq research prices")` |
| `screen_etfs` | `limit` 为 `1..5` 的 `int` |
| `get_etf_allocation(now)` | `now` 必须是带 tzinfo 且 `utcoffset()` 非空的 `datetime`，否则结果进入 `data_blocked` 并记录 warning |

Rust 重写应保持这些边界和错误类别（映射为 `ValueError` / `TimeoutError` 对应错误），不要把非法输入变成空数据。

### 2.2 错误与超时

- `_call(name, **kwargs)`：只允许 `APIS` 内的名字；在守护线程中调用 AKShare，主线程 `join(CALL_TIMEOUT=30s)`。超时抛 `TimeoutError(f"AKShare {name} exceeded {CALL_TIMEOUT}s")`，迟到的线程结果被丢弃。Provider 抛出的任何异常都被转换为 `ValueError(f"AKShare {name} failed ({异常类型名}); no data available")`，并以 `from None` 切断异常链。AKShare 不可导入时同样按 provider 失败处理。
- **不能把空 DataFrame/空列表当成功**：`get_history` 检查 `frame.empty or 缺列` 并抛错；`get_calendar` 检查空/缺 `trade_date` 并抛错；`get_news` 等返回 `items=[]` 时 `_envelope` 追加 `"No matching records returned; this does not establish that no event exists."`；`get_quotes` 缺失代码进 `missing` 并置 `status="partial_success"`。
- 腾讯快照：仅捕获 `OSError`、`TimeoutError`、`UnicodeError`、`URLError`，转 `ValueError(f"Tencent realtime quotes failed ({type(exc).__name__})")`。无重试。
- 腾讯历史：任何异常最终对外都是 `ValueError("Tencent hfq history unavailable or invalid")`；网络层失败是 `ValueError(f"Tencent hfq history failed ({type(exc).__name__})")`。注意响应超限的 `ValueError("Tencent history response exceeds the size limit")` 是在同一 `try` 内抛出的，会被后面的 `except Exception` 重映射为 `"unavailable or invalid"`（`paper_data.py:46-54`）。
- `get_etf_allocation`：所有异常被捕获并转成 `status="data_blocked"` 的结果，不向上抛；`ValueError`/`TimeoutError` 的文本进入 `warnings`，其他异常只写异常类型名。失败时保留 `target_weights={}`、`cash_weight=None`、`snapshot_id=None`、`missing`（失败的标的）和固定模板字段。
- `screen_etfs`：仅当报价请求抛 `ValueError`/`TimeoutError` 时转 `partial_success`，把已选标的全部放入 `missing` 并附加 warning；不会用部分报价缩小池或改权重。
- Rust 建议：定义 `DataError::{InvalidInput, Timeout, Provider, InvalidPayload, Missing}`，在边界处转成与 Python 等价的错误文本/类别；对腾讯历史保持“最终统一错误”的可观察行为。超时用 `tokio::time::timeout` 真正取消 future（比 Python 线程只能丢弃结果更强），超时值仍分别对齐 30s 与 5s。

### 2.3 通用信封（`_envelope` / `_item` / `_time`）

- 目录/新闻信封：`{"items": [...], "source": "AKShare/<api>", "fetched_at": UTC ISO, "warnings": [...]}`。
- `_item(row, title, time, url, source_type, status, content=None)` 产出：`title`（候选键第一个非 `None` 值，否则 `"Untitled"`，再 `str`）、`source_type`、`url`（候选键，可为 `None`）、`published_at`（`_time` 成功则 ISO，否则 `None`）、`content`（显式 content 或标题，`str`）、`content_status`、`raw`（原始行，保留）。**模型上下文只接收 `format_quotes_for_llm` 压缩后的报价，不接收原始 provider 行**；目录项仍保留 `raw`。
- `_time(value)`：空值返回 `None`；把字符串中的 `Z` 换成 `+00:00` 后按 ISO 解析；无时区的时间按 `MARKET_TZ=+08:00` 补齐；解析失败返回 `None`。因此日期型 `"2026-09-01"` 会变成 `2026-09-01T00:00:00+08:00`。`published_at` 未知时 `_envelope` 追加 `"Some publication times are unknown; fetched_at is not publication time."`。
- `_now()` 为 UTC aware datetime；`fetched_at` 用 UTC ISO；市场日期/周信号用 `+08:00`（`Asia/Shanghai`，固定偏移，无夏令时）。
- `_number(value)`：`float()` 后仅接受有限值，否则 `None`（`"nan"`、`inf`、非法字符串、`None` 均为 `None`）。
- 所有 JSON 输出要求 `allow_nan=False`（测试用 `json.dumps(..., allow_nan=False)` 断言），Rust 侧不得输出 `NaN`/`Infinity`。

---

## 3. 各能力：来源、输入输出契约

### 3.1 财经快讯（空关键词）：`stock_info_global_em`

Python 1.18.96 实现（`.venv/Lib/site-packages/akshare/stock_feature/stock_info.py:61-93`，上游仓库 https://github.com/akfamily/akshare ）：

```text
GET https://np-weblist.eastmoney.com/comm/web/getFastNewsList
params: client=web, biz=web_724, fastColumn=102, sortEnd="",
        pageSize=200, req_trace=1710315450384
headers: 无显式 header（requests 默认 UA）
```

- 响应 JSON：`data.fastNewsList[]`，取 `title`、`summary`、`showTime`、`code`；`code` 拼成 `https://finance.eastmoney.com/a/{code}.html`；输出列 `标题`、`摘要`、`发布时间`、`链接`。
- qagent 映射：`title` 取 `"标题"`；`published_at` 取 `"发布时间"`；`url` 取 `"链接"`；`content` 取 `"摘要"`；`source_type="news"`、`content_status="summary"`。
- 固定 warning：`"Provider returns a limited recent feed, not exhaustive date-range coverage."`。该接口没有日期参数；`days` 仅用于客户端过滤，不能宣传为完整历史覆盖。
- qagent 过滤：`published_at` 为空 → 丢弃并追加 `"Excluded news with unknown publication time; freshness cannot be verified."`；晚于当前 UTC → 丢弃并追加 `"Excluded future-dated news; provider timestamp requires verification."`；只保留 `stamp >= now - timedelta(days=days)`；按 `published_at` 降序；截断 `[:limit]`；warning 去重保序。
- 注意：`showTime` 的具体格式未在仓库或 AKShare 源码中给出示例（AKShare 不作转换）；qagent 测试直接传入 `"2026-09-16 08:00:00"` / `"2026-09-01"` / `"unknown"` 这类字符串。真实格式未验证，Rust 解析器至少需支持 `YYYY-MM-DD HH:MM:SS`、`YYYY-MM-DD`、RFC3339；其它格式按 `None` 处理并丢弃/告警，保持“未知时间不等于发布时间”的语义。

### 3.2 个股新闻（非空关键词）：`stock_news_em`

Python 1.18.96 实现（`.venv/.../akshare/news/news_stock.py:15-118`）：

```text
GET https://search-api-web.eastmoney.com/search/jsonp
params:
  cb    = "jQuery35101792940631092459_1764599530165"   # 固定回调名，Python 用 strip 去掉
  param = json.dumps({...}, ensure_ascii=False)
    {"uid":"","keyword":<symbol>,"type":["cmsArticleWebOld"],
     "client":"web","clientType":"web","clientVersion":"curr",
     "param":{"cmsArticleWebOld":{"searchScope":"default","sort":"default",
       "pageIndex":1,"pageSize":10,"preTag":"<em>","postTag":"</em>"}}}
  _     = "1764599530176"
headers: curl_cffi 浏览器伪装（Chrome 142 UA、accept-encoding、host、referer
         https://so.eastmoney.com/news/s?keyword=<symbol>、一长串硬编码 Cookie 等）
```

- **重要**：锁定版本在此接口使用 `curl_cffi.requests`（浏览器 TLS/指纹伪装）并附带硬编码 Cookie，不是普通 `requests`。这是反爬约束的第一手证据；Cookie 是一次性/会过期的，不应复制进 Rust 源码。普通 `reqwest` + 自定义 UA 是否可用，本次未验证。
- 响应为 JSONP：`<cb>({...})`；解析后取 `result.cmsArticleWebOld[]`，字段：`date`、`mediaName`、`code`、`title`、`content`、`image`。Python 拼 URL：`http://finance.eastmoney.com/a/{code}.html`（注意是 `http`，不是 `https`）；标题和正文去除 `(<em>`、`</em>)`、`<em>`、`</em>`；正文去 `\u3000`、`\r\n`→空格。输出列：`关键词`、`新闻标题`、`新闻内容`、`发布时间`、`文章来源`、`新闻链接`。
- qagent 映射：`title` ← `"新闻标题"`；`published_at` ← `"发布时间"`；`url` ← `"新闻链接"`；`content` ← `"新闻内容"`（缺失才回退 `"摘要"`）；`source_type="news"`、`content_status="summary"`。过滤、排序、warning 同 3.1。
- 搜索词并非只限六位代码：`get_news` 只校验 `keyword` 为长度 `<=100` 的字符串；工具描述建议传六位代码或空。搜索接口可能返回同名/相关公司新闻；不要把它当作某只 ETF 的精确新闻全集。
- 结论：Rust 侧可复用 JSONP 剥离与 `<em>` 清理逻辑，但网络层受反爬影响最大；在未做记录式 live probe 前，不能承诺纯 `reqwest` 可达。

### 3.3 ETF 后复权日线（默认源）：`fund_etf_hist_em`

Python 1.18.96（`.venv/.../akshare/fund/fund_etf_em.py:220-317`）：

```text
GET https://push2his.eastmoney.com/api/qt/stock/kline/get
params:
  fields1 = f1,f2,f3,f4,f5,f6
  fields2 = f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61,f116
  ut      = 7eea3edcaed734bea9cbfc24409ed989
  klt     = 101   # daily；102 weekly；103 monthly
  fqt     = 2     # hfq；1 qfq；0 不复权
  beg     = YYYYMMDD
  end     = YYYYMMDD
  secid   = "<market>.<symbol>"；market = 1 当 symbol 以 5/6 开头，否则 0
            （键缺失异常时先回退 1，再在 data 为空时回退 0）
```

- `requests.get(url, timeout=15, params=params)`；`data` 为空或 `data.klines` 为空时返回空 DataFrame。
- 响应 `data.klines[]` 是逗号分隔的 11 字段：`日期,开盘,收盘,最高,最低,成交量,成交额,振幅,涨跌幅,涨跌额,换手率`（qagent 只取前五列+成交量；顺序为 `日期, 开盘, 收盘, 最高, 最低, 成交量`，rename 后必须映射为 `Open, High, Low, Close, Volume`，**收盘在最高/最低之前**）。AKShare 用 `pd.to_numeric(errors="coerce")` 转数值；qagent 随后用 `pd.to_numeric(errors="raise")` 严格化。
- `get_history` 参数与校验（`data.py:386-413`）：调用 `period="daily"`、`start_date`/`end_date` 去连字符、`adjust="hfq"`；要求列 `{"日期","开盘","最高","最低","收盘","成交量"}` 齐全且非空；索引转 `DatetimeIndex`（`errors="raise"`）后：无重复、无 NaT、全部为日初（normalized）；各列可转数值；全部有限且 `> 0`（成交量也必须 `>0`，零量直接拒绝）；`High >= max(Open,Close,Low)` 且 `Low <= min(Open,Close,High)`；所有日期落在 `[start, end]`；按日期升序。**不补缺日**：缺日不在这里报错，留给 `validate_frame(expected)` 对比交易日历后拒绝（测试 `test_history_rejects_invalid_without_filling` 明确断言）。
- 输出 DataFrame：索引 `DatetimeIndex`（naive、日初），列 `["Open","High","Low","Close","Volume"]`，`attrs = {"source":"AKShare/fund_etf_hist_em", "fetched_at": UTC ISO, "adjust":"hfq", "symbol":symbol}`。
- 已知可用性风险：`docs/VALIDATION.md:99-114` 记录该接口 2026-09 首次探测成功 22 行，后续复测出现 `ProxyError`，直连仍超时/`ConnectionError`；`docs/DEVELOPMENT.md:106` 同样记录。Rust 需把失败作为明确错误，不做静默缓存或换源。

### 3.4 ETF 后复权日线（腾讯源）：`paper_data.get_tencent_history`

源码：`paper_data.py`。仅在 `paper.create_session` / `episode.create_episode` 选择 `history_source='tencent'` 时使用；测试未覆盖网络，`tests/test_paper_data.py` 直接测 `_parse_history`。

```text
GET https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=<param>
param = "<market_symbol>,day,<start>,<end>,640,hfq"（逗号不编码，其余按 URL 编码）
market_symbol = "sh" + symbol（symbol 以 "5" 开头）否则 "sz" + symbol
headers: User-Agent: qagent/0.1 ; Referer: https://gu.qq.com/
timeout: QUOTE_TIMEOUT = 5s
读取上限: read(2_000_001) 字节，>2_000_000 拒绝
```

- 响应 UTF-8 JSON；必须取 `data.<market_symbol>.hfqday`，且必须是长度 `1..640` 的 list；每行必须是长度恰为 6 的 list；逐行转 `Date, Open, Close, High, Low, Volume`（**注意顺序：开盘、收盘、最高、最低、成交量**；`test_paper_data.py:7-11` 断言 `["10","11","12","9","100"]` → Open=10, High=12, Low=9, Close=11, Volume=100）。
- 拒绝：`hfqday` 缺失（只返回 `day`/`qfqday` 时也不行，`test_never_falls_back_to_unadjusted_or_qfq_data`）；行结构错误；日期重复/NaT/带时区/非日初/越界；非有限/非正价格或成交量；OHLC 关系非法。异常统一为 `ValueError`。
- `attrs`：`source="Tencent Finance/web.ifzq.gtimg.cn/hfqday"`、`fetched_at`、`adjust="hfq"`、`symbol`、`limitation="Retrospectively downloaded adjusted research prices, not a point-in-time archive"`。
- 真实历史证据：`docs/VALIDATION.md:25` 记录显式请求 hfq 时 510300 返回 345 条 `hfqday`；512880 只返回 `day` 而无 `hfqday`，因此固定十只池快照创建受阻。不得缩池或用 `day`/`qfqday` 代替。
- `data.py:163-187` 还保留 `_fetch_tencent_daily(symbol, count=70)`：`param=<market_symbol>,day,,,70,qfq`，读 `data.<symbol>.qfqday`，只返回 `(day, close)`。grep 显示除定义与 `test_data.py:238-247` 外没有调用方；它是旧内部测试入口，不是公开能力，Rust 可删除或仅保留为 `#[cfg(test)]` 兼容解析。
- `docs/DEVELOPMENT.md:79` 明确：单次 5s 请求、640 根上限、无重试、无其他口径回退；失败时固定池账户/回合创建失败，不静默处理。

### 3.5 交易日历：`tool_trade_date_hist_sina`

Python 1.18.96（`.venv/.../akshare/tool/trade_date_hist.py:19-39`）：

```text
GET https://finance.sina.com.cn/realstock/company/klc_td_sh.txt
无显式 params / headers
```

- 响应不是逗号分隔的明文日期列表：Python 取 `r.text.split("=")[1].split(";")[0].replace('"','')` 得到一段编码文本，然后用 `py_mini_racer` 执行 `akshare/stock/cons.py:239-683` 中的 **443 行 JS 解码函数 `hk_js_decode` 的 `d()`**（Sina 位打包格式）解出记录，再取列 `trade_date`。
- 解码后额外手动追加 `1992-05-04`（注释：该日为交易日但新浪返回的日历缺该日），整体排序，输出 `trade_date` 为 `datetime.date`。
- qagent `get_calendar()`（`data.py:416-424`）：要求 `trade_date` 列存在且非空；`pd.to_datetime(errors="raise")`；拒绝重复/NaT；升序返回 `pd.DatetimeIndex`（naive、日初）。
- 消费者对日历的要求（`strategy.py:13-26`、`backtest.py:89-99`、`paper.py:191-205`、`episode.py:220-229`、`data.py:260-273`）：
  - 非空、无 NaN、无重复、单调递增、无时区、全部日初；
  - 覆盖请求区间与下一交易日（`calendar[0] <= first` 且 `calendar[-1] > last`）；
  - 60 会话预热（`get_etf_allocation`）/ 66 会话（episode）/ 回测 `lookback+1`；不足即拒绝；
  - 周信号：`weekly_schedule` 把“本周最后交易日”和“下周首个交易日”配对。用 pandas `to_period("W-FRI")` 判断跨周；信号日为区间内最后一个交易日，执行日为下一交易日。Rust 用 `chrono` 复刻 W-FRI 时，同一周等价于“日期所在的周五结束周”；周六/周日归属下一周五结束的周。需要单独单测固定样例（周五→周一、短周、节假日跨周）。
- 真实数据量：`docs/VALIDATION.md:98,106` 记录 2026-09 返回 8797 个交易日；`docs/DEVELOPMENT.md:27` 要求每次检查覆盖终点，不得假设固定终点。

### 3.6 公司公告目录：`stock_individual_notice_report`

Python 1.18.96（`.venv/.../akshare/stock_fundamental/stock_notice.py:17-130,151-170`）：

```text
GET https://np-anotice-stock.eastmoney.com/api/security/ann
params:
  sr=-1, page_size=100, page_index=<1..>, ann_type=A, client_source=web,
  f_node=0 ("全部"), s_node=0,
  stock_list=<security>（若给出）,
  begin_time=<begin_date>（若给出；原样传，YYYYMMDD）,
  end_time=<end_date>（若给出；原样传，YYYYMMDD）
```

- 响应 JSON：`data.total_hits`；`total_page = ceil(total_hits/100)`；Python 循环请求所有页，每页取 `data.list[]`，从 `codes` 中优先取 `ann_type` 以 `"A"` 开头的代码，从 `columns[0]` 取公告类型；重命名 `art_code→编码`、`notice_date→公告日期`、`title→公告标题`、`column_name→公告类型`、`stock_code→代码`、`short_name→名称`；拼 `网址 = "https://data.eastmoney.com/notices/detail/" + 代码 + "/" + 编码 + ".html"`；输出列 `代码,名称,公告标题,公告类型,公告日期,网址`；公告日期转 `date`。
- qagent 调用：`_call(api, security=symbol, symbol="全部", begin_date=start去连字符, end_date=end去连字符)`；解析列 `公告标题`、`公告日期`、`网址`/`链接`；`source_type="disclosure_directory"`；按 `published_at[:10]` 落在 `[start,end]` 过滤（`unknown` 时间在启用范围过滤时被排除）；降序；截断 `limit`。固定 warning：`"Directory only, not document text; Eastmoney is an intermediary, not the issuer."`。
- 分页在 AKShare 函数内部完成，因此 qagent 的 30s `_call` 截止时间覆盖全部页；页数可能很多（`docs/VALIDATION.md:101` 实测 600519 单区间返回 62 条，`docs/VALIDATION.md:106` 默认日期 20 条）。Rust 必须限制最大页数/总条数/总字节，超限明确失败，不能截断后当成功。
- 未验证点：`begin_time`/`end_time` 接受 `YYYYMMDD` 还是 `YYYY-MM-DD`？Python 源码把调用方传入值原样放入 `params`，而 qagent 传入 `YYYYMMDD`；`akshare-rs` 在 `src/stock/fundamental/eastmoney.rs:1277-1288` 会先重格式化为 `YYYY-MM-DD`。两者冲突，需用录制响应/真实探测确认。Rust 实现应保留 Python 行为（原样传 `YYYYMMDD`）并在 live probe 中验证。

### 3.7 研报目录：`stock_research_report_em`

Python 1.18.96（`.venv/.../akshare/stock_feature/stock_research_report_em.py:16-174`）：

```text
GET https://reportapi.eastmoney.com/report/list
params（首页）:
  industryCode=*, pageSize=5000, industry=*, rating=*, ratingChange=*,
  beginTime=2000-01-01, endTime=<当前年份+1>-01-01,
  pageNo=1, fields=, qType=0, orgCode=, code=<symbol>, rcode=,
  p=1, pageNum=1, pageNumber=1
后续页把 pageNo/p/pageNum/pageNumber 都设为 page
```

- 响应 JSON：`TotalPage`、`currentYear`、`data[]`；首页取 `TotalPage`，循环 `range(1, TotalPage+1)` 拼接 `data`；`infoCode` 生成 PDF 链接 `https://pdf.dfcfw.com/pdf/H3_{infoCode}_1.pdf`；重命名 `title→报告名称`、`publishDate→日期`、`pdfUrl→报告PDF链接` 等；输出列含 `序号,股票代码,股票简称,报告名称,东财评级,机构,近一月个股研报数,<预测列>,行业,日期,报告PDF链接`；日期转 `date`。
- qagent 调用：`_call(api, symbol=symbol)`；解析 `报告名称`、`日期`、`报告PDF链接`；`source_type="analyst_opinion"`；降序；截断 `limit`；固定 warning：`"Analyst opinions; directory metadata is not the report's full text."`。
- 真实数量：`docs/VALIDATION.md:102` 600519 返回 771 条研报目录，含 PDF 链接。
- `endTime` 使用运行时 `datetime.now().year + 1`；Rust 重写必须动态生成而不是写死 2030；`pageSize=5000` 是否被服务端截断未验证。分页总量与时限同样需要上限。

### 3.8 基金定期报告目录：`fund_announcement_report_em`

Python 1.18.96（`.venv/.../akshare/fund/fund_announcement_em.py:56-94`）：

```text
GET http://api.fund.eastmoney.com/f10/JJGG     # 注意是 http
params: fundcode=<symbol>, pageIndex=1, pageSize=1000, type=3, _=<毫秒时间戳>
headers: Chrome UA, Referer: http://fundf10.eastmoney.com/jjgg_<symbol>_3.html
```

- 响应 JSON `Data[]`，每行是长度 8 的数组，按位置映射：`[0] 基金代码, [1] 公告标题, [2] 基金名称, [5] 公告日期, [7] 报告ID`；`公告日期` 转 `date`；按日期升序。
- **没有正文 URL**：AKShare 不生成链接；qagent `get_disclosures(kind="fund")` 找不到 `网址`/`链接`，`url` 为 `None`；测试 `test_data.py:24-28` 断言 `content_status=="directory"` 且 `url is None`。不得从 `报告ID` 拼造 URL（`data.py:369` 注释明确“No invented issuer URLs”）。
- 调用参数只有 `symbol=symbol`；不传起止日期、不按日期过滤（除非调用方另传 start/end，此时 qagent 仍会按 `published_at[:10]` 过滤）。真实数量：`docs/VALIDATION.md:103` 510300 返回 100 条定期报告；`20 条`见 `:106`。
- Rust 需保留 `http` 与 `Referer`/UA 行为；也可尝试 https 但需探测，不能假设。

### 3.9 实时 ETF 快照（腾讯）：`qt.gtimg.cn`

源码：`data.py:15,127-161,225-239`。

```text
GET https://qt.gtimg.cn/q=<sh510300,sz159915,...>   # 排序后的代码，逗号连接
market_symbol = "sh"（symbol 以 "5" 开头）否则 "sz" + symbol
headers: User-Agent: qagent/0.1 ; Referer: https://gu.qq.com/
timeout: QUOTE_TIMEOUT = 5s
```

- 响应按行，每行形如 `v_sh510300="...";`；Python 用 `raw.decode("gbk")`（严格解码，失败 → `UnicodeError`），逐行 `strip()` 后 `re.fullmatch(r'v_(?:sh|sz)(\d{6})="(.*)";', line)`；不匹配的行跳过。
- 数据字段为 `~` 分隔；要求字段数 `> 38` 且 `fields[2] == 代码`（不满足则跳过该行）。qagent 使用的索引（源码与测试确认）：
  - `fields[1]` 名称
  - `fields[3]` 最新价（`_number`，NaN/非法 → `None`）
  - `fields[6]` 成交量（`_number` 后转 `int`；非有限 → `None`）
  - `fields[30]` 行情时间，格式 `%Y%m%d%H%M%S`，无时区按 `+08:00` 解释；解析失败为 `None`
  - `fields[32]` 涨跌幅（`_number`，测试用 `"0.0"`）
  - 其余字段不解析；`provider_discount_rate` 恒为 `None`（不推断溢价/折价）
- 输出项：`{symbol, name, latest_price, change_pct, volume, provider_discount_rate, market_date, quote_time, data_quality:["Tencent web quote fields are undocumented; missing fields are not inferred."], source_type:"market_quote", content_status:"summary"}`。`market_date` 由 `quote_time` 取日期；`quote_time` 为 ISO `+08:00`。
- `get_quotes`：`_fetch_tencent_quotes(codes)` 之后 `found={item["symbol"]}`、`missing=sorted(codes-found)`；固定 warnings：
  - `"Realtime public snapshot, not exchange Level-2 data; provider availability is not guaranteed."`
  - `"Provider timestamps are preserved; no missing field or premium/discount value is inferred."`
  - 若已有行情的最新 `market_date` 早于 `now` 的上海日期：追加 `"Latest available quote date is <date>; today's quote is unavailable."`
  - 若 `missing` 非空：追加 `"Missing symbols returned as a batch; do not retry the same request unchanged."`
- 结果由 `format_quotes_for_llm` 组装（`data.py:190-198`）：`status = "partial_success" if missing else "success"`、`data_date`（所有 `market_date` 最大值，可能 `None`）、`data` 与 `items`（同一列表）、`requested_symbols`（排序）、`returned_symbols`（排序）、`missing`（排序）、`source="Tencent Finance/qt.gtimg.cn"`、`fetched_at`、`warnings`。
- 腾讯接口无公开文档；除上述索引外不要扩展字段。单位（成交量单位、涨跌幅是百分数还是小数）未由官方文档验证；qagent 不做换算，Rust 也应原样保留、不推断。测试 `test_quotes_missing_symbol_and_nan` 用 88 个空字段构造响应，仅填 1..6、30、32，断言 `"nan"` 最新价→`None`、缺 510500→`partial_success`/`missing`、`data_date` 与 `quote_time` 正确。

### 3.10 固定池周轮动组合：`get_etf_allocation` / `screen_etfs`

这是数据层 + `strategy.py` 的组合接口（`data.py:242-351`）。Rust 重写建议把确定性策略计算与 provider I/O 分层，但对外字段保持等价：

- `now` 默认 `_now()`（UTC）；`today = pd.Timestamp(now.astimezone(+08:00).date())`。
- 日历：`validate_calendar(get_calendar())`；`weekly_schedule(calendar)` 生成 `(signal, execution)`；取 `execution <= today` 的最后一项为当前信号，`execution > today` 的第一项为下一次执行；两者任一缺失 → `data_blocked`。`signal_date`、`execution_date`、`next_execution_date` 为 `YYYY-MM-DD`。
- `position = calendar.get_loc(signal)`；`completed = calendar[calendar < today]`；要求 `position >= 60` 且 `completed` 非空，否则统一抛出 `ValueError("Trading calendar has insufficient 60-session warmup")`；两者不满足时的异常文本相同。
- 预期日期：`expected = calendar[position-60 : calendar.get_loc(completed[-1]) + 1]`，即包含 60 个交易日回看窗口和截止到最近已完成交易日的全部会话。每只 ETF 用 `get_history(symbol, expected[0], expected[-1], adjust="hfq")`；若 `frame.attrs["adjust"] != "hfq"` 直接失败；`validate_frame(frame, expected, symbol)` 要求索引与 `expected` 完全相等（缺日/多日/顺序错均失败）、五列齐全、有限正数、OHLC 合法。
- 并发：`ThreadPoolExecutor(max_workers=4)` 抓 10 只；任一失败收集进 `failed`（`ValueError`/`TimeoutError` 取实现文本，其它只取类型名），然后 `missing=sorted(failed)`、逐条 warning、直接返回 `data_blocked`，不调用报价。
- 动量：`close.loc[signal] / close.loc[calendar[position-60]] - 1`（60 个交易日前一收盘到信号日收盘）；`rank_momentum(momentum, top_k=2)`：按 `(-score, symbol)` 排序；仅 `score > 0` 的前 2 名获得 `0.99/2 = 0.495`，其余 `0.0`；`eligible = score > 0`；`cash_weight = 1.0 - sum(weights)`（当前规则下两只入选为 0.01，不足则更高）。
- 输出行字段：`symbol, rank, score, eligible, target_weight, underlying, signal_date, return_60d (=score), source_type:"quant_allocation", content_status:"summary"`；顶层 `status`、`action`（`today == execution` 时 `"rebalance"`，否则 `"wait"`）、`strategy_id`、`strategy_version`、`universe_version`、`price_basis:"hfq"`、`signal_date`、`execution_date`、`next_execution_date`、`target_weights`、`cash_weight`、`data`（ranked）、`snapshot_id`、`_snapshot`、`source`、`fetched_at`、`missing`、`universe`、`warnings`。
- 固定 warnings：`"Today's bars are excluded even after market close; prices use hfq research units."`、`"Targets follow the last weekly signal, not a new intraday ranking."`。
- `_snapshot` 字段：`strategy_id/version`、`universe_version`、`price_basis:"hfq"`、`signal_date`、`execution_date`、`source`、`dates`（等于 `expected`）、`calendar`（`calendar[position-60 : calendar.get_loc(upcoming[0][1]) + 1]`，含 60 日预热并一直到下一次执行日，含端点）、`columns:["Open","High","Low","Close","Volume"]`、`prices:{symbol: [[O,H,L,C,V],...]}`；`snapshot_id = sha256(json.dumps(snapshot, ensure_ascii=False, sort_keys=True, separators=(",",":"), allow_nan=False).encode("utf-8"))`。`agent.py:255-261` 保存 `_snapshot` 到 store 并只返回 `snapshot_id`。
- `screen_etfs(limit=3)`：`get_etf_allocation()` 后把 `method` 写为 `"fixed 10-ETF universe; 60-session positive momentum; top 2 at 49.5% each; weekly"`，`evaluated=len(data)`；非 success 直接返回；否则取 `eligible` 的前 `limit` 行，追加 warning `"Realtime prices are display-only and do not change the scheduled target weights."`；用所选代码调 `get_quotes`；报价成功则合并 `name/latest_price/change_pct/quote_time` 并补 `quote_source`；无入选 → `status="no_selection"`；报价失败 → `partial_success`、把所选标的置入 `missing` 并附错误文本；有 missing 保持 `partial_success`。
- `planning.py:213-224,271-283`：方案使用 allocation 的 `target_weights` 与 `get_quotes`（同一市场日、年龄 < 300s）定量；复盘用更新的非未来时间戳报价。这说明 `quote_time` 的时区与字段不能被破坏。

---

## 4. Rust 生态：有没有可用的 AKShare 等价 crate

用 crates.io API 搜索 `akshare`/`eastmoney`（2026-12-19），候选如下：

| crate | 最新版 | 发布/更新时间 | 说明 |
|---|---|---|---|
| [`akshare`](https://crates.io/crates/akshare) (`Cricle/akshare-rs`) | 0.1.14 | 2026-06-11 首次，2026-07-13 更新；2577 次下载 | 自称 100% 纯 Rust 重实现；`reqwest 0.12` + `tokio` + `calamine` + `rust_decimal` + `sha2`；edition 2024，Cargo.toml `rust-version = 1.88`（README 写 1.85，二者不一致） |
| [`adaq-data-stock-cn`](https://crates.io/crates/adaq-data-stock-cn) (`tonywxx/adaq-data-stock-cn`) | 0.1.6 | 2026-08-17 首次，2026-08-30 更新；151 次下载 | 面向 AdaQ 的 AKShare 重实现；依赖 `reqwest 0.12`、`chrono`、`csv`、`encoding_rs`、`calamine`、`scraper`、`sha1/sha2` 等；可选 `parquet`；默认带重试/限流/并发/缓存（`max_retries=3`、15s 超时、每源限速、并发上限 8） |
| [`eastmoney-rs`](https://crates.io/crates/eastmoney-rs) | 0.1.6 | 2025-12-27 首次，2026-01-22 更新；178 次下载 | 分发包仅见 `board_category`、`macros`、`lib` 等少量源码，不是 AKShare 等价物 |
| [`rs-eastmoney`](https://crates.io/crates/rs-eastmoney) | 0.1.1 | 2024-11-07；1823 次下载 | 2024 年小 crate，无近期维护，不适合作为数据层基础 |

结论：**有 Rust 重实现 crate，但没有一个能直接、安全地当作 qagent 数据层依赖**。逐项核对 `akshare 0.1.14` 分发包源码后发现以下契约冲突（这些是本次调研的关键结论）：

1. **`stock_info_global_em` 接错端点**：`src/stock/feature/info_em.rs:56-89` 请求 `https://np-anotice-stock.eastmoney.com/api/security/ann`（公告接口），字段取 `title/digest/notice_date`；而 AKShare 1.18.96 的 `stock_info_global_em` 请求 `https://np-weblist.eastmoney.com/comm/web/getFastNewsList`，字段是 `title/summary/showTime/code` 并拼 `finance.eastmoney.com/a/{code}.html`。行为不等价。
2. **`tool_trade_date_hist` 解析假设与上游不符**：`src/tool/trade_date.rs:16-51` 假设响应是 `var klc_td_sh="2024-01-02,2024-01-03,...";` 明文并用 `split(',')`；但锁定 AKShare 1.18.96 明确用 443 行 JS 解码器解位打包文本。至少有一方与当前真实响应不符；Rust 侧不能据此相信日历已实现。
3. **`fund_etf_hist_em` 忽略起止日期且换源/换口径**：`src/fund/etf_em.rs:78-134` 忽略 `_start_date/_end_date`，调用 `kline_fetch(secid, klt, fqt, usize::MAX, &[])`；`src/provider/eastmoney.rs:749-837` 的 `kline_fetch_eastmoney` 用 `lmt` + `end=20500000`，不使用 `beg/end`；东方财富失败后静默回退新浪（`kline_fetch_sina`，无复权参数）和腾讯（`kline_fetch_tencent`，请求 `hfq` 却读 `day`/`qfqday`，不读 `hfqday`）。这违反 qagent 的“只 hfq、不换源、不缺日不缩池”。
4. **`fund_announcement_report` 字段映射与 Python 一致**（`src/fund/announcement_em.rs`：`JJGG`，`type=3`，`arr[0]/[1]/[2]/[5]/[7]`），这是少数可直接参考的实现；但未形成 URL，和 qagent 语义一致。
5. **`stock_individual_notice_report` 日期格式与 Python 不一致**：`src/stock/fundamental/eastmoney.rs:1220-1320` 把 `YYYYMMDD` 重排为 `YYYY-MM-DD` 再传 `begin_time/end_time`；Python 原样传 `YYYYMMDD`。哪个被上游接受未验证。
6. **`stock_research_report` 分页与 PDF 链接不同**：`src/stock/feature/stock_other.rs:735-778` 只取第一页（`pageSize=200`、`endTime=2030-01-01`），PDF 链接用 `encodeUrl`；Python 用 `pageSize=5000`、`endTime=当前年+1`、按 `TotalPage` 遍历所有页、PDF 由 `infoCode` 拼 `H3_{infoCode}_1.pdf`。
7. **`stock_news`（对应 `stock_news_em`）**：端点/JSONP 路径/字段基本一致（`src/stock/feature/stock_other.rs:499-592`、`src/news/search.rs`），但请求用普通 `reqwest`、`cb=jQuery_callback`、无 Cookie/浏览器头；Python 用 `curl_cffi` 浏览器指纹 + Cookie。是否会被反爬拒绝未验证。
8. **测试与网络**：Cargo.toml 含 `wiremock 0.6` 开发依赖并提供 `AkShareClient::with_mock(mock_uri)`；但分发包 `exclude = ["/tests"]`，本次未核对上游测试是否全部离线。crate 依赖面较大（calamine、rust_decimal、sha2、regex 等），默认 feature 为 `all`，可裁剪到 `equity`/`funds`/`misc` 但仍有编译与供应链成本。

`adaq-data-stock-cn 0.1.6` 的对照结论：

- `docs/MAPPING.md` 列出 `stock_info_global_em`、`stock_news_em`、`fund_etf_hist_em`、`stock_individual_notice_report`、`stock_research_report_em`、`fund_announcement_report_em` 均为 `DONE`，`tool_trade_date_hist_sina` 仍标 `DEFERRED`（理由 JS 执行）；但源码 `src/calendar/mod.rs` 实际包含纯 Rust 的 Sina 位打包解码器（`decode_sina_calendar`，含 `tests/fixtures/tool_trade_date.json` 固定样例与日期反算单测），MAPPING 与源码状态不一致，不能只信映射表。
- 端点与 Python 对照：`src/stock_feature/wv_sf_misc3.rs:452,466` 使用 `np-weblist.../getFastNewsList`；`src/stock_feature/wv_sf_misc2.rs:228,294` 使用 `reportapi.eastmoney.com/report/list` 且分页；`src/news/stock_news.rs` 为 JSONP + `<em>` 清理 + `http://finance.eastmoney.com/a/{code}.html`；`src/fund/more2.rs:645-675` 为 `api.fund.eastmoney.com/f10/JJGG`；`src/fund/etf.rs:119-170` 为 `push2his` + `beg/end/fqt`。覆盖度明显高于 `akshare` crate。
- 但它是大而全的数据层（分发包约 7.8 MB，含 `calamine`/`scraper`/`zip`/`csv`/`encoding_rs`/`sha1/sha2` 等；`arrow/parquet` 可选），默认客户端带 `max_retries=3` 与限流/缓存（`src/core/client.rs`），与 qagent“单次有界、不重试”的语义不同；`stock_research_report_em` 等具体解析仍需逐字段对照。作为依赖引入会带来不必要的行为面；更适合作为**端点映射与日历解码算法的参考实现**（Apache-2.0；若抄用代码/算法需保留归属与许可声明；qagent 为 MIT）。
- 两者均无针对 qagent 的“字段缺失不推断、hfq 不换口径、错误不空成功、30s/5s 截止、单次不重试”契约的验证记录；本次也未联网验证其当前可用性。

---

## 5. 推荐实现方式

总体建议：**自建薄数据层，直接 HTTP + 强类型解析 + 严格校验；不整体引入 `akshare` / `adaq-data-stock-cn` 作为运行时依赖**。参考两者源码确认端点/字段/解码算法，但不继承其回退、重试、分页截断和宽松解析行为。

依赖候选（crates.io 最新稳定版，2026-12-19）：

| crate | 版本 | 用途 | 备注 |
|---|---|---|---|
| `reqwest` | 0.13.5 | HTTP/HTTPS，rustls 或 native-tls | 可复用 0.12；关闭自动重试；设置 connect/总超时；固定 allowlist 域名，重定向策略需显式（建议禁止跨域重定向） |
| `serde` + `serde_json` | 1.x / 1.0.157 | JSON 解析与规范化输出 | 严禁输出 NaN；用 `Option` 表达缺失 |
| `encoding_rs` | 0.8.44 | 腾讯快照 GBK 解码 | 必须严格解码（不能替换非法字节），对应 Python `decode("gbk")` 的 `UnicodeError` |
| `chrono` | 0.4.46 | 日期、+08:00 固定偏移、格式解析 | 不需要 tzdb：中国市场固定 `+08:00`；`fetched_at` 用 UTC |
| `rust_decimal` | 1.43.0 | 若需精确价格/金额/数量 | 与 f64 快照/JSON 的取舍见风险节 |
| `sha2` | 0.11.3 | `snapshot_id` 的 SHA-256 | 需先规范化 JSON |
| `regex` | 1.13.2（可选） | 腾讯行解析、候选键提取 | `\d` 默认 Unicode；代码匹配用 `[0-9]` 或 `(?-u)` |
| `thiserror` | 2.0.21 | 错误枚举 | 边界映射到与 Python 等价的错误 |
| `wiremock` | 0.6.5（dev） | 测试注入 HTTP | 默认测试不联网 |
| `boa_engine` | 0.22.0（仅备选） | 执行 Sina JS 解码器 | 若不想移植解码器；增加 JS 引擎的体积/攻击面/编译时间 |

`csv` 1.4.0、`url` 2.5.9、`percent-encoding` 2.3.2 仅在确有 CSV 来源或手工拼 query 时需要；当前七个 AKShare 接口与腾讯接口均为 JSON/JSONP/JS 编码，**不需要 `csv`**（`tool_trade_date_hist_sina` 也不是 CSV）。不需要 `calamine`、`scraper`、`arrow`、`parquet`、`zip`。

按能力推荐：

| 能力 | 推荐 | 理由与注意 |
|---|---|---|
| 全球快讯 `stock_info_global_em` | 直接 HTTP `np-weblist.../getFastNewsList` + `serde_json` | 端点/字段明确；`akshare` crate 用错端点。`pageSize=200`、`biz=web_724`、`fastColumn=102` 照抄；`req_trace` 可保留常量或随机化（未验证是否校验） |
| 个股新闻 `stock_news_em` | 直接 HTTP JSONP 优先；若 live probe 被反爬拦截，再评估浏览器指纹 crate 或保留 AKShare 旁路 | 锁定版本用 `curl_cffi` + Cookie，是唯一明显反爬的接口；普通 `reqwest` 可行性未验证。JSONP 剥离用“首个 `(` 到末尾 `)`”并校验回调；清理 `<em>`/`</em>`、括号形式、`\u3000`、`\r\n`；URL 保持 `http://finance.eastmoney.com/a/{code}.html` |
| ETF 历史（AKShare 源） | 直接 HTTP `push2his.../kline/get` + `serde_json`，严格校验 | 明确传 `beg/end/klt=101/fqt=2/secid`；解析 11 字段逗号串；不换源、不回退、不静默补缺；不采用 `akshare` crate（忽略日期、换源）；`adaq` 可参考但重、带重试 |
| ETF 历史（腾讯源） | 直接 HTTP `web.ifzq.../fqkline/get` + `serde_json`，仅 `hfqday` | 5s、2 MB 上限、640 行、行宽 6、列序 `Date,Open,Close,High,Low,Volume`；失败即失败；`qagent/0.1` UA + `https://gu.qq.com/` Referer |
| 交易日历 | 纯 Rust 移植 Sina 位打包解码器（推荐），或 `boa_engine` 执行解码 JS | 不能当明文 CSV；`akshare` crate 的解析不可信；`adaq` 有可参考的纯 Rust 解码器与 fixture（需遵守 Apache-2.0 归属；建议自行实现并加独立测试向量）。追加 `1992-05-04` 并排序；解码器变更风险高，需版本化 fixture 与显式失败 |
| 公司公告目录 | 直接 HTTP `np-anotice-stock.../ann` + 分页 | `stock_list/ann_type=A/f_node=0/s_node=0`；日期参数格式先用 `YYYYMMDD`（Python 行为）并做 live probe 确认；拼 `https://data.eastmoney.com/notices/detail/{code}/{art_code}.html`；限页/限条/限时 |
| 研报目录 | 直接 HTTP `reportapi.../report/list` + 分页 | 动态 `endTime=当前年+1`；`pageSize=5000`；按 `TotalPage` 拉全且设上限；PDF 用 `infoCode` 拼 `H3_{infoCode}_1.pdf`；日期字段 `publishDate` |
| 基金报告目录 | 直接 HTTP `http://api.fund.eastmoney.com/f10/JJGG` + `Data` 位序解析 | 保留 `type=3/pageIndex=1/pageSize=1000/_=ms`、Chrome UA、Referer；`url=None`，不造链接 |
| 实时快照 | 直接 HTTP `qt.gtimg.cn/q=` + `encoding_rs` GBK | 仅取确认字段；无文档字段不推断；缺失代码批量返回 `missing`，不拆单重试；GBK 严格解码 |
| 组合/观察视图 | Rust 移植 `strategy.py` 规则（独立模块）+ 上述 I/O 组合 | 保持 60 会话动量、正动量前 2、0.495、现金、W-FRI 周信号、`_snapshot` 规范化哈希、data_blocked 语义；不要用浮点近似替代确定性排序/权重 |
| 兼容策略 | 保留 AKShare 仅作可选离线/旁路适配器 | 仅在反爬接口实测定论前作为回退方案；不应是 Rust 版本的默认网络路径。Rust 原生路径应在默认构建中可用 |

实现细节建议：

- **HTTP 层**：每个请求独立超时（AKShare 等价 30s；腾讯 5s）；有界响应体（腾讯历史 2 MB 硬上限；其它接口也应设上限，建议不小于实际最大响应并记录探测值）；禁用自动重试；显式选择是否跟随重定向并校验目标仍在允许主机；代理沿用环境变量（Python `urllib`/`requests` 默认尊重代理，历史探测曾出现 `ProxyError`，不要静默绕过）。并发抓 10 只 ETF 上限 4（对齐 Python），并按主机限流（可选）。
- **解析层**：纯函数、无 I/O、`&[u8]`/`&str` 输入，便于 fixture 测试；所有键名显式匹配（camelCase / snake_case / 中文列名分离在不同适配器）；区分“字段缺失/`null`/空串/`"-"`/非法数字/非有限”，输出 `Option`。
- **错误层**：`InvalidInput`、`Timeout`、`Provider{status/source}`、`InvalidPayload`、`TooLarge`、`MissingField`；数据 API 边界映射为与 Python 文本/类别一致的错误；`get_etf_allocation` 捕获后返回 `data_blocked` 结果；不输出空成功。
- **规范化**：`snapshot_id` 的规范化 JSON 用 `BTreeMap`/固定字段顺序，强制 `allow_nan` 等价检查；日期全部格式化为 `YYYY-MM-DD`，时间戳 `+08:00`/UTC 明确。
- **时间与调度**：`today` 固定用 `+08:00`；周信号用 W-FRI 规则；`now` 可注入（对齐 Python `now=None` 与测试 patch `_now`）。

---

## 6. 已确认的调用示例（仅限源码可确认部分）

以下均为“请求形状”，不是本次实际发出的请求。

腾讯快照（`data.py:153-158`；示例代码排序后拼接）：

```text
GET https://qt.gtimg.cn/q=sh510300,sh510500
Headers: User-Agent: qagent/0.1
         Referer: https://gu.qq.com/
Timeout: 5s
Response (GBK): v_sh510300="...~...~...";  （~ 分隔，len>38，fields[2]=="510300"）
```

腾讯后复权日线（`paper_data.py:43-48`；510300 示例）：

```text
GET https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=sh510300,day,2024-01-01,2024-01-03,640,hfq
Headers: User-Agent: qagent/0.1
         Referer: https://gu.qq.com/
Timeout: 5s；读取上限 2,000,000 字节
Response: data.sh510300.hfqday = [["2024-01-02", "10", "11", "12", "9", "100"], ...]
          （[Date, Open, Close, High, Low, Volume]；缺失 hfqday 即失败）
```

腾讯旧内部 `qfq` 形状（`data.py:163-166`；无公开调用方）：

```text
GET https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=sh510300,day,,,70,qfq
Response: data.sh510300.qfqday
```

东方财富 ETF 历史（`data.py:393-394` + AKShare `fund_etf_em.py:263-276`；510300）：

```text
GET https://push2his.eastmoney.com/api/qt/stock/kline/get
  ?fields1=f1,f2,f3,f4,f5,f6
  &fields2=f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61,f116
  &ut=7eea3edcaed734bea9cbfc24409ed989&klt=101&fqt=2
  &beg=20240101&end=20240131&secid=1.510300
```

东方财富快讯（AKShare `stock_info.py:68-77`）：

```text
GET https://np-weblist.eastmoney.com/comm/web/getFastNewsList
  ?client=web&biz=web_724&fastColumn=102&sortEnd=&pageSize=200&req_trace=1710315450384
```

东方财富个股新闻（AKShare `news_stock.py:24-47`；示例 keyword=510300）：

```text
GET https://search-api-web.eastmoney.com/search/jsonp
  ?cb=jQuery35101792940631092459_1764599530165
  &param={"uid":"","keyword":"510300","type":["cmsArticleWebOld"],"client":"web","clientType":"web","clientVersion":"curr","param":{"cmsArticleWebOld":{"searchScope":"default","sort":"default","pageIndex":1,"pageSize":10,"preTag":"<em>","postTag":"</em>"}}}
  &_=1764599530176
```

东方财富公告（AKShare `stock_notice.py:37-63`；qagent 传入 script 示例 `security=510300, symbol=全部, begin_date=20240101, end_date=20240131`）：

```text
GET https://np-anotice-stock.eastmoney.com/api/security/ann
  ?sr=-1&page_size=100&page_index=1&ann_type=A&client_source=web
  &f_node=0&s_node=0&stock_list=510300&begin_time=20240101&end_time=20240131
```

东方财富研报（AKShare `stock_research_report_em.py:25-43`；示例 code=600519）：

```text
GET https://reportapi.eastmoney.com/report/list
  ?industryCode=*&pageSize=5000&industry=*&rating=*&ratingChange=*
  &beginTime=2000-01-01&endTime=<当前年+1>-01-01
  &pageNo=1&fields=&qType=0&orgCode=&code=600519&rcode=&p=1&pageNum=1&pageNumber=1
```

东方财富基金报告（AKShare `fund_announcement_em.py:65-77`；示例 fundcode=510300）：

```text
GET http://api.fund.eastmoney.com/f10/JJGG?fundcode=510300&pageIndex=1&pageSize=1000&type=3&_=<epoch_ms>
Headers: Chrome UA；Referer: http://fundf10.eastmoney.com/jjgg_510300_3.html
```

新浪交易日历（AKShare `trade_date_hist.py:26-30`）：

```text
GET https://finance.sina.com.cn/realstock/company/klc_td_sh.txt
Response: var <name>="<位打包编码字符串>";
解码: JS hk_js_decode 的 d()  → [{trade_date: ...}, ...]；追加 1992-05-04 后排序
```

---

## 7. 测试策略（默认不联网）

沿用 Python 测试的边界与断言，但用 Rust 原生方式组织：

1. **纯解析单测 + 录制 fixture**（主力，`cargo test` 默认执行）
   - fixture 用真实录制后的原始响应（保留原始字节/字符，注明抓取时间与来源），不手写“理想化” JSON 覆盖所有情况；再为边界手写变体。
   - 腾讯快照：GBK 字节 fixture（含 88 字段、`"nan"` 最新价、缺行、`fields[2]` 不匹配、未知时间戳、未来时间）；断言数值/`None`/`missing`/`data_date`/`quote_time`。
   - 腾讯 `hfqday`：正常 6 元组（验证 `Open, Close, High, Low` 列序）、只有 `day`/`qfqday`、行宽不为 6、空列表、超过 640 行、重复/越界/非日初/带时区日期、NaN/0/负值、OHLC 越界、响应 >2MB（解析层与读取层分别测）。
   - 新闻：JSONP 包裹、`<em>`/`</em>`、`(<em>`/`</em>)`、`\u3000`、`\r\n`、`code` 拼 URL、未知/未来/超龄时间过滤、limit、降序、空结果 warning、重复 warning 去重；快讯 `data.fastNewsList` 映射。
   - 公告/研报/基金报告：分页拼接（TotalPage>1）、字段位置、`art_code`/`infoCode` URL、无 URL 的 `None`、start/end 过滤、`seq` 上限；东方财富空 `data`/缺键行为。
   - 日历：编码响应 fixture → 解码结果；断言无重复、递增、日初、无时区；包含 `1992-05-04` 补齐；W-FRI 周信号样例（周五/周一、短周、跨节假日）；`validate_calendar` 的六项拒绝；解码器 dispatch id 不符/截断/空响应明确失败。
2. **HTTP 层测试**：用 `wiremock` 0.6.5（或自建本地 TCP/axum 测试服）校验请求路径、query 编码（逗号不编码、中文 JSON 参数、`param` JSON 顺序不敏感但字段一致）、headers、超时、响应体上限、禁止重定向到非白名单主机、不重试（服务端恰好收到一次请求）。测试客户端须可注入 base URL（或 allowlist 配置），否则生产 URL 写死不便测试（`akshare-rs` 的 `with_mock` 思路可借鉴）。
3. **确定性组合测试**：注入合成 OHLCV 与日历，断言动量排名、同分按代码、权重 0.495/0.0、现金、`signal_date/execution_date/next_execution_date`、`action`、`snapshot_id`（固定输入→固定哈希）、缺日/零量/未来日期/非 hfq/短暖机/失败标的 → `data_blocked` 且不请求报价；`screen_etfs` 报价失败不缩池。
4. **与 Python 的离线差分测试（可选但推荐）**：一次 opt-in 探测同时录制原始响应；把同一份原始字节喂给 Python 侧解析（通过 mock/patch 网络层）和 Rust 解析，比较规范化 JSON（忽略 `fetched_at`、`snapshot_id` 除非哈希策略已对齐）。这可直接暴露字段/时间/精度/顺序差异。
5. **Live 探测**：单独标记/单独脚本，默认不跑；每次保存原始响应、状态码、字节数、时间、环境代理信息；失败也留档（`docs/DEVELOPMENT.md:86` 要求真实接口探测单独记录）；不得把探测通过当作持续可用承诺。
6. **序列化断言**：所有载荷经 `serde_json` 序列化后检查不含 `NaN`/`Infinity`；`_snapshot` 在公开响应中被移除（用与 `agent.py:255-261` 等价的行为测试）。

---

## 8. 风险清单

| 风险 | 证据/说明 | 缓解 |
|---|---|---|
| 接口不稳定、域名/路由变更 | `docs/VALIDATION.md:106,114` 记录东方财富历史接口 `ProxyError`、直连超时；`README.md:181` 写明腾讯接口无公开稳定性承诺；腾讯 512880 仅返回 `day` | 不静默换源/换口径；明确失败并保留失败记录；fixture 与端点常量集中管理；live 探测单独验收 |
| 反爬/限流 | AKShare `stock_news_em` 用 `curl_cffi` 指纹伪装 + 硬编码 Cookie；公告/基金接口要 Referer；腾讯要 UA/Referer；官方限额未查到 | 普通 `reqwest` 先做 opt-in probe；必要时使用浏览器指纹方案或保留 AKShare 旁路；调用节流、单次不重试、失败不循环重试；Cookie 不硬编码 |
| 字段大小写/命名 | 中文列名（`开盘/最高/最低/收盘/成交量`、`新闻标题`、`公告标题`、`公告日期`、`报告名称`、`报告PDF链接`）与 camelCase（`showTime`, `publishDate`, `infoCode`, `total_hits`, `art_code`）混用；`akshare` crate 的 `stock_info_global_em`/分页差异证明易接错 | 每个适配器显式键映射；缺失/多字段单测；以 1.18.96 源码为准；禁止按“看起来像”猜键 |
| 单位与列序 | 腾讯快照成交量/涨跌幅单位无官方文档；腾讯历史行序是 `Date, Open, Close, High, Low, Volume`；东方财富 kline 是 `日期,开盘,收盘,最高,最低,成交量,...` | 只用已确认映射；不推断单位/溢价折价；对行序与 OHLC 关系做断言；保留原始行用于核对 |
| 复权口径 | 只接受 hfq；腾讯只读 `hfqday`、东方财富只传 `fqt=2` 并校验 `attrs.adjust`；`akshare` crate 回退新浪/腾讯的行为会破坏口径 | 单测覆盖“只有 day/qfqday 必须失败”；不缩池、不静默缓存放 stale 数据；快照记录 `price_basis` |
| 时区与日期 | `MARKET_TZ=+08:00` 固定；naive 时间补 +08:00；`fetched_at` UTC；日历/索引 naive 日初；`_time` 对未知返回 `None`；pandas W-FRI 周界 | chrono 显式 offset；`NaiveDate` 与 `DateTime<FixedOffset>` 分型；周信号单测；Rust `serde` 不依赖本机时区 |
| 正则/解析边界 | 腾讯行必须整行匹配 `v_(sh|sz)(\d{6})="...";`；字段 `~` 不可跨行；Rust regex `\d` 默认 Unicode，会接受非 ASCII 数字；JSONP、标题含 `<em>`/括号、GBK 多字节 | 用 `[0-9]` 或 `(?-u)`；手写行解析或严格 regex；JSONP 以回调前缀+首尾括号校验；GBK 用严格解码（替换即失败） |
| 数字精度/成交量 | Python 用 pandas float64/`float()`/`int()`；`snapshot_id` 依赖浮点 JSON 表示（Python `json.dumps` 与 Rust `serde_json` 的最短往返格式在极端指数上可能不同）；Decimal 与 f64 混用会改变撮合/权重 | 策略/撮合边界用 `Decimal`（回测/paper 已有 Decimal 语义）；数据快照可保留 f64 但需固定精度/规范化；跨语言哈希等价需专项差分测试，否则只保证同实现内稳定；成交量用整数类型并拒绝非有限/负数/0（历史校验要求 >0） |
| 网页编码 | 腾讯快照 GBK（Python 严格 `decode("gbk")`）；腾讯历史 UTF-8；东方财富 JSON（UTF-8）；基金/公告可能由 HTTP/JSON 响应 encoding 决定；标题含中文与全角空格 | `encoding_rs` 明确指定编码；非法字节/非 UTF-8 JSON 明确报错；不依赖自动嗅探；fixture 保留原始字节 |
| 网页/JS 编码 | 新浪日历是 443 行 JS 位打包，Python 依赖 py_mini_racer；解码器会随上游变化；`adaq` 的 mapping 仍标 DEFERRED | 纯 Rust 移植 vs `boa_engine`；版本化编码 fixture；dispatch id/长度/边界显式校验；解码结果与 Python 结果做差分；无法解码即失败，不能空列表 |
| 分页与时限 | 公告/研报/基金分页在 AKShare 内部完成，qagent 30s 线程截止；研报 `pageSize=5000`、公告 `page_size=100`；无界重试/循环会耗尽时间 | 限制最大页数、总条数、总字节、总超时；请求前计算可分页上限；超限返回明确错误；并发抓历史限 4 |
| 错误语义漂移 | 失败变空、异常类型名、错误文本、`data_blocked` vs 抛错、`partial_success` 条件、warning 精确文本都被模型/测试依赖 | 错误与 warning 文本集中为常量；行为对照表 + 单测；保留 `status` 枚举；不用 `Result` 的空值代替失败 |
| 快照/哈希差异 | `snapshot_id` 依赖字段顺序、浮点格式、`dates`/`calendar` 边界；不同实现同值不同哈希会破坏复盘/实验关联 | 规范化序列化规范；固定输入测试向量；如需跨语言一致，用字符串/定点十进制表示并经差分校验；`_snapshot` 保存后仅暴露 `snapshot_id` |
| 依赖与许可 | `adaq` Apache-2.0、`akshare` MIT/Apache-2.0、qagent MIT；`akshare` crate MSRV 1.88（Cargo.toml）与 README 1.85 不一致；本机 rustc 1.99.1 | 不整体依赖；若参考/复制解码器与映射表，保留归属与许可声明；锁定依赖版本与 rust-version；供应链与编译成本最小化 |
| 测试联网误用 | Python 测试全部 patch，`test_paper_data` 只测解析；Rust 若测试直接用生产客户端会联网 | 默认测试用 fixture + wiremock；生产客户端无隐式网络回退；live 探测显式 opt-in 且单独报告 |

---

## 9. 未验证 / 需实测的清单

以下内容本次没有一手证据，实现前应做一次 opt-in 探测并保存原始响应：

1. `stock_news_em`：普通 `reqwest`（无 Cookie/浏览器 TLS 指纹）能否拿到 JSONP；真实 `date` 字符串格式；`articleUrl` 是否存在/是否应优先于 `code`（Python 只用 `code`，`akshare` crate 优先 `articleUrl`）；回调前缀是否必须固定 `jQuery...` 格式（`adaq` 用 `adaq_jsonp`、`akshare` 用 `jQuery_callback`）。
2. 公告接口 `begin_time/end_time` 接受 `YYYYMMDD` 还是 `YYYY-MM-DD`；`total_hits` 与分页上限；`codes` 多标的时如何选。
3. 研报接口 `pageSize=5000` 是否被截断；`TotalPage` 是否与 `pageSize` 匹配；`infoCode` 是否所有行都有；`encodeUrl` 与 `infoCode` 哪个是当前 PDF 权威。
4. 基金公告 `http` 是否仍可用/是否重定向到 https；`Data` 行是否始终为 8 元组；`报告ID` 是否真无可拼 URL 的规则（当前按无 URL 处理）。
5. 腾讯 `qt.gtimg.cn` 真实行长、GBK 内容、字段索引与单位（成交量、涨跌幅、时间）；批量 20 只时是否返回全部行；缺失代码响应行形状。
6. 腾讯 `fqkline/get` 对固定十只 ETF 的 `hfqday` 可用性（512880 已见只返回 `day`）；`hfqday` 行宽是否恒为 6、行数是否恒 <=640；起止日期语义（含端点？）；`param` 中逗号的编码要求。
7. 新浪日历响应当前是否仍为位打包编码、dispatch id 是否仍为 139、解码后字段名是否仍为 `trade_date`；64 条长度/1992-05-04 补齐是否仍适用；上游返回的行数/覆盖终点。
8. 腾讯/东方财富的官方限流与反爬策略均未找到官方文档；已有证据只说明存在代理/超时和浏览器伪装的必要。
9. Rust 候选 crate 当前（2026-12）各接口的真实可用性均未验证；本报告只做了源码静态对照，没有运行它们的 live 测试。

---

## 10. 链接

- 仓库源码（本机，权威行为）：`src/qagent/data.py`、`src/qagent/paper_data.py`、`src/qagent/strategy.py`、`src/qagent/backtest.py`、`src/qagent/paper.py`、`src/qagent/episode.py`、`src/qagent/planning.py`、`src/qagent/agent.py`、`tests/test_data.py`、`tests/test_paper_data.py`、`docs/DEVELOPMENT.md`、`docs/VALIDATION.md`、`README.md`。
- 锁定 AKShare 1.18.96 本机源码：`.venv/Lib/site-packages/akshare/`（`stock_feature/stock_info.py`、`news/news_stock.py`、`fund/fund_etf_em.py`、`stock_fundamental/stock_notice.py`、`stock_feature/stock_research_report_em.py`、`fund/fund_announcement_em.py`、`tool/trade_date_hist.py`、`stock/cons.py`）；上游仓库：https://github.com/akfamily/akshare
- crates.io 查询：https://crates.io/api/v1/crates?q=akshare 、https://crates.io/api/v1/crates?q=eastmoney 、各 crate API（2026-12-19）
- `akshare` crate：https://crates.io/crates/akshare ；文档：https://docs.rs/akshare/0.1.14/akshare/ ；源码：https://github.com/Cricle/akshare-rs （README：https://raw.githubusercontent.com/Cricle/akshare-rs/main/README.md ）
- `adaq-data-stock-cn`：https://crates.io/crates/adaq-data-stock-cn ；仓库：https://github.com/tonywxx/adaq-data-stock-cn
- `eastmoney-rs`：https://crates.io/crates/eastmoney-rs ；`rs-eastmoney`：https://crates.io/crates/rs-eastmoney
- 依赖版本（crates.io API，2026-12-19）：`reqwest 0.13.5`、`serde_json 1.0.157`、`encoding_rs 0.8.44`、`chrono 0.4.46`、`rust_decimal 1.43.0`、`sha2 0.11.3`、`regex 1.13.2`、`csv 1.4.0`、`thiserror 2.0.21`、`wiremock 0.6.5`、`boa_engine 0.22.0`、`url 2.5.9`、`percent-encoding 2.3.2`
