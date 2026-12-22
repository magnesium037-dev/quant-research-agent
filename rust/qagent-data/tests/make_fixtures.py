"""Regenerate the offline fixtures for rust/qagent-data.

All payloads are synthetic (shape-compatible with the public endpoints recorded in
rust/research/market-data.md) and contain no real market data. The Sina calendar fixture
is encoded by an independent Python encoder for the packed stream; this script verifies
the encoding against the original JavaScript decoder (`akshare.stock.cons.hk_js_decode`
run through py_mini_racer) so the fixture and the Rust decoder have a real oracle.

Run from the repository root:  .venv\\Scripts\\python.exe rust\\qagent-data\\tests\\make_fixtures.py
No network is used.
"""

import base64
import datetime
import json
import os
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIXTURES = HERE / "fixtures"
FIXTURES.mkdir(exist_ok=True)
_MISSING = object()

BASE = datetime.date(1990, 12, 19)  # epoch day 7657 in the original decoder


def advance(offset):
    offset += 1
    residue = offset % 7
    if residue == 3:
        offset += 2
    elif residue == 4:
        offset += 1
    return offset


def encode_dates(dates):
    """Encode a sorted list of trading dates into the Sina `R` bit stream."""
    offsets = [(d - BASE).days for d in dates]
    bits = []

    def put(value, width):
        for index in range(width):
            bits.append((value >> index) & 1)

    put(139, 12)  # dispatch _139 -> R
    put(63, 6)  # s = 63 ^ 63 = 0
    put(offsets[0], 18)
    put(offsets[-1], 18)
    offset = offsets[0] - 1
    end = offsets[-1]
    n = -1
    run_bits = 0
    first = True
    index = 0
    while offset < end:
        offset = advance(offset)
        if n <= 0:
            # Header read at `offset`. `w` is the number of dates emitted in this run.
            if first:
                assert offsets[index] == offset, (offsets[index], offset)
            else:
                expected = advance(offset)
            w = 0
            probe = offset if first else advance(offset)
            while index + w < len(offsets) and offsets[index + w] == probe:
                w += 1
                probe = advance(probe)
            if first:
                assert w >= 1
                put(1, 1)  # y = 1 -> read N()
                put(1, 1)  # N: sign +
                put(31, 5)  # five one-bits -> e = 6
                put(0, 1)
                run_bits = 6
                put(w, 18)
                # decoder: n = w + 1; t = [e]; n -= 1; n -= 1 -> n = w - 1.
                # This header iteration emits the first date; w - 1 more follow.
                index += 1
                n = w - 1
                first = False
                continue
            else:
                put(0, 1)  # y = 0, run_bits stays 6
                put(w, 18)
                # decoder: n = w + 1; n -= 1 -> n = w. The current day is skipped;
                # the next w iterations emit w dates.
                n = w
                continue
        else:
            # Emit `offset`: it must be the next expected date.
            assert index < len(offsets) and offsets[index] == offset, (
                offsets[index] if index < len(offsets) else None,
                offset,
            )
            index += 1
            n -= 1
    assert index == len(offsets), (index, len(offsets))
    alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    chars = []
    for start in range(0, len(bits), 6):
        chunk = bits[start : start + 6]
        value = 0
        for j, bit in enumerate(chunk):
            value |= bit << j
        chars.append(alphabet[value])
    return "".join(chars)


def verify_with_js(encoded, expected_dates):
    from akshare.stock.cons import hk_js_decode
    import py_mini_racer

    js = py_mini_racer.MiniRacer()
    js.eval(hk_js_decode)
    decoded = js.call("d", encoded)
    decoded_dates = [
        (d.strftime("%Y-%m-%d") if hasattr(d, "strftime") else str(d)[:10]) for d in decoded
    ]
    assert decoded_dates == expected_dates, (decoded_dates[:5], expected_dates[:5])
    return decoded_dates


def write_json(name, payload):
    (FIXTURES / name).write_text(
        json.dumps(payload, ensure_ascii=False, indent=1) + "\n", encoding="utf-8"
    )


