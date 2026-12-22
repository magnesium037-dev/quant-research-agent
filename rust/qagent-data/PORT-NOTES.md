# `src/qagent/data.py` + `src/qagent/paper_data.py` → `rust/qagent-data` — direct pure-Rust port

Status: **direct port complete for the data layer and verified by offline golden/differential
tests; NOT a rust-anything bridged unit and no unit `gate` is claimed** (ADR-007). A second
review pass (`REVIEW.md`) found P0/P1 gaps; fixes, added differential cases and the remaining
unfixed items are recorded in [`REVIEW-FIXES.md`](REVIEW-FIXES.md); a second review
(`REVIEW-2.md`) and its fixes/remaining items are in [`REVIEW-2-FIXES.md`](REVIEW-2-FIXES.md)
(113 differential cases, 55 Rust tests as of 2026-12-22). The
original Python is untouched; no commits/pushes were made; `rust/MAP.md` was not edited and no
other agent's crate was modified. No PyO3, no AKShare Python package and no Python runtime are
required by the crate. `rust/qagent-core` is reused as a **path dependency** for the typed
strategy types (`DailyFrame`, `TradingCalendar`, `rank_momentum`, `validate_frame`,
`weekly_schedule`, `PyJson`/`PyValue`).

All fixtures are synthetic (shape-compatible with the endpoints documented in
`rust/research/market-data.md`); no real quotes, news, keys or cookies are stored in the
repository. Tests and the differential harness never touch the network.

## Files

- `Cargo.toml`, `Cargo.lock`, `.gitignore` — independent workspace. Deps: `qagent-core`
  (path), `reqwest 0.12` (`rustls-tls`, `blocking`; no native-tls), `serde_json`
  (`preserve_order`, `arbitrary_precision`), `sha2 0.10`, `encoding_rs 0.8`, `regex 1`,
  `jiff 0.2` (used via qagent-core's date type and date arithmetic).
- `src/error.rs` — `DataError { class, message }` (Python exception class + exact `str(e)`),
  `warn_text()` (`str(e)` for `ValueError`/`TimeoutError`, else class name),
  `is_value_error()` for `ValueError` subclasses (`JSONDecodeError`, `DateParseError`,
  `UnicodeDecodeError`), `ProviderError { detail }` (the Python exception type name AKShare
  would expose through `_call`).
- `src/time.rs` — `PyDateTime` (microsecond, fixed offset, Python `isoformat()` and
  `fromisoformat()` subset), `parse_py_date` (`date.fromisoformat`: `YYYY-MM-DD`, `YYYYMMDD`,
  ISO week dates, Python error text), `parse_python_time` (`_time`, `Z`→`+00:00`, naive→
  `+08:00`), `parse_compact14` (Tencent `%Y%m%d%H%M%S`), `Clock`/`SystemClock`/`FixedClock`.
- `src/value.rs` — Python-JSON values on `qagent_core::PyJson`: `json_to_py`, `_pick`,
  `str()`/truthiness, `float()`/`_number`, pandas `to_numeric` (raise/coerce) and
  `to_datetime` (NaT/normalized/tz flags), date-cell coercion (`date` → `to_json` text
  `YYYY-MM-DDT00:00:00.000`), warning dedupe, canonical sorted JSON
  (`allow_nan=False`), SHA-256.
- `src/transport.rs` — `HttpTransport` trait (`get`), `ReqwestTransport` (rustls, per-request
  timeout, byte cap, no retry, Python-ish error names `TimeoutError`/`URLError`/`OSError`),
  `ScriptedTransport`/`ScriptedResponse` (offline scripted responses + recorded requests).
- `src/calendar_decode.rs` — pure-Rust port of Sina's packed JS decoder (`hk_js_decode`
  dispatch `_139` → `R`): base64-like 6-bit LSB-first stream, 18-bit day offsets from
  1990-12-19, weekend skip, run-length/zero-run holiday encoding, `var klc_td_sh="..."` /
  `split("=")/split(";")/replace('"',"")` payload extraction, unconditional append of
  `1992-05-04`, sort. No JS runtime.
- `src/ak.rs` — `AkCall` (the 7 allow-listed calls with original kwargs), `AkSource`
  (Rust analogue of `data._call`: post-AKShare rows or `ProviderError`), `HttpAkSource`
  (direct HTTP implementations), `ScriptedAkSource` (offline double), `Endpoints`, URL/query
  encoders (`quote_plus`-compatible `form_encode`, `percent_encode`), `calendar_rows`.
