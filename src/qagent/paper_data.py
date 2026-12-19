"""Explicit hfq OHLCV adapter for the existing Tencent Finance endpoint."""

import json
from urllib.parse import quote
from urllib.request import Request, urlopen

from .data import KLINE_URL, QUOTE_TIMEOUT, _date, _now, _symbol


def _parse_history(payload, symbol, start, end):
    import pandas as pd
    import numpy as np

    market_symbol = ("sh" if symbol.startswith("5") else "sz") + symbol
    rows = payload.get("data", {}).get(market_symbol, {}).get("hfqday")
    if not isinstance(rows, list) or not rows or len(rows) > 640:
        raise ValueError("Tencent hfq OHLCV unavailable; no other price basis is accepted")
    if any(not isinstance(row, list) or len(row) != 6 for row in rows):
        raise ValueError("Invalid Tencent hfq daily row")
    frame = pd.DataFrame(rows, columns=["Date", "Open", "Close", "High", "Low", "Volume"])
    frame.index = pd.DatetimeIndex(pd.to_datetime(frame.pop("Date"), errors="raise"))
    frame = frame[["Open", "High", "Low", "Close", "Volume"]].apply(pd.to_numeric, errors="raise")
    if (frame.index.has_duplicates or frame.index.hasnans or frame.index.tz is not None
            or not (frame.index == frame.index.normalize()).all()
            or (frame.index < pd.Timestamp(start)).any() or (frame.index > pd.Timestamp(end)).any()
            or not np.isfinite(frame.to_numpy(dtype=float)).all() or (frame <= 0).any().any()
            or (frame.High < frame[["Open", "Close", "Low"]].max(axis=1)).any()
            or (frame.Low > frame[["Open", "Close", "High"]].min(axis=1)).any()):
        raise ValueError("Invalid Tencent hfq OHLCV or date range")
    frame = frame.sort_index()
    frame.attrs.update(source="Tencent Finance/web.ifzq.gtimg.cn/hfqday", fetched_at=_now().isoformat(),
                       adjust="hfq", symbol=symbol,
                       limitation="Retrospectively downloaded adjusted research prices, not a point-in-time archive")
    return frame


def get_tencent_history(symbol, start, end, adjust="hfq"):
    """One bounded request, with explicit hfq selection and no fallback/retry."""
    _symbol(symbol)
    start, end = _date(start), _date(end)
    if start > end or adjust != "hfq":
        raise ValueError("Require start <= end and hfq research prices")
    market_symbol = ("sh" if symbol.startswith("5") else "sz") + symbol
    param = quote(f"{market_symbol},day,{start},{end},640,hfq", safe=",")
    request = Request(KLINE_URL + param, headers={"User-Agent": "qagent/0.1", "Referer": "https://gu.qq.com/"})
    try:
        with urlopen(request, timeout=QUOTE_TIMEOUT) as response:
            raw = response.read(2_000_001)
        if len(raw) > 2_000_000:
            raise ValueError("Tencent history response exceeds the size limit")
        return _parse_history(json.loads(raw.decode("utf-8")), symbol, start, end)
    except Exception as exc:
        if isinstance(exc, ValueError):
            raise ValueError("Tencent hfq history unavailable or invalid") from None
        raise ValueError(f"Tencent hfq history failed ({type(exc).__name__})") from None
