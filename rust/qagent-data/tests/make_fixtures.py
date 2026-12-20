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

    print("fixtures written:", sorted(p.name for p in FIXTURES.iterdir()))


if __name__ == "__main__":
    main()