- `src/client.rs` — `DataClient` with injected `AkSource` + `HttpTransport` + `Clock`, and the
  public functions: `get_news`, `get_quotes`/`parse_tencent_quotes`/`format_quotes_for_llm`,
  `get_disclosures`, `get_research_reports`, `get_history`, `get_calendar`; typed outputs
  `QuoteItem`, `QuotesResult`, `CatalogItem`, `CatalogResult`, `HistoryFrame`/`HistoryAttrs`.
- `src/paper_data.rs` — `parse_history` (public per-check `ValueError`s) and
  `DataClient::get_tencent_history` / `fetch_tencent_daily` (`_fetch_tencent_daily`).
- `src/allocation.rs` — `MarketData` trait (injectable calendar/history/quotes/clock),
  `get_etf_allocation`, `screen_etfs`, `AllocationResult` (typed accessors + exact `PyJson`
  payload), snapshot JSON and canonical SHA-256; `impl MarketData for DataClient`.
- `src/gbk_reject.rs` — strict CP936 (`gbk`) decoder matching CPython: 2,149 rejected byte
  pairs (generated offline against CPython 3.12.10 × encoding_rs 0.8.44) + `0x80`; used by
  Tencent quote parsing. `encoding_rs::GBK` alone is a WHATWG superset.
- `src/bin/data-driver.rs` — offline differential driver (113 cases, one Python-compatible
  JSON line per case).
- `tests/fixtures/*` — 112 synthetic fixtures (2,035,776 bytes incl. the 2,000,001-byte hfq
  oversize sample): raw Eastmoney JSON / JSONP / GBK quote bytes / Tencent hfq JSON /
  encoded Sina calendar (`calendar.txt`, verified against the original JS decoder via
  `py_mini_racer` by `make_fixtures.py`) / REVIEW null-container, pagination, multi-code,
  precision and invalid-GBK samples.
- `tests/make_fixtures.py` — regenerates the fixtures and validates the calendar encoder
  against `akshare.stock.cons.hk_js_decode` (offline). It also contains the independent
  Python encoder for the packed calendar stream.
- `tests/differential.py` — Python↔Rust differential; default writes/compares the golden
  and uses `.venv\Scripts\python.exe` + `PYTHONPATH=src`; no network.
- `tests/golden/expected.jsonl` — 113 lines, **292,704 bytes**, literal Python output.
- `tests/golden.rs` — runs `data-driver` against the golden byte-for-byte (no Python needed).
- `tests/data_test.rs` — 21 tests: all 13 `tests/test_data.py` scenarios, all 3
  `tests/test_paper_data.py` scenarios, plus quote validation/transport, screen quote
  failure, paper end-to-end hfq column order, and non-ASCII date/bound no-panic checks.
- `tests/http_adapter_test.rs` — 16 tests: raw fixtures through the 7 direct HTTP adapters
  and Tencent quote/hfq endpoints; asserts URLs, query encoding, headers, timeouts, byte
  caps, pagination call counts, raw-row field order/types and error text; plus REVIEW
  regressions (hfq oversize/non-object, `secid` market id, invalid GBK, full-width quote
  code, JSONP multibyte tail, research null/Infinity/precision).
- `tests/transport_test.rs` — 5 tests against a local `TcpListener` (no external network):
  `ReqwestTransport` same-host redirect + header forwarding, cross-host redirect rejection,
  total timeout, non-2xx single request, byte cap.
- `REVIEW-FIXES.md` — per-item status for `REVIEW.md` D1–D18/network/§5, added cases, and
  the explicit remaining-unfixed list.

## Public interface (for backtest / paper / planning / episode / agent / CLI wiring)

- Production construction:
  `let transport = Arc::new(ReqwestTransport::new()?);`
  `let clock = Arc::new(SystemClock);`
  `let source = Arc::new(HttpAkSource::new(transport.clone(), clock.clone()));`
  `let client = DataClient::new(source, transport, clock);`
  Everything else is injected: `ScriptedAkSource` + `ScriptedTransport` + `FixedClock` for
  tests; `with_timeouts(call, quote)` / `with_endpoints(...)` are test hooks.
- `DataClient::get_news(keyword, days, limit) -> Result<CatalogResult, DataError>`
  (`get_news_default()` = Python defaults). `CatalogResult { items, source, fetched_at,
  warnings }`, `CatalogItem { title, source_type, url: PyJson, published_at: Option<String>,
  content, content_status, raw: Row }`; `to_pyjson()`/`to_json()` preserve field order.
- `DataClient::get_disclosures(symbol, kind, start, end, limit)` /
  `get_research_reports(symbol, limit)` → `CatalogResult`; `url=None` (JSON null) for fund
  reports; directory vs summary status; raw rows retained.