def main():
    # --- Sina calendar: 2024 trading dates with weekend + multi-day holiday gaps.
    # 1992-05-04 is intentionally absent: AKShare appends it and sorts.
    calendar_dates = [
        "2024-01-02", "2024-01-03", "2024-01-04", "2024-01-05",
        "2024-01-08", "2024-01-09",
        "2024-01-17", "2024-01-18",
        "2024-01-22",
        "2024-02-05", "2024-02-06", "2024-02-07", "2024-02-08",
    ]
    encoded = encode_dates([datetime.date.fromisoformat(d) for d in calendar_dates])
    verify_with_js(encoded, calendar_dates)
    (FIXTURES / "calendar.txt").write_text(
        'var klc_td_sh="%s";\n' % encoded, encoding="utf-8"
    )
    write_json("calendar.expected.json", {"decoded": calendar_dates, "appended": "1992-05-04"})

    # --- Eastmoney fast news list (stock_info_global_em).
    write_json(
        "fast_news.json",
        {
            "data": {
                "fastNewsList": [
                    {"title": "快讯一", "summary": "摘要一", "showTime": "2026-09-16 08:00:00", "code": "202609160001"},
                    {"title": "快讯二", "summary": "摘要二", "showTime": "2026-09-01 09:30:00", "code": "202609010002"},
                    {"title": "快讯三", "summary": "摘要三", "showTime": "2026-09-18 10:00:00", "code": "202609180003"},
                    {"title": "快讯四", "summary": "摘要四", "showTime": "unknown", "code": "202609170004"},
                    {"title": "快讯五", "summary": "摘要五", "showTime": "2026-09-16 12:00:00", "code": "202609160005"},
                ]
            }
        },
    )

    # --- Eastmoney stock news JSONP (stock_news_em).
    stock_news_inner = {
        "result": {
            "cmsArticleWebOld": [
                {
                    "date": "2026-09-16 10:00:00",
                    "mediaName": "证券时报",
                    "code": "202609161235",
                    "title": "中<em>芯</em> 国际 (<em>测试</em>) 快讯",
                    "content": "正文<em>重点</em>\u3000第二行\r\n继续",
                    "image": "",
                },
                {
                    "date": "2026-09-15 09:00:00",
                    "mediaName": "上海证券报",
                    "code": "202609150099",
                    "title": "另一条 (<em>公告</em>) 消息",
                    "content": "内容 <em>加粗</em>\r\n结束",
                    "image": "",
                },
            ]
        }
    }
    callback = "jQuery35101792940631092459_1764599530165"
    (FIXTURES / "stock_news.txt").write_text(
        callback + "(" + json.dumps(stock_news_inner, ensure_ascii=False) + ")", encoding="utf-8"
    )

    # --- Eastmoney ETF kline (fund_etf_hist_em): kline fields are
    # 日期,开盘,收盘,最高,最低,成交量,成交额,振幅,涨跌幅,涨跌额,换手率.
    write_json(
        "etf_history.json",
        {
            "data": {
                "klines": [
                    "2024-01-02,1.0,2.0,2.0,1.0,100.0,1000.0,0.0,0.0,0.0,0.0",
                    "2024-01-04,2.0,2.0,3.0,1.0,200.0,2000.0,0.0,0.0,0.0,0.0",
                ]
            }
        },
    )
    write_json("etf_history_empty.json", {"data": {"klines": []}})

    # --- Eastmoney notices (stock_individual_notice_report): 2 pages.
    def notice_item(art_code, date, title, column_name):
        return {
            "art_code": art_code,
            "display_time": date,
            "eiTime": "",
            "notice_date": date,
            "title": title,
            "column_code": "col1",
            "ann_type": "A",
            "inner_code": "inner",
            "market_code": "1",
            "codes": [{"stock_code": "600519", "short_name": "贵州茅台", "ann_type": "A"}],
            "columns": [{"column_code": "col1", "column_name": column_name}],
        }

    notice_page1 = [
        notice_item("AN001", "2026-09-10 00:00:00", "关于分红方案的公告", "重大事项"),
        notice_item("AN002", "2026-09-01 00:00:00", "关于回购进展的公告", "持股变动"),
    ]
    notice_page2 = [notice_item("AN003", "2026-08-20 00:00:00", "关于半年报的公告", "财务报告")]
    write_json("notice_initial.json", {"data": {"total_hits": 120, "list": []}})
    write_json("notice_page1.json", {"data": {"total_hits": 120, "list": notice_page1}})
    write_json("notice_page2.json", {"data": {"total_hits": 120, "list": notice_page2}})

    # --- Eastmoney research reports (stock_research_report_em): TotalPage=2.
    def report_item(title, code, publish_date, info_code, count, eps, pe, org):
        return {
            "title": title,
            "stockName": "贵州茅台",
            "stockCode": code,
            "emRatingName": "买入",
            "orgSName": org,
            "publishDate": publish_date,
            "infoCode": info_code,
            "count": count,
            "predictThisYearEps": eps,
            "predictThisYearPe": pe,
            "predictNextYearEps": eps,
            "predictNextYearPe": pe,
            "predictNextTwoYearEps": eps,
            "predictNextTwoYearPe": pe,
            "indvInduName": "白酒",
        }

    report_page1 = [report_item("半年报点评", "600519", "2026-09-05", "INFO001", 12, 30.5, 25.1, "中信证券")]
    report_page2 = [report_item("深度报告", "600519", "2026-09-01", "INFO002", 11, 30.0, 25.0, "华泰证券")]
    write_json(
        "research_initial.json",
        {"TotalPage": 2, "currentYear": 2026, "data": report_page1},
    )
    write_json("research_page1.json", {"TotalPage": 2, "currentYear": 2026, "data": report_page1})
    write_json("research_page2.json", {"TotalPage": 2, "currentYear": 2026, "data": report_page2})

    # --- Tiantian Fund periodic reports (fund_announcement_report_em): 8-cell rows.
    write_json(
        "fund_jjgg.json",
        {
            "Data": [
                ["510300", "2026年第二季度报告", "沪深300ETF", "", "", "2026-06-30", "", "RID001"],
                ["510300", "2025年年度报告", "沪深300ETF", "", "", "2025-12-31", "", "RID002"],
                ["510300", "2026年第一季度报告", "沪深300ETF", "", "", "2026-03-31", "", "RID003"],
            ]
        },
    )

    # --- Tencent realtime quote (GBK): 88 tilde fields, latest price NaN.
    def quote_line(code, latest, stamp):
        fields = [""] * 88
        fields[1] = "沪深300ETF"
        fields[2] = code
        fields[3] = latest
        fields[4] = "1.0"
        fields[5] = "1.0"
        fields[6] = "100.0"
        fields[30] = stamp
        fields[32] = "0.0"
        prefix = "sh" if code.startswith("5") else "sz"
        return 'v_%s%s="%s";' % (prefix, code, "~".join(fields))

    quote_text = "\n".join(
        [
            quote_line("510300", "nan", "20260918150000"),
            'v_sh999999="broken";',
            quote_line("510500", "1.0", "20260918150000"),
        ]
    )
    (FIXTURES / "quotes.gbk").write_bytes(quote_text.encode("gbk"))
    write_json(
        "quotes_single.gbk.json",
        {"hex": quote_line("510300", "nan", "20260918150000").encode("gbk").hex()},
    )
    write_json(
        "quotes_two.gbk.json",
        {
            "hex": (
                quote_line("510300", "1.0", "20260918150000")
                + "\n"
                + quote_line("510500", "1.0", "20260918150000")
            ).encode("gbk").hex()
        },
    )

    # --- Tencent hfq daily history (row order: Date, Open, Close, High, Low, Volume).
    write_json(
        "tencent_hfq.json",
        {
            "data": {
                "sh510300": {
                    "hfqday": [
                        ["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"],
                        ["2024-01-03", "11.0", "12.0", "13.0", "10.0", "200.0"],
                    ]
                }
            }
        },
    )
    write_json(
        "tencent_day_only.json",
        {
            "data": {
                "sh510300": {
                    "day": [
                        ["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"],
                        ["2024-01-03", "11.0", "12.0", "13.0", "10.0", "200.0"],
                    ]
                }
            }
        },
    )
    # --- REVIEW P0 fixtures (synthetic, offline) -------------------------------------
    # Tencent hfq oversize: valid JSON padded to 2,000,001 bytes (Python read cap 2,000,001).
    hfq_valid = json.dumps(
        {"data": {"sh510300": {"hfqday": [["2024-01-02", "10.0", "11.0", "12.0", "9.0", "100.0"]]}}},
        ensure_ascii=False,
    ).encode("utf-8")
    (FIXTURES / "tencent_hfq_oversize.bin").write_bytes(
        hfq_valid + b" " * (2_000_001 - len(hfq_valid))
    )
    (FIXTURES / "tencent_null.json").write_text("null", encoding="utf-8")
    (FIXTURES / "tencent_list.json").write_text("[]", encoding="utf-8")
    (FIXTURES / "tencent_str.json").write_text('"x"', encoding="utf-8")

    # ETF history container/klines edge shapes.
    write_json("etf_history_data_null.json", {"data": None})
    write_json("etf_history_data_foo.json", {"data": {"foo": 1}})
    write_json("etf_history_klines_str.json", {"data": {"klines": "abc"}})
    write_json("etf_history_klines_obj.json", {"data": {"klines": {}}})
    write_json(
        "etf_history_ragged.json",
        {
            "data": {
                "klines": [
                    "2024-01-02,1.0,2.0,2.0,1.0,100.0,1000.0,0.0,0.0,0.0,0.0",
                    "2024-01-04,2.0,2.0,3.0,1.0,200.0,2000.0,0.0,0.0,0.0",
                ]
            }
        },
    )
    # Integer-token klines: pandas to_numeric keeps int64 columns -> to_json emits ints.
    write_json(
        "etf_history_integer.json",
        {
            "data": {
                "klines": [
                    "2024-01-02,1,2,2,1,100,1000,0,0,0,0",
                    "2024-01-04,2,2,3,1,200,2000,0,0,0,0",
                ]
            }
        },
    )

    # Fast-news null/missing columns.
    def fast_news(item):
        return {"data": {"fastNewsList": [item]}}

    write_json("fast_news_null_title.json", fast_news({"title": None, "summary": "s", "showTime": "2026-09-16 08:00:00", "code": "c1"}))
    write_json("fast_news_null_showtime.json", fast_news({"title": "t", "summary": "s", "showTime": None, "code": "c1"}))
    write_json("fast_news_null_summary.json", fast_news({"title": "t", "summary": None, "showTime": "2026-09-16 08:00:00", "code": "c1"}))
    write_json("fast_news_null_code.json", fast_news({"title": "t", "summary": "s", "showTime": "2026-09-16 08:00:00", "code": None}))
    write_json("fast_news_missing_code.json", fast_news({"title": "t", "summary": "s", "showTime": "2026-09-16 08:00:00"}))

    # Stock-news JSONP variants.
    def jsonp(items):
        return callback + "(" + json.dumps({"result": {"cmsArticleWebOld": items}}, ensure_ascii=False) + ")"

    def article(title, code, date="2026-09-16 10:00:00"):
        item = {"date": date, "mediaName": "证券时报", "title": title, "content": "正文", "image": ""}
        if code is not _MISSING:
            item["code"] = code
        return item

    (FIXTURES / "stock_news_null_title.txt").write_text(
        jsonp([{"date": "2026-09-16 10:00:00", "mediaName": "证券时报", "code": "c1", "title": None, "content": "正文", "image": ""}]),
        encoding="utf-8",
    )
    (FIXTURES / "stock_news_null_code.txt").write_text(
        jsonp([article("一", None), article("二", "cv2")]), encoding="utf-8"
    )
    (FIXTURES / "stock_news_missing_code.txt").write_text(
        jsonp([article("一", _MISSING), article("二", _MISSING)]), encoding="utf-8"
    )
    (FIXTURES / "stock_news_multibyte_tail.txt").write_text(
        jsonp([]) + "\u3000", encoding="utf-8"
    )
    # Null containers (D10): fast-news `data:null`, stock-news `result:null`, notice `data:null`.
    write_json("fast_news_data_null.json", {"data": None})
    (FIXTURES / "stock_news_result_null.txt").write_text(
        callback + "(" + json.dumps({"result": None}, ensure_ascii=False) + ")", encoding="utf-8"
    )
    write_json("notice_data_null.json", {"data": None})

    # Notice multi-code/positional-alignment, bad-columns page skip, missing fields, numeric code.
    def notice_item(art_code, notice_date, title, codes, columns):
        item = {"notice_date": notice_date, "title": title, "codes": codes, "columns": columns}
        if art_code is not _MISSING:
            item["art_code"] = art_code
        return item

    def code(stock_code, short_name, ann_type="A"):
        return {"stock_code": stock_code, "short_name": short_name, "ann_type": ann_type}

    def column(name="重大事项"):
        return [{"column_code": "col1", "column_name": name}]

    write_json("notice_mc_initial.json", {"data": {"total_hits": 2, "list": []}})
    write_json(
        "notice_mc_page1.json",
        {
            "data": {
                "total_hits": 2,
                "list": [
                    notice_item("AN001", "2026-09-10 00:00:00", "多代码无A", [code("600520", "A520", "B"), code("600521", "A521", "C")], column()),
                    notice_item("AN002", "2026-09-04 00:00:00", "单代码", [code("000001", "平安银行")], column("持股变动")),
                ],
            }
        },
    )
    write_json("notice_bc_initial.json", {"data": {"total_hits": 200, "list": []}})
    write_json(
        "notice_bc_page1.json",
        {
            "data": {
                "total_hits": 200,
                "list": [
                    notice_item("AN010", "2026-09-10 00:00:00", "坏列", [code("600520", "A520")], []),
                    notice_item("AN011", "2026-09-09 00:00:00", "同页正常", [code("600521", "A521")], column()),
                ],
            }
        },
    )
    write_json(
        "notice_bc_page2.json",
        {
            "data": {
                "total_hits": 200,
                "list": [notice_item("AN012", "2026-09-08 00:00:00", "下一页", [code("600522", "A522")], column())],
            }
        },
    )
    for label, field in (("title", "title"), ("date", "notice_date"), ("art", "art_code")):
        write_json("notice_mf_%s_initial.json" % label, {"data": {"total_hits": 1, "list": []}})
        item = notice_item("AN020", "2026-09-10 00:00:00", "缺字段", [code("600520", "A520")], column())
        del item[field]
        write_json("notice_mf_%s_page1.json" % label, {"data": {"total_hits": 1, "list": [item]}})
    write_json("notice_num_initial.json", {"data": {"total_hits": 1, "list": []}})
    write_json(
        "notice_num_page1.json",
        {
            "data": {
                "total_hits": 1,
                "list": [notice_item("AN100", "2026-09-10 00:00:00", "数字代码", [code(600519, "贵州茅台")], column())],
            }
        },
    )

    # Research variants.
    def report(title, **overrides):
        item = {
            "title": title,
            "stockName": "贵州茅台",
            "stockCode": "600519",
            "emRatingName": "买入",
            "orgSName": "中信证券",
            "publishDate": "2026-09-05",
            "infoCode": "INFO001",
            "count": 12,
            "predictThisYearEps": 30.5,
            "predictThisYearPe": 25.1,
            "predictNextYearEps": 31.5,
            "predictNextYearPe": 24.1,
            "predictNextTwoYearEps": 32.5,
            "predictNextTwoYearPe": 23.1,
            "indvInduName": "白酒",
        }
        item.update(overrides)
        return item

    write_json("research_all_null_forecast_initial.json", {"TotalPage": 1, "currentYear": 2026, "data": []})
    write_json(
        "research_all_null_forecast_page1.json",
        {"TotalPage": 1, "currentYear": 2026, "data": [report("预测为空", predictNextTwoYearEps=None)]},
    )
    write_json("research_mixed_initial.json", {"TotalPage": 1, "currentYear": 2026, "data": []})
    write_json(
        "research_mixed_page1.json",
        {
            "TotalPage": 1,
            "currentYear": 2026,
            "data": [
                report("混合一", count=12, predictThisYearEps=30, stockCode=600519, predictNextTwoYearEps=None),
                report("混合二", count=11.5, predictThisYearEps=30.5, stockCode="600520", predictNextTwoYearEps=None),
            ],
        },
    )
    write_json("research_precision_initial.json", {"TotalPage": 1, "currentYear": 2026, "data": []})
    write_json(
        "research_precision_page1.json",
        {
            "TotalPage": 1,
            "currentYear": 2026,
            "data": [
                report("精度一", predictThisYearEps=0.1234567890123, count=1.00000000005),
                report("精度二", predictThisYearEps=1.23456789012345, count=123456789.12345679),
                report("精度三", predictThisYearEps=1e20, count=5e-11),
            ],
        },
    )
    inf_row1 = report(
        "非有限一",
        count=True,
        predictThisYearEps=0,
        predictThisYearPe="Inf",
        predictNextYearEps="1e999",
        predictNextYearPe="-Infinity",
        predictNextTwoYearEps=" 30.5 ",
        predictNextTwoYearPe=0.1234567890123,
        stockCode=600519,
    )
    inf_row2 = report("非有限二", count=12, predictThisYearEps=30, predictNextTwoYearEps=None, predictNextTwoYearPe=None)
    # Raw text so the JSON number `1e999` reaches Python's json.loads as `inf` and Rust as an
    # arbitrary-precision token (both strict JSON; no NaN/Infinity literals in the fixture).
    inf_row1_text = json.dumps(inf_row1, ensure_ascii=False).replace('"predictThisYearEps": 0', '"predictThisYearEps": 1e999')
    inf_row2_text = json.dumps(inf_row2, ensure_ascii=False)
    (FIXTURES / "research_inf_initial.json").write_text(
        '{"TotalPage": 1, "currentYear": 2026, "data": []}', encoding="utf-8"
    )
    (FIXTURES / "research_inf_page1.json").write_text(
        '{"TotalPage": 1, "currentYear": 2026, "data": [%s, %s]}' % (inf_row1_text, inf_row2_text),
        encoding="utf-8",
    )
    write_json("research_page2_null_initial.json", {"TotalPage": 2, "currentYear": 2026, "data": []})
    write_json(
        "research_page2_null_page1.json",
        {"TotalPage": 2, "currentYear": 2026, "data": [report("第一页", infoCode="INFO010")]},
    )
    write_json("research_page2_null_page2.json", {"TotalPage": 2, "currentYear": 2026, "data": None})
    write_json("research_missing_infocode_initial.json", {"TotalPage": 1, "currentYear": 2026, "data": []})
    missing_info = report("缺infoCode")
    del missing_info["infoCode"]
    write_json(
        "research_missing_infocode_page1.json",
        {"TotalPage": 1, "currentYear": 2026, "data": [missing_info]},
    )
    write_json("research_total_page_zero_initial.json", {"TotalPage": 0, "currentYear": 2026, "data": []})

    # Fund periodic report variants.
    write_json(
        "fund_short_row.json",
        {
            "Data": [
                ["510300", "2026年第二季度报告", "沪深300ETF", "", "", "2026-06-30", "", "RID001"],
                ["510300", "2026年第一季度报告", "沪深300ETF", "", "", "2026-03-31", ""],
            ]
        },
    )
    write_json("fund_data_null.json", {"Data": None})
    write_json(
        "fund_numeric_id.json",
        {"Data": [[510300, "2026年第二季度报告", "沪深300ETF", "", "", "2026-06-30", "", 123]]},
    )

    # GBK: invalid CP936 pairs (accepted by WHATWG GBK) + full-width quote code.
    valid_line = quote_line("510300", "nan", "20260918150000")
    for name, extra in (("quotes_gbk_80.gbk", b"\x80"), ("quotes_gbk_a140.gbk", b"\xa1\x40"), ("quotes_gbk_fefe.gbk", b"\xfe\xfe")):
        (FIXTURES / name).write_bytes(valid_line.encode("gbk") + extra + b"\n")
    fields = [""] * 88
    fields[1] = "沪深300ETF"
    fields[2] = "５１０３００"
    fields[3] = "1.0"
    fields[6] = "100.0"
    fields[30] = "20260918150000"
    fields[32] = "0.0"
    fw_line = 'v_sh５１０３００="%s";\n' % "~".join(fields)
    (FIXTURES / "quotes_fullwidth.gbk").write_bytes(fw_line.encode("gbk"))

    # --- REVIEW-2 fixtures ----------------------------------------------------------
    # Research page container shapes / index column / big ints / double_precision edges.
    item_idx = report("索引行", infoCode="INFO030")
    write_json("research_page_dict_lists_initial.json", {"TotalPage": 2, "currentYear": 2026, "data": []})
    write_json("research_page_dict_lists_page1.json", {"TotalPage": 2, "currentYear": 2026, "data": [report("第一页", infoCode="INFO031")]})
    write_json("research_page_dict_lists_page2.json", {"TotalPage": 2, "currentYear": 2026, "data": {"a": [1]}})
    write_json("research_page_list_x_initial.json", {"TotalPage": 2, "currentYear": 2026, "data": []})
    write_json("research_page_list_x_page1.json", {"TotalPage": 2, "currentYear": 2026, "data": [report("第一页", infoCode="INFO032")]})
    write_json("research_page_list_x_page2.json", {"TotalPage": 2, "currentYear": 2026, "data": ["x"]})
    write_json("research_page_empty_dict_initial.json", {"TotalPage": 2, "currentYear": 2026, "data": []})
    write_json("research_page_empty_dict_page1.json", {"TotalPage": 2, "currentYear": 2026, "data": [report("第一页", infoCode="INFO033")]})
    write_json("research_page_empty_dict_page2.json", {"TotalPage": 2, "currentYear": 2026, "data": {}})
    write_json("research_index_field_initial.json", {"TotalPage": 2, "currentYear": 2026, "data": []})
    write_json("research_index_field_page1.json", {"TotalPage": 2, "currentYear": 2026, "data": [report("普通行", infoCode="INFO034")]})
    write_json("research_index_field_page2.json", {"TotalPage": 2, "currentYear": 2026, "data": [dict(item_idx, index=5, title="索引行")]})
    write_json("research_bigint_initial.json", {"TotalPage": 1, "currentYear": 2026, "data": []})
    write_json(
        "research_bigint_page1.json",
        {
            "TotalPage": 1,
            "currentYear": 2026,
            "data": [
                report("大整数一", count=18446744073709551615),
                report("大整数二", count=18446744073709551616),
                report("大整数三", count=123456789012345678901234567890),
                report("大整数四", count=18446744073709551615, predictThisYearEps=1.5),
            ],
        },
    )
    write_json("research_precision_edges_initial.json", {"TotalPage": 1, "currentYear": 2026, "data": []})
    edge_values = [
        0.12345678905, 0.99999999995, 1.99999999995, 1.00000000005,
        1.2345678901234568e16, 1e-20, -0.0, 1e20, 5.5e-10, 1.5e-10,
        123456789.12345679, 1e-11, 9.876543210987654e16,
    ]
    write_json(
        "research_precision_edges_page1.json",
        {
            "TotalPage": 1,
            "currentYear": 2026,
            "data": [
                report("边界%d" % (i + 1), predictThisYearEps=value, count=value)
                for i, value in enumerate(edge_values)
            ],
        },
    )
    # News container shapes and numeric fields.
    write_json("fast_news_empty_object.json", {"data": {"fastNewsList": {}}})
    write_json(
        "fast_news_dict_lists.json",
        {"data": {"fastNewsList": {"title": ["t"], "summary": ["s"], "showTime": ["2026-09-16 08:00:00"], "code": ["c1"]}}},
    )
    (FIXTURES / "stock_news_numeric_title.txt").write_text(
        jsonp([{"date": "2026-09-16 10:00:00", "mediaName": "m", "code": "c1", "title": 123, "content": "c", "image": ""}]),
        encoding="utf-8",
    )
    (FIXTURES / "stock_news_numeric_code.txt").write_text(
        jsonp([{"date": "2026-09-16 10:00:00", "mediaName": "m", "code": 123, "title": "t", "content": "c", "image": ""}]),
        encoding="utf-8",
    )
    # Notice: columns string, ann_type non-string/missing, dict codes, codes+columns missing, hits.
    write_json("notice_columns_string_initial.json", {"data": {"total_hits": 200, "list": []}})
    write_json(
        "notice_columns_string_page1.json",
        {"data": {"total_hits": 200, "list": [notice_item("AN040", "2026-09-10 00:00:00", "字符串列", [code("600520", "A")], "abc")]}},
    )
    write_json(
        "notice_columns_string_page2.json",
        {"data": {"total_hits": 200, "list": [notice_item("AN045", "2026-09-09 00:00:00", "正常页", [code("600521", "B")], column())]}},
    )
    for label, codes in (
        ("ann_type_int", [code("600520", "A", 1), code("600521", "B")]),
        ("ann_type_missing", [{"stock_code": "600520", "short_name": "A"}, code("600521", "B")]),
        ("codes_dict", {"a": 1}),
    ):
        write_json("notice_%s_initial.json" % label, {"data": {"total_hits": 1, "list": []}})
        write_json(
            "notice_%s_page1.json" % label,
            {"data": {"total_hits": 1, "list": [notice_item("AN041", "2026-09-10 00:00:00", "代码形状", codes, column())]}},
        )
    write_json("notice_codes_cols_missing_initial.json", {"data": {"total_hits": 1, "list": []}})
    write_json(
        "notice_codes_cols_missing_page1.json",
        {"data": {"total_hits": 1, "list": [{"art_code": "AN042", "notice_date": "2026-09-10 00:00:00", "title": "缺"}]}},
    )
    write_json("notice_hits_fraction_initial.json", {"data": {"total_hits": 100.5, "list": []}})
    write_json(
        "notice_hits_fraction_page1.json",
        {"data": {"total_hits": 100.5, "list": [notice_item("AN043", "2026-09-10 00:00:00", "第一页", [code("600520", "A")], column())]}},
    )
    write_json(
        "notice_hits_fraction_page2.json",
        {"data": {"total_hits": 100.5, "list": [notice_item("AN044", "2026-09-09 00:00:00", "第二页", [code("600521", "B")], column())]}},
    )
    write_json("notice_hits_negative_initial.json", {"data": {"total_hits": -1, "list": []}})
    # Fund dict-of-lists and mixed date types.
    write_json(
        "fund_dict_lists.json",
        {
            "Data": {
                "基金代码": ["510300"],
                "公告标题": ["2026年第二季度报告"],
                "基金名称": ["沪深300ETF"],
                "x1": [""],
                "x2": [""],
                "公告日期": ["2026-06-30"],
                "x3": [""],
                "报告ID": ["RID001"],
            }
        },
    )
    write_json(
        "fund_mixed_dates.json",
        {"Data": [["510300", "a", "沪深300ETF", "", "", "2026-06-30", "", "RID001"], ["510300", "b", "沪深300ETF", "", "", 20260630, "", "RID002"]]},
    )
    # Tencent quote: full-width numeric fields + 13-digit timestamp.
    qf = [""] * 88
    qf[1] = "沪深300ETF"
    qf[2] = "510300"
    qf[3] = "１.５"
    qf[4] = "１.０"
    qf[5] = "１.０"
    qf[6] = "１００"
    qf[30] = "2026091815000"
    qf[32] = "０.５"
    (FIXTURES / "quotes_fullwidth_fields.gbk").write_bytes(
        ('v_sh510300="%s";\n' % "~".join(qf)).encode("gbk")
    )

    # --- REVIEW-3 P0 fixtures --------------------------------------------------------
    # Mixed kline: float OHLC + integer Volume -> numpy common dtype float64.
    write_json(
        "etf_history_mixed.json",
        {"data": {"klines": ["2024-01-02,1.0,1.1,1.2,0.9,100,1000,0,0,0,0"]}},
    )
    # Research numeric strings: non-ASCII Nd must coerce to NaN/null; ASCII tokens stay numeric.
    unicode_counts = ["１２", "١٢", "१२", "12", " 12 ", "1_0", "1e3", "１２.５", "١٢.٥"]
    write_json(
        "research_unicode_digits_initial.json",
        {"TotalPage": 1, "currentYear": 2026, "data": []},
    )
    write_json(
        "research_unicode_digits_page1.json",
        {
            "TotalPage": 1,
            "currentYear": 2026,
            "data": [
                report("Unicode%d" % (i + 1), count=value)
                for i, value in enumerate(unicode_counts)
            ],
        },
    )
    # ujson double_precision tie values (REVIEW-3 §2.2).
    tie_values = [
        86.18844394415,
        72.39060875415,
        0.29563323675,
        15.68062271455,
        1.23456789015,
        0.12345678915,
        0.12345678945,
        1.00000000005,
    ]
    write_json(
        "research_precision_ties_initial.json",
        {"TotalPage": 1, "currentYear": 2026, "data": []},
    )
    write_json(
        "research_precision_ties_page1.json",
        {
            "TotalPage": 1,
            "currentYear": 2026,
            "data": [
                report("Tie%d" % (i + 1), predictThisYearEps=value, count=value)
                for i, value in enumerate(tie_values)
            ],
        },
    )
    # --- REVIEW-4 fixtures -----------------------------------------------------------
    write_json(
        "fast_news_empty_dict_lists.json",
        {"data": {"fastNewsList": {"title": [], "summary": [], "showTime": [], "code": []}}},
    )
    research_keys = [
        "title", "stockName", "stockCode", "emRatingName", "orgSName", "count",
        "predictThisYearEps", "predictThisYearPe", "predictNextYearEps",
        "predictNextYearPe", "predictNextTwoYearEps", "predictNextTwoYearPe",
        "indvInduName", "publishDate", "infoCode",
    ]
    write_json(
        "research_empty_dict_lists_initial.json",
        {"TotalPage": 1, "currentYear": 2026, "data": []},
    )
    write_json(
        "research_empty_dict_lists_page1.json",
        {"TotalPage": 1, "currentYear": 2026, "data": {key: [] for key in research_keys}},
    )
    print("fixtures written:", sorted(p.name for p in FIXTURES.iterdir()))


if __name__ == "__main__":
    main()
