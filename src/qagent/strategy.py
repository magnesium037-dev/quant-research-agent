"""Shared deterministic momentum rules for research and current allocations."""
import math

STRATEGY_ID = "etf_momentum_60_2_weekly"
STRATEGY_VERSION = 1
UNIVERSE_VERSION = 1
LOOKBACK = 60
TOP_K = 2
REBALANCE = "weekly"
INVESTED_WEIGHT = .99


def validate_calendar(calendar):
    import pandas as pd
    if (not isinstance(calendar, pd.DatetimeIndex) or calendar.empty or calendar.hasnans or
            calendar.has_duplicates or not calendar.is_monotonic_increasing or
            calendar.tz is not None or not calendar.equals(calendar.normalize())):
        raise ValueError("Invalid trading calendar")
    return calendar


def weekly_schedule(calendar):
    """Pairs of last trading session of a week and next week's first session."""
    validate_calendar(calendar)
    return [(day, next_day) for day, next_day in zip(calendar[:-1], calendar[1:])
            if day.to_period("W-FRI") != next_day.to_period("W-FRI")]


def rank_momentum(momentum, top_k):
    """All ranks and weights, with code tie-breaking and unused slots in cash."""
    if type(top_k) is not int or top_k < 1:
        raise ValueError("top_k must be a positive integer")
    values = [(str(symbol), float(value)) for symbol, value in momentum.items()]
    if len({symbol for symbol, _ in values}) != len(values) or any(not math.isfinite(v) for _, v in values):
        raise ValueError("Momentum values must be finite with unique symbols")
    values.sort(key=lambda item: (-item[1], item[0]))
    weights = {symbol: 0.0 for symbol, _ in values}
    ranks = []
    for rank, (symbol, score) in enumerate(values, 1):
        weight = INVESTED_WEIGHT / top_k if rank <= top_k and score > 0 else 0.0
        weights[symbol] = weight
        ranks.append({"symbol": symbol, "rank": rank, "score": score,
                      "eligible": score > 0, "target_weight": weight})
    return weights, ranks


def rotation_targets(close, calendar, lookback, top_k, rebalance):
    """Targets indexed by execution day and sized solely at previous close."""
    import numpy as np
    import pandas as pd
    validate_calendar(calendar)
    if type(lookback) is not int or lookback < 1 or rebalance not in ("daily", "weekly"):
        raise ValueError("Invalid momentum schedule")
    momentum = close / close.shift(lookback) - 1
    targets = pd.DataFrame(np.nan, index=close.index, columns=close.columns)
    for i in range(lookback, len(close) - 1):
        day = close.index[i]
        next_day = calendar[calendar.get_loc(day) + 1]
        if next_day != close.index[i + 1]:
            raise ValueError("Price dates must follow the trading calendar")
        if rebalance == "weekly" and day.to_period("W-FRI") == next_day.to_period("W-FRI"):
            continue
        weights, _ = rank_momentum(momentum.iloc[i], top_k)
        targets.iloc[i + 1] = [weights[str(symbol)] for symbol in close.columns]
    return targets


def validate_frame(frame, expected, symbol):
    import numpy as np
    import pandas as pd
    if not isinstance(frame, pd.DataFrame) or not isinstance(frame.index, pd.DatetimeIndex):
        raise ValueError(f"{symbol}: invalid daily history")
    if (frame.index.hasnans or frame.index.has_duplicates or not frame.index.is_monotonic_increasing or
            frame.index.tz is not None):
        raise ValueError(f"{symbol}: invalid daily dates")
    if not frame.index.equals(expected):
        raise ValueError(f"{symbol}: missing or unexpected trading dates / insufficient warmup")
    columns = ["Open", "High", "Low", "Close", "Volume"]
    if not set(columns).issubset(frame):
        raise ValueError(f"{symbol}: missing OHLCV columns")
    frame = frame[columns].astype(float)
    if not np.isfinite(frame.to_numpy()).all() or (frame <= 0).any().any():
        raise ValueError(f"{symbol}: nonfinite, nonpositive price or zero volume")
    if ((frame.High < frame[["Open", "Close", "Low"]].max(axis=1)) |
            (frame.Low > frame[["Open", "Close", "High"]].min(axis=1))).any():
        raise ValueError(f"{symbol}: illegal OHLC")
    return frame