- `DataClient::get_history(symbol, start, end, adjust) -> Result<HistoryFrame, DataError>`:
  `HistoryFrame { frame: DailyFrame, attrs: HistoryAttrs }`; `.dates()`, `.close()`,
  `.rows()` (`[O,H,L,C,V]`), `.to_pyjson()` (`index/columns/values/attrs`); attrs
  `source`, `fetched_at`, `adjust`, `symbol`, optional `limitation`. Missing sessions are
  **not** filled; the calendar-aware caller (`validate_frame` or `screen_etfs`) rejects gaps.
- `DataClient::get_calendar() -> Result<TradingCalendar, DataError>`.
- `DataClient::get_quotes(&[String]) -> Result<QuotesResult, DataError>`:
  `status` (`success`/`partial_success`), `data_date`, `data`/`items`, `requested_symbols`,
  `returned_symbols`, `missing`, `source`, `fetched_at`, `warnings`; `QuoteItem` fields in
  original order; `to_pyjson()` duplicates the list for `data` and `items` like the original.
  `parse_tencent_quotes(&[u8])` is the pure parser; `format_quotes_for_llm` the envelope.
- `DataClient::get_tencent_history(symbol, start, end, adjust) -> Result<HistoryFrame, _>`
  and `parse_history(&PyJson, symbol, start, end, fetched_at)`; `fetch_tencent_daily` is the
  legacy internal `qfqday` helper, kept for parity and covered by tests.
- `DataClient::get_etf_allocation(Option<PyDateTime>) -> AllocationResult` and
  `screen_etfs(limit) -> Result<AllocationResult, DataError>`; free functions
  `allocation::get_etf_allocation(&dyn MarketData, now)` / `screen_etfs(&dyn MarketData,
  limit)` accept a synthetic `MarketData` (used by tests/differential). `AllocationResult`
  exposes `status()`, `action()`, `snapshot_id()`, `snapshot()`, `target_weights()`,
  `cash_weight()`, `data()`, `missing()`, `warnings()`, `get(key)`, `to_pyjson()`,
  `to_json()`; the payload keeps the original 19-key order (`_snapshot` last).
- `DataError`: `class_name()`, `message()`, `warn_text()`, `is_value_error()`,
  `is_value_or_timeout()`; `From<StrategyError>` so qagent-core errors cross the boundary
  with their original class/message.

## Endpoint coverage (direct HTTP, no AKShare package)

| Capability | Rust path | Notes |
|---|---|---|
| `stock_info_global_em` | `get_news(keyword="")` | `np-weblist.../getFastNewsList`; `data.fastNewsList` → `标题/摘要/发布时间/链接`; `code` → `https://finance.eastmoney.com/a/{code}.html`; no headers. |
| `stock_news_em` | `get_news(keyword=...)` | `search-api-web.../search/jsonp`; exact `cb`, JSON `param` (Python `json.dumps` spacing), `_`; JSONP strip, `<em>`/`(<em>`/`</em>)`/`</em>)` removal, `\u3000`→empty, `\r\n`→space, `http://finance.eastmoney.com/a/{code}.html`; Chrome UA + Referer (no hardcoded Cookie/fingerprint). |
| `fund_etf_hist_em` | `get_history` | `push2his.../kline/get`; `fields1/fields2/ut/klt=101/fqt=2/beg/end/secid`; `timeout=15`; 11-column comma rows, `日期,开盘,收盘,最高,最低,成交量,...`; `High/Low/Close` mapping corrected; empty klines → empty frame → `ETF history is empty or missing required columns`. |
| `stock_individual_notice_report` | `get_disclosures(kind="company")` | `np-anotice-stock.../ann`; page 1 for `total_hits`, then `1..=total_page` (page 1 re-fetched like AKShare); `codes` (`ann_type` starts `A` for multi-code) and `columns[0].column_name`; URL `https://data.eastmoney.com/notices/detail/{code}/{art_code}.html`; `begin_time/end_time` passed `YYYYMMDD` like Python; date cell `to_json` text. |
| `stock_research_report_em` | `get_research_reports` | `reportapi.../report/list`; first request reads `TotalPage`/`currentYear`, loop requests every page including 1 (`pageSize=5000`); dynamic `endTime={market year+1}-01-01`; 序号 1..N; PDF `https://pdf.dfcfw.com/pdf/H3_{infoCode}_1.pdf`; dynamic forecast column labels. |
| `fund_announcement_report_em` | `get_disclosures(kind="fund")` | `http://api.fund.eastmoney.com/f10/JJGG`; `type=3`, `_=ms`; Chrome UA + Referer; 8-cell `Data` rows → `[基金代码, 公告标题, 基金名称, 公告日期, 报告ID]`, sorted ascending by date in the adapter; **no URL is invented**. |
| `tool_trade_date_hist_sina` | `get_calendar` | `klc_td_sh.txt` → pure-Rust decoder → append `1992-05-04` → sort; `get_calendar` validates (`trade_date` present/non-empty, NaT/duplicates → `Invalid trading calendar`) and returns `TradingCalendar`. |
| Tencent quotes | `get_quotes` | `qt.gtimg.cn/q=` + sorted `sh`/`sz` codes; `qagent/0.1` UA + `gu.qq.com` Referer; 5 s; strict GBK (`encoding_rs`, errors → `UnicodeDecodeError` / wrapper text); 88-field `~` rows, `fields[2]==code`, `len>38`; name/latest/change_pct/volume/quote_time; `"nan"`→null; `provider_discount_rate` always null; stale-date and missing warnings; `partial_success`/`missing`; 16 MiB cap. |
| Tencent hfq daily | `get_tencent_history` | `web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=...`; `param` with commas literal, other chars `%XX`; `qagent/0.1` UA + Referer; 5 s; 2,000,000-byte cap; row order `Date, Open, Close, High, Low, Volume`; `hfqday` only, 1..=640 rows, 6-cell rows; duplicates/NaT/tz/non-midnight/out-of-range/nonfinite/nonpositive/illegal OHLC rejected; **no fallback to `day`/`qfqday`**; final errors `Tencent hfq history unavailable or invalid` / `Tencent hfq history failed ({type})`. |
| Tencent legacy daily | `fetch_tencent_daily` | `param=sh510300,day,,,70,qfq`; reads `qfqday`; `day`-only → `... unadjusted fallback is forbidden`. |
| Allocation / screen | `get_etf_allocation` / `screen_etfs` | 10-ETF universe, 60-session positive momentum, top 2 at 0.495, cash = `1 - sum(weights)` in Python order; W-FRI weekly schedule via qagent-core; 4-thread fetch pool; per-symbol `attrs.adjust != "hfq"` rejected; `validate_frame` requires exact expected sessions; failed symbols → `data_blocked`, `missing` sorted, warnings `"{symbol}: {err}"`, no quotes; snapshot JSON + canonical SHA-256; `screen_etfs` attaches display quotes only, keeps weights, `no_selection` / `partial_success` paths. |

## Python semantics preserved (verified byte-for-byte where noted)

- `_call` boundary: provider calls run on a worker thread; `join(CALL_TIMEOUT)` → overrun is
  `TimeoutError("AKShare {api} exceeded {CALL_TIMEOUT}s")` (30 default; `0.05s` for the test
  override), provider errors become `ValueError("AKShare {api} failed ({type});
  no data available")`, and a late provider result/exception is discarded. Unknown API names
  are impossible through the typed `AkCall`; the `APIS` allow-list constant is exported.
- `_time`/`_item`/`_envelope`: naive timestamps get `+08:00`, `Z`→`+00:00`, unknown → null;
  title candidate keys (`新闻标题` then `标题`, etc.), `or "Untitled"`, content fallback
  (`新闻内容` then `摘要`, then title), raw rows retained; empty items append the "No
  matching records..." warning; null `published_at` appends "Some publication times are
  unknown; fetched_at is not publication time."; warning dedupe preserves order.
- News freshness: unknown → exclude + warning; future (`stamp > now`) → exclude + warning;
  `stamp >= now - days` inclusive; descending string sort on `published_at`; truncate;
  fixed feed-coverage warning. Disclosures date filter uses `published_at[:10]` string
  comparison on the local date; sort descending; limit. Research sorts descending.
- `get_quotes`: validation order (list length/uniqueness → per-symbol six digits), sorted
  request codes (`sh` for codes starting `5`, else `sz`), `status`/`data_date`/`data`/
  `items`/`requested_symbols`/`returned_symbols`/`missing`/`source`/`fetched_at`/`warnings`,
  stale quote date vs `now` at `+08:00`, batch-missing warning, `returned_symbols` sorted
  (not deduped, like Python).
- `get_history`: validation order (symbol → `_date` → `start<=end`/`adjust=="hfq"` → call →
  non-empty/columns → datetime index → numeric → finite/positive → OHLC → range → sort).
  Missing sessions preserved; zero volume rejected; attributes in original order.
- `get_calendar`: provider rows passed through (the `1992-05-04` append is an AKShare
  provider behavior, so it lives in `HttpAkSource`, not in `get_calendar`); NaT/duplicates
  rejected; ascending normalized dates returned.
- `get_etf_allocation`: initial field order (18 keys), `fetched_at` from util clock, `now`
  aware `+08:00` date semantics, `today == execution` → `rebalance` else `wait`,
  `validate_calendar`, W-FRI schedule previous/upcoming requirements, 60-session warmup,
  `expected` slice, same-source hfq, failure warnings sorted by symbol, ranked row field
  order (`symbol, rank, score, eligible, target_weight, underlying, signal_date,
  return_60d, source_type, content_status`), target weight insertion order = rank order,
  cash float arithmetic order, snapshot field order, canonical `sort_keys` compact JSON and
  SHA-256 (Python `store.save_snapshot` hash verified on 3 cases), `data_blocked`/`success`
  payloads, `_snapshot` appended last.
- `screen_etfs`: `limit` 1..5 first; `method`/`evaluated` appended; non-success returned
  untouched; eligible rows first `limit`; display-price warning; quote merge appends
  `name, latest_price, change_pct, quote_time` in that order; quote failure → selected
  symbols in `missing`, `partial_success`, warning; `missing`/warnings from quotes;
  `quote_source` appended last; `no_selection` status.
- `paper_data`: `parse_history` check order/messages (`unavailable; no other price basis is
  accepted` / `Invalid Tencent hfq daily row` / `Invalid Tencent hfq OHLCV or date range`);
  column permutation is exact (`Open,High,Low,Close,Volume`); attrs include `limitation`.
  `get_tencent_history` remaps every `ValueError` (size limit, JSON/UTF-8/date/row/OHLC) to
  `Tencent hfq history unavailable or invalid`, network failures to `... failed ({type})`;
  `_fetch_tencent_daily` keeps its original wrapper and unadjusted-fallback refusal.

## Verification numbers (2026-12-20, Windows x64, Rust 1.99.1, Python 3.12.10, pandas 2.3.3, akshare 1.18.96)

- `cargo test --manifest-path rust/qagent-data/Cargo.toml`: **55 passed, 0 failed, 0 ignored**
  — 12 lib unit tests (`src/`; includes the two week-date tests added by the backtest
  agent and the pandas `double_precision` edge test), 21 data/paper scenarios
  (`tests/data_test.rs`), 16 HTTP adapter tests
  (`tests/http_adapter_test.rs`), 5 transport tests (`tests/transport_test.rs`), 1 golden
  test (`tests/golden.rs`); 0 ignored.
- `cargo clippy --all-targets -- -D warnings`: **clean (0 warnings)**.
- `cargo fmt -- --check`: **clean** (exit 0).
- `tests/differential.py` (offline, original Python + original `data._call` wrapper + real
  AKShare 1.18.96 parsing with HTTP mocked + original JS calendar decoder via
  `py_mini_racer` + original strategy): **113 cases, 113 ok, 38 error cases, 0 mismatches;
  113/113 lines byte-exact; golden 292,704 bytes;
  `store_hash_checked: 3`** (Python `Store.save_snapshot(snapshot) == snapshot_id` for the
  allocation snapshot, `screen_ok` and `screen_quote_failure`).
- Original Python tests (`tests/test_data.py`, `tests/test_paper_data.py`) were **not
  modified**; the Rust scenarios mirror their 16 tests, and `tests/test_data.py`'s
  13 scenarios are additionally covered end-to-end by the differential (some via raw HTTP
  fixtures, allocation/screen via synthetic market data).
- Fixtures: 112 files, 2,035,776 bytes. Golden: 113 lines, 292,704 bytes.

Reproduce from the repository root:

```powershell
$cargo = 'F:\环境\rust\cargo\bin\cargo.exe'
& $cargo test --manifest-path rust\qagent-data\Cargo.toml
& $cargo clippy --manifest-path rust\qagent-data\Cargo.toml --all-targets -- -D warnings
& $cargo fmt --check --manifest-path rust\qagent-data\Cargo.toml
$env:PYTHONPATH = 'src'
.venv\Scripts\python.exe rust\qagent-data\tests\differential.py
.venv\Scripts\python.exe rust\qagent-data\tests\differential.py --write-golden
.venv\Scripts\python.exe rust\qagent-data\tests\make_fixtures.py   # also verifies the JS calendar oracle
& $cargo build --manifest-path rust\qagent-data\Cargo.toml --bin data-driver
```

`differential.py` needs `rust\qagent-data\target\debug\data-driver.exe` (built by
`cargo test`/`cargo build`); `--rust-bin` overrides it. The golden test (`cargo test`) needs
no Python at all. **No live network request was made during this port; no live endpoint
probe was run.**

## Differential coverage (28 cases)

Raw HTTP end-to-end (Rust `HttpAkSource`/Tencent transport vs original Python with
`requests.get`/`urlopen` mocked, and real AKShare parsing): `news_global`, `news_stock`,
`disclosures_company` (2-page pagination), `disclosures_fund`, `research` (2-page
pagination), `history`, `calendar` (Rust decoder vs original JS decoder → AKShare →
`get_calendar`), `quotes_success` (GBK), `quotes_partial` (missing symbol, stale date,
`partial_success`), `tencent_hfq`, `tencent_day_only`, `tencent_daily_fallback`.
Provider-boundary/logic cases: `history_invalid` (zero volume / illegal OHLC / NaN),
`calendar_timeout` (0.05 s deadline + slow provider), `calendar_provider_error`
(`ConnectionError` → `AKShare ... failed (ConnectionError)`), `quotes_error` (transport
timeout), `parse_history` (valid + `day`/`qfqday`/illegal OHLC/NaN/out-of-range).
Allocation/screen (original `data.get_etf_allocation`/`screen_etfs` + `strategy.py` with
patched market functions vs Rust `MarketData`): `alloc_rebalance`, `alloc_wait`
(21st/23rd), `alloc_short_week` (excluded sessions + future prices unchanged),
`alloc_snapshot`, `alloc_snapshot_changed` (future mutation changes snapshot_id but not
weights), `alloc_blocked` (missing/future/qfq/zero-volume/stale → `data_blocked`, missing
`[510300]`, empty weights, null cash/snapshot), `alloc_bad_calendar` (short/through-today/
reversed → `data_blocked`, provider not called), `screen_ok`, `screen_failure`,
`screen_quote_failure`, `screen_no_selection`.

## Not covered / deliberate boundaries (do not claim these)

- **No live probes**: endpoint availability, Eastmoney anti-bot (plain `reqwest` without the
  hardcoded Cookie / Chrome TLS fingerprint for `stock_news_em`), fund `http` redirects,
  `begin_time/end_time` date format (`YYYYMMDD` per Python source), `pageSize=5000` server
  truncation, current Sina payload format/coverage, and Tencent field semantics/units are
  **unverified**. Every response-shaped fixture is synthetic. No opt-in live test was added.
- **No app/CLI wiring**: `rust/app`, `backtest.py`, `paper.py`, `planning.py`, `episode.py`,
  `agent.py`, `cli.py` still use the Python data layer; `qagent-data` is not registered in
  `rust/MAP.md` and not added to `rust/app` (lead integrates). `rust/store` is not a Rust
  dependency; the store-hash equivalence is checked in the Python differential only.
- **Provider row fidelity**: the adapters reproduce the rows AKShare produced in the
  differential fixtures for the mapped columns (column order, date cells as
  `YYYY-MM-DDT00:00:00.000`, int-preserving `to_numeric` columns, nulls for unparseable
  numbers). Raw `fund_etf_hist_em` rows are not exposed by `get_history`. DataFrame
  `int64` vs `float64` dtype is **not** preserved by the typed port: `DailyFrame` values are
  `f64`, so a Python `to_numpy().tolist()` that yields JSON ints (integer-string hfq rows)
  would differ in JSON text; the differential uses decimal strings for hfq fixtures and the
  Rust unit tests still cover integer strings (typed boundary). `pandas.to_numeric`
  int-vs-float coercion for arbitrary string tokens is approximated (integer tokens → int,
  otherwise float).
- **AKShare non-2xx / pagination / caps**: AKShare mostly parses error bodies rather than
  calling `raise_for_status`; the direct adapter explicitly maps non-2xx to provider detail
  `HTTPError` (and Tencent to `... failed (HTTPError)`/`(URLError)`). Paginated endpoints are
  capped at 200 pages and AKShare responses at 8 MiB; exceeding raises a provider failure
  (`ValueError`/`TooLarge` mapping) instead of truncating. Python only has the 30 s deadline
  and no byte cap.
- **Typed argument boundary**: Python's dynamic validation (non-list `symbols`, `bool`
  `limit`/`days`, non-str keyword/symbol, non-int `limit`, naive/non-datetime `now`, `_date`
  on non-str) is not representable; Rust takes `&[String]`/`&str`/`i64`/`Option<PyDateTime>`.
  As a result (a) the `now must be a timezone-aware datetime` warning path in
  `get_etf_allocation` is unreachable through the typed API (all `PyDateTime`s are aware),
  and (b) `type(limit) is int` / `bool` rejection is not modelled.
- **Date/time parsing**: `_date` supports extended/basic/week ISO dates with Python-like
  `Invalid isoformat string`/range messages (week-date error text approximated);
  `_time`/`pd.to_datetime` support the ISO date / date-time / offset / fractional forms used
  by the data sources plus `NaT`; other pandas-recognized formats (epoch numbers, month
  names, ambiguous day-first strings) are rejected. `get_calendar`/`get_history` reject
  timezone-aware or non-midnight values with the calendar/frame error text (Python's
  `get_calendar` alone would pass a non-normalized index through, and `get_history` would
  raise `TypeError` when comparing tz-aware to naive bounds) — typed boundary; not exercised
  by the original tests.
- **Numeric error text**: invalid non-numeric history/tencent cell text maps to
  `ValueError("Unable to parse string \"x\" at position N")`; N is the row position (pandas
  may report the Series index label/position differently for non-default indexes; not
  probed beyond the tested cases). `NaN`/underscore strings are rejected like
  `pandas.to_numeric`, while `inf`/`Infinity` are accepted and then fail the finite check.
  `float()` parsing supports underscores/whitespace/`inf`/`nan` for `_number`; container
  `repr` in `python_str` is approximate (raw rows use primitives).
- **Quotes parsing edge cases**: strict CP936 GBK via `gbk_reject::decode_gbk_strict`
  (WHATWG `encoding_rs::GBK` alone accepts `0x80` and 2,149 byte pairs CPython `gbk`
  rejects; the embedded rejection table closes that gap; other Python/encoding_rs
  versions were not re-enumerated). `splitlines` covers `\n`, `\r\n`, `\r`, `\x0b`,
  `\x0c`, `\x1c-\x1e`, `\x85`, `\u2028`, `\u2029`; the regex is
  `^v_(?:sh|sz)(\d{6})="(.*)";$` (Unicode `\d`, matching Python's full-width digits);
  duplicate response lines for one symbol are preserved in `data` (`returned_symbols`
  keeps duplicates) while `found` is a set. `QuoteItem.volume` is `i128`: amounts beyond
  ~1.7e38 saturate (Python `int(float)` is arbitrary precision; unfixed, see
  REVIEW-FIXES.md).
- **Calendar decoder**: valid packed payloads match the original JS decoder (fixture + JS
  oracle); wrong dispatch id / version `s>1` / truncated / empty payloads map to explicit
  provider failures (`ValueError`/`IndexError`) matching the eventual AKShare failure, and
  invalid base64 characters are rejected explicitly (JS `indexOf(-1)` could decode garbage
  instead); malformed-input behavior against the real JS was not exhaustively fuzzed. The
  encoder used for fixtures lives only in `tests/make_fixtures.py`; the Rust crate contains
  only the decoder.
- **Allocation**: `now` typed; errors in `get_calendar`/`get_history`/`get_quotes` are
  represented by `DataError` classes; non-`ValueError`/`TimeoutError` errors only contribute
  their class name to warnings (tested for `KeyError`-style paths only indirectly).
  `screen_etfs` propagates a non-`ValueError`/`TimeoutError` quote error as `Err` (Python
  would propagate the exception). Thread pool concurrency is 4; deterministic outputs are
  verified; no timing/ordering test relies on completion order. `store.save_snapshot` parity
  is verified through the Python differential; Rust→store cross-write is not a dependency.
- **Not ported here**: `backtest.py`, `paper.py`, `episode.py`, `planning.py`, `agent.py`,
  `cli.py`, `tui.py`, `feishu.py`, `materials.py`, `memory.py`, `expert.py`, `trajectory.py`.
  `paper_data` has only the two data capabilities (`parse_history`/`get_tencent_history`) plus
  the legacy `_fetch_tencent_daily`; session/trading persistence belongs to `paper.py`.
  `planning.py` quote consumers (same market date, age < 300 s) read `quote_time`/`now` in
  future wiring.

## Wiring plan for later backtest / paper / planning / episode / CLI

1. **History/calendar**: `DataClient::get_history(...)` → `HistoryFrame.frame` (`DailyFrame`);
   `validate_frame(&FrameInput::from(&frame), &CalendarInput::from_dates(expected), symbol)`
   for calendar-aware validation; `DataClient::get_calendar()` returns the
   `TradingCalendar` used by `weekly_schedule`/`get_loc`/`rotation_targets`.
   `expected`/`calendar` date formatting is `qagent_core::format_date`; snapshot prices are
   `HistoryFrame::rows()`.
2. **Allocation/plan/review**: `DataClient::get_etf_allocation(now)` / `screen_etfs(limit)`
   return exact payload JSON (`to_json` / `to_pyjson`) for CLI and the agent's tool envelope;
   `snapshot()` → `rust/store` `save_snapshot` once the store dependency is wired; strip
   `_snapshot` before model/event summaries exactly like `agent.py` does.
3. **Backtest**: use `DataClient::get_calendar` + `get_history` per symbol in sorted order,
   `FrameInput`/`RawDateFrame` + `validate_frame` with expected sessions; build close/open
   `SymbolFrame`s for `qagent_core::rotation_targets`; snapshot payload metadata uses
   `HistoryAttrs` (`source`, `fetched_at`, `adjust`, `symbol`). Missing sessions/zero volume
   stay hard failures; never intersect/shorten the pool.
4. **Paper/episode**: choose `get_history` (AKShare hfq) or `get_tencent_history` (Tencent
   hfq) by `history_source`; both return `HistoryFrame` with `adjust="hfq"` and
   `source`/`limitation` metadata; a failed provider call creates no session and no fallback.
   `get_quotes` provides display/reference quote times (`quote_time` `+08:00`); planning's
   300 s / same-market-date checks compare instants via `PyDateTime::instant_micros()`.
5. **CLI/error boundaries**: map `DataError::class_name()`/`message()` to Python-compatible
   failure text (`ValueError`/`TimeoutError`); `data_blocked` results are successful return
   values, not exceptions. Keep `DataError` text for warnings/`missing` via `warn_text()`.
6. **Live verification (opt-in, separate)**: before claiming production connectivity, run a
   recorded probe for each of the 7 endpoints + Tencent (raw bytes saved outside the repo or
   under an ignored directory), confirm `stock_news_em` reachability without cookies/TLS
   impersonation, notice date format, research page size, fund `http` redirect, Sina payload
   dispatch/version and Tencent field units; update fixtures/adapters with findings, never
   in default tests.
7. **MAP**: lead registers `qagent-data` and the final gate/diff numbers; this note does not
   edit `rust/MAP.md`.

## Second review (`REVIEW.md`, 2026-12-20 evening): fixes, network policy, remaining gaps

Full per-item status is in [`REVIEW-FIXES.md`](REVIEW-FIXES.md); the headline:

- **P0 D1–D10 + D13 fixed and covered by new differential cases** (hfq oversize/non-object;
  `fund_etf_hist_em` null/`klines` shapes and ragged rows; all-null columns/absent keys;
  notice multi-code positional alignment and whole-page `columns` skip; news `code` /
  research `infoCode` null-vs-missing; research pandas numeric dtype + `double_precision=10`
  + non-finite→null; strict CP936 GBK; container-null error classes; JSONP multibyte tail
  no-panic). D11/D12/D14/D16/D17/D18 were also fixed as listed there.
- **Network policy** (`transport.rs`): `ReqwestTransport::new()` enables `system-proxy`
  (environment + Windows/macOS system proxy), native OS roots **and** bundled webpki roots
  (`rustls-tls-native-roots` + `rustls-tls-webpki-roots`, both `tls_built_in_*_certs(true)`),
  same-host-only redirects (≤10, `http`/`https`), `retry::never()`, gzip/deflate decoding;
  `without_proxy()` is for local tests. Per-request timeout is a **total** deadline
  (Tencent 5 s, fund 15 s, other AKShare 300 s so the outer `_call` 30 s wins); Python's
  per-socket read timeout differs on slow-drip responses (known boundary). Local TCP tests
  cover redirect/timeout/no-retry/cap; **no real endpoint or TLS handshake was exercised**.
  `HttpAkSource` has its own `call_timeout`; `DataClient::with_timeouts` does not update an
  already-built `HttpAkSource` — wiring must set both (defaults are already consistent).
- **Deliberately still unfixed** (details in REVIEW-FIXES.md §3): D15 `get_calendar`
  non-normalized/tz-aware/int rows (typed `TradingCalendar` cannot represent them; direct
  callers differ, allocation still `data_blocked` both sides); `QuoteItem.volume` beyond
  `i128`; `get_history` `YYYY/MM/DD` index dates; incomplete pandas flexible-date formats;
  research `currentYear` non-int; exotic notice/fund/klines shapes; provider JSON
  `NaN`/`Infinity` literals rejected by serde_json; 32/64 MiB safety caps and explicit
  non-2xx `HTTPError` (known-diffs vs Python); stock-news anti-bot headers/fingerprint;
  error-type-name approximations; `endTime` +08 year vs host-local year; `_` ms truncation;
  optional `fetched_at` parameter on the public `parse_history`.
