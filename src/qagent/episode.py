"""Time-isolated research episodes with model-selected, simulated positions.

This module records decision summaries and verifiable inputs, never private
chain-of-thought. All arithmetic, execution and counterfactuals are deterministic.
"""

from contextlib import contextmanager
from copy import deepcopy
from datetime import date, datetime, time as daytime, timedelta, timezone
from decimal import Decimal, ROUND_DOWN
import json
import math
import os
from pathlib import Path
import re
import time
import uuid

from .data import get_calendar, get_history
from .paper import _decimal, _digest, _save
from .strategy import rank_momentum, validate_calendar, validate_frame


VERSION = 1
FEE = Decimal("0.0005")
UNIT = Decimal("0.000000000001")
MARKET_TZ = timezone(timedelta(hours=8))
COLUMNS = ("Open", "High", "Low", "Close", "Volume")
ACTIONS = ("buy", "increase", "reduce", "sell", "hold", "wait")
LIMITATIONS = [
    "Historical hfq prices are retrospectively adjusted research units, not a point-in-time price archive.",
    "Fractional research units; 5bp per fill; no minimum commission, lots, queue, market impact or dividend cash ledger.",
    "Targets use prior-close equity and next-session open; gaps can change realised weights and limit cash fills.",
    "Historical model training contamination is unknown; related decisions are not independent samples.",
    "Evidence availability reflects archived source timestamps, not proof the model had no prior knowledge.",
]


def _today():
    return datetime.now(MARKET_TZ).date()


def _folder(home, create=False):
    folder = (Path(home).expanduser().resolve() / "episodes")
    if create:
        folder.mkdir(parents=True, exist_ok=True)
    if folder.is_symlink() or folder.resolve().parent != Path(home).expanduser().resolve():
        raise ValueError("Invalid episode storage path")
    return folder


def _path(home, episode_id):
    if not isinstance(episode_id, str) or not re.fullmatch(r"[0-9a-f]{32}", episode_id):
        raise ValueError("Invalid episode ID")
    path = _folder(home) / (episode_id + ".json")
    if path.is_symlink() or path.resolve().parent != _folder(home):
        raise ValueError("Invalid episode storage path")
    return path


@contextmanager
def _locked(home, episode_id):
    path = _path(home, episode_id)
    lock_path = path.with_suffix(".lock")
    if lock_path.is_symlink():
        raise ValueError("Invalid episode storage path")
    with lock_path.open("a+b") as handle:
        if handle.seek(0, os.SEEK_END) == 0:
            handle.write(b"0")
            handle.flush()
        deadline = time.monotonic() + 5
        while True:
            try:
                handle.seek(0)
                if os.name == "nt":
                    import msvcrt
                    msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                else:
                    import fcntl
                    fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except OSError:
                if time.monotonic() >= deadline:
                    raise TimeoutError("Episode is busy") from None
                time.sleep(.02)
        try:
            yield path
        finally:
            handle.seek(0)
            if os.name == "nt":
                import msvcrt
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                import fcntl
                fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


def _load(path):
    try:
        if path.stat().st_size > 50_000_000:
            raise ValueError
        state = json.loads(path.read_text(encoding="utf-8"))
        if (state["version"] != VERSION or state["episode_id"] != path.stem
                or _digest(state["snapshot"]) != state["snapshot_id"]
                or type(state["cursor"]) is not int
                or not 0 <= state["cursor"] <= len(state["execution_dates"])
                or len(state["steps"]) != state["cursor"]
                or len(state["attempts"]) > 2500):
            raise ValueError
        return state
    except (OSError, ValueError, TypeError, KeyError):
        raise ValueError("Episode unavailable or invalid") from None


def _persist(path, state):
    # Refuse an oversized update before replacing the recoverable prior state.
    if len(json.dumps(state, ensure_ascii=False, allow_nan=False).encode("utf-8")) > 50_000_000:
        raise ValueError("Episode storage limit reached; state was not advanced")
    _save(path, state)


def _timestamp(value):
    if not isinstance(value, str) or len(value) > 80:
        raise ValueError("Evidence requires an available_at timestamp")
    try:
        if len(value) == 10:
            return datetime.combine(date.fromisoformat(value), daytime.max, MARKET_TZ)
        result = datetime.fromisoformat(value.replace("Z", "+00:00"))
        if result.tzinfo is None:
            raise ValueError
        return result
    except ValueError:
        raise ValueError("Evidence requires an ISO date or timezone-aware timestamp") from None


def _source_snapshot(sources):
    if sources is None:
        path = Path(__file__).parent / "knowledge" / "episode_pilot_sources.json"
        if not path.exists():
            raise ValueError("Episode evidence archive unavailable; explicitly pass sources=[] for synthetic tests")
        if path.stat().st_size > 2_000_000:
            raise ValueError("Evidence archive exceeds size limit")
        sources = json.loads(path.read_text(encoding="utf-8"))
    if isinstance(sources, dict):
        sources = sources.get("sources")
    if not isinstance(sources, list) or len(sources) > 500:
        raise ValueError("Evidence must be a bounded source list")
    result, seen = [], set()
    for raw in sources:
        if not isinstance(raw, dict):
            raise ValueError("Invalid evidence source")
        row = deepcopy(raw)
        source_id = row.get("source_id", row.get("id"))
        if (not isinstance(source_id, str) or not source_id.strip() or len(source_id) > 150
                or source_id in seen or not isinstance(row.get("title"), str)):
            raise ValueError("Evidence needs unique IDs and titles")
        _timestamp(row.get("available_at"))
        row["source_id"] = source_id
        if "content" not in row:
            facts = row.get("facts", [])
            if not isinstance(facts, list) or any(not isinstance(x, dict) for x in facts):
                raise ValueError("Invalid evidence facts")
            row["content"] = "\n".join(str(x.get("statement", "")) for x in facts)
        if not isinstance(row["content"], str) or len(row["content"]) > 50000:
            raise ValueError("Evidence content exceeds limit")
        seen.add(source_id)
        result.append(row)
    if len(json.dumps(result, ensure_ascii=False, allow_nan=False).encode("utf-8")) > 2_000_000:
        raise ValueError("Evidence archive exceeds size limit")
    return result


def _new_account(cash, symbols):
    return {"cash": str(cash), "positions": {s: "0" for s in symbols}, "fees": "0",
            "notional": "0", "peak_equity": str(cash), "max_drawdown": "0"}


def _opportunity(value):
    if value is None:
        return {"trigger": "在指定历史时点检查价格、量能与当时已公布事件是否形成值得研究的机会。",
                "hypothesis": "一致的事件与市场证据可能支持趋势延续；需比较入场、等待和退出条件后验证。",
                "research_question": "当时已知信息是否足以承担风险，哪些新证据会推翻这个判断？"}
    if not isinstance(value, dict):
        raise ValueError("Opportunity must be an object")
    if not any(isinstance(value.get(key), str) and value[key].strip() for key in ("event", "trigger", "observation")):
        raise ValueError("Opportunity requires an event, trigger or observation")
    if not any(isinstance(value.get(key), str) and value[key].strip() for key in ("hypothesis", "thesis")):
        raise ValueError("Opportunity requires a hypothesis or thesis")
    try:
        if len(json.dumps(value, ensure_ascii=False, allow_nan=False).encode("utf-8")) > 30000:
            raise ValueError
    except (TypeError, ValueError):
        raise ValueError("Opportunity must be bounded finite JSON") from None
    return deepcopy(value)


def create_episode(home, start, end, symbols=None, initial_cash=100000, *,
                   histories=None, calendar=None, history_source="tencent", sources=None, opportunity=None):
    """Snapshot 66 warmup sessions and historical execution dates, without revealing future bars."""
    import pandas as pd
    symbols = ["510300"] if symbols is None else symbols
    if (not isinstance(symbols, (list, tuple)) or not 1 <= len(symbols) <= 5
            or any(not isinstance(s, str) or not re.fullmatch(r"[15]\d{5}", s) for s in symbols)
            or len(set(symbols)) != len(symbols)):
        raise ValueError("Require 1..5 unique explicit ETF symbols")
    symbols = list(symbols)
    try:
        first, last = date.fromisoformat(start), date.fromisoformat(end)
        if first.isoformat() != start or last.isoformat() != end:
            raise ValueError
    except (TypeError, ValueError):
        raise ValueError("Dates must use YYYY-MM-DD") from None
    if first > last or last >= _today() or (last - first).days > 366 * 6:
        raise ValueError("Require ordered completed historical dates, at most six years; today is excluded")
    if history_source not in ("tencent", "akshare"):
        raise ValueError("history_source must be tencent or akshare")
    cash = _decimal(initial_cash)
    if not 0 < cash <= 1_000_000_000:
        raise ValueError("initial_cash must be positive and at most 1000000000")
    days = validate_calendar(get_calendar() if calendar is None else calendar)
    if days[0] > pd.Timestamp(first) or days[-1] <= pd.Timestamp(last):
        raise ValueError("Calendar must cover range, warmup, and next session")
    evaluation = days[(days >= pd.Timestamp(first)) & (days <= pd.Timestamp(last))]
    if evaluation.empty or len(evaluation) > 1250:
        raise ValueError("Require 1..1250 execution sessions")
    first_pos, final_pos = days.get_loc(evaluation[0]), days.get_loc(evaluation[-1])
    if first_pos < 66:
        raise ValueError("Insufficient 66-session warmup")
    expected = days[first_pos - 66:final_pos + 1]
    if histories is not None and (not isinstance(histories, dict) or set(histories) != set(symbols)):
        raise ValueError("Injected histories must exactly cover the explicit symbols")
    provider = get_history
    if history_source == "tencent":
        from .paper_data import get_tencent_history
        provider = get_tencent_history
    prices, metadata = {}, {}
    for symbol in symbols:
        try:
            frame = (histories[symbol] if histories is not None else
                     provider(symbol, expected[0].date().isoformat(), expected[-1].date().isoformat(), adjust="hfq"))
            if not isinstance(frame, pd.DataFrame) or not isinstance(frame.index, pd.DatetimeIndex):
                raise ValueError
            attrs = dict(frame.attrs)
            if attrs.get("adjust", "hfq" if histories is not None else None) != "hfq":
                raise ValueError
            frame = frame.loc[(frame.index >= expected[0]) & (frame.index <= expected[-1])]
            checked = validate_frame(frame, expected, symbol)
            prices[symbol] = checked.to_numpy().tolist()
            metadata[symbol] = {"source": str(attrs.get("source", "injected_synthetic"))[:200],
                                "adjust": "hfq", "fetched_at": str(attrs.get("fetched_at", ""))[:80]}
        except Exception:
            raise ValueError(f"{symbol}: episode hfq history unavailable, incomplete, or invalid; no episode created") from None
    synthetic = histories is not None and any(
        any(marker in meta["source"].lower() for marker in ("synthetic", "fixture")) for meta in metadata.values())
    snapshot = {"dates": [d.date().isoformat() for d in expected], "symbols": symbols,
                "prices": prices, "columns": list(COLUMNS), "metadata": metadata,
                "price_basis": "hfq", "sources": _source_snapshot(sources),
                "source": "injected_synthetic" if synthetic else history_source}
    episode_id = uuid.uuid4().hex
    state = {"version": VERSION, "episode_id": episode_id, "snapshot": snapshot,
             "snapshot_id": _digest(snapshot), "execution_dates": [d.date().isoformat() for d in evaluation],
             "cursor": 0, "initial_cash": str(cash), "account": _new_account(cash, symbols),
             "steps": [], "attempts": [], "sample_origin": "synthetic_test" if synthetic else "historical_reconstruction",
             "opportunity": _opportunity(opportunity), "opportunity_locked": opportunity is not None,
             "created_at": datetime.now(timezone.utc).isoformat()}
    _folder(home, create=True)
    with _locked(home, episode_id) as path:
        _persist(path, state)
    return _observe(state)


def _as_of(state):
    return (state["execution_dates"][state["cursor"] - 1] if state["cursor"] else
            state["snapshot"]["dates"][65])


def _bars(state, day):
    index = state["snapshot"]["dates"].index(day)
    return {s: {name: _decimal(value) for name, value in zip(COLUMNS, state["snapshot"]["prices"][s][index])}
            for s in state["snapshot"]["symbols"]}


def _account_view(state, account, day):
    bars = _bars(state, day)
    cash = _decimal(account["cash"])
    values = {s: _decimal(q) * bars[s]["Close"] for s, q in account["positions"].items()}
    equity = cash + sum(values.values(), Decimal(0))
    initial = _decimal(state["initial_cash"])
    return {"as_of": day, "cash": float(cash), "positions": {s: float(_decimal(q)) for s, q in account["positions"].items()},
            "equity": float(equity), "net_value": float(equity / initial), "total_return": float(equity / initial - 1),
            "pnl": float(equity - initial), "exposure": float(sum(values.values(), Decimal(0)) / equity),
            "actual_weights": {s: float(v / equity) for s, v in values.items()}, "fees": float(_decimal(account["fees"])),
            "max_drawdown": float(_decimal(account["max_drawdown"])),
            "turnover": float(_decimal(account["notional"]) / initial),
            "turnover_definition": "cumulative absolute traded notional / initial cash"}


def _available(state, as_of=None):
    cutoff = datetime.combine(date.fromisoformat(as_of or _as_of(state)), daytime(15), MARKET_TZ)
    return [deepcopy(s) for s in state["snapshot"]["sources"] if _timestamp(s["available_at"]) <= cutoff]


def _metrics(state, symbol, as_of=None):
    day = as_of or _as_of(state)
    index = state["snapshot"]["dates"].index(day)
    rows = state["snapshot"]["prices"][symbol][:index + 1]
    closes = [_decimal(r[3]) for r in rows]
    current = closes[-1]
    metrics = {"price": float(current)}
    for count in (1, 5, 20, 60):
        metrics[f"return_{count}d"] = float(current / closes[-count - 1] - 1)
    for count in (5, 20, 60):
        metrics[f"ma_{count}d"] = float(sum(closes[-count:]) / count)
    returns = [float(closes[i] / closes[i - 1] - 1) for i in range(len(closes) - 20, len(closes))]
    mean = sum(returns) / 20
    metrics["volatility_20d_annualized"] = math.sqrt(sum((r - mean) ** 2 for r in returns) / 19) * math.sqrt(252)
    peak, drawdown = closes[-20], Decimal(0)
    for close in closes[-20:]:
        peak = max(peak, close)
        drawdown = max(drawdown, 1 - close / peak)
    metrics["max_drawdown_20d"] = float(drawdown)
    previous_volume = sum((_decimal(r[4]) for r in rows[-21:-1]), Decimal(0)) / 20
    metrics["volume_ratio_vs_previous_20d"] = float(_decimal(rows[-1][4]) / previous_volume)
    metrics["distance_from_20d_high"] = float(current / max(_decimal(r[1]) for r in rows[-20:]) - 1)
    return metrics


def _metric_refs(state, symbol=None, as_of=None):
    day = as_of or _as_of(state)
    symbols = [symbol] if symbol else state["snapshot"]["symbols"]
    refs = [f"metric:{s}:{day}:{name}" for s in symbols for name in _metrics(state, s, day)]
    refs += [f"metric:portfolio:{day}:{name}" for name in ("equity", "exposure", "pnl", "fees", "max_drawdown", "turnover")]
    return refs


def _sample_origin(state):
    if state["sample_origin"] == "synthetic_test":
        return "synthetic_test"
    if state["steps"] and all(row["generation"].get("model_run") is True for row in state["steps"]):
        return "model_run"
    return "historical_reconstruction"


def _recent_step(row):
    # Do not recursively return old tool ledgers inside the next tool result.
    return {key: deepcopy(row[key]) for key in ("step_id", "as_of", "execution_date", "decision",
                                               "portfolio_before", "portfolio_after", "fills", "generation")}


def _position_anchors(state):
    """Keep the actual entry decision for each currently open position cycle.

    Derive anchors solely from executed, persisted steps. Neither model decision
    fields nor trusted setup metadata can supply or replace an entry anchor.
    Returning one concise row per declared symbol keeps the context bounded.
    """
    symbols = state["snapshot"]["symbols"]
    current_day = _as_of(state)
    anchors = {}
    for row in state["steps"]:
        if row["execution_date"] > current_day:
            continue
        for symbol in symbols:
            after = _decimal(row["portfolio_after"]["positions"][symbol])
            if after == 0:
                anchors.pop(symbol, None)
            elif (_decimal(row["portfolio_before"]["positions"][symbol]) == 0
                  and row["decision"]["action"] == "buy"
                  and row["decision"]["symbol"] == symbol
                  and any(fill["symbol"] == symbol and fill["side"] == "buy"
                          and _decimal(fill["quantity"]) > 0 for fill in row["fills"])):
                anchors[symbol] = _recent_step(row)
    return {symbol: anchors[symbol] for symbol in symbols
            if _decimal(state["account"]["positions"][symbol]) > 0 and symbol in anchors}


def _observe(state):
    day = _as_of(state)
    completed = state["cursor"] == len(state["execution_dates"])
    return {"episode_id": state["episode_id"], "status": "completed" if completed else "active", "as_of": day,
            "snapshot_id": state["snapshot_id"], "symbols": state["snapshot"]["symbols"],
            "sample_origin": _sample_origin(state), "price_basis": "hfq", "fee_bps": 5,
            "opportunity": deepcopy(state.get("opportunity", _opportunity(None))),
            "steps_completed": state["cursor"], "account": _account_view(state, state["account"], day),
            "metric_refs": [r for r in _metric_refs(state) if r.startswith("metric:portfolio:")],
            "last_decision": _recent_step(state["steps"][-1]) if state["steps"] else None,
            "last_steps": [_recent_step(row) for row in state["steps"][-3:]],
            "position_anchors": _position_anchors(state),
            "next_session_date": None if completed else state["execution_dates"][state["cursor"]],
            "lifecycle_open": any(_decimal(q) > 0 for q in state["account"]["positions"].values()),
            "limitations": LIMITATIONS}


def observe_episode(home, episode_id):
    return _observe(_load(_path(home, episode_id)))


def set_episode_opportunity(home, episode_id, opportunity):
    """Trusted setup entry point; freeze the initial research question before any decision."""
    checked = _opportunity(opportunity)
    with _locked(home, episode_id) as path:
        state = _load(path)
        if state["cursor"]:
            raise ValueError("Opportunity must be set before the first decision")
        if state.get("opportunity_locked") and state.get("opportunity") != checked:
            raise ValueError("Episode opportunity is immutable")
        state["opportunity"], state["opportunity_locked"] = checked, True
        _persist(path, state)
    return {"episode_id": episode_id, "opportunity": deepcopy(checked), "opportunity_hash": _digest(checked)}


def analyze_episode(home, episode_id, symbol, lookback=60):
    state = _load(_path(home, episode_id))
    if symbol not in state["snapshot"]["symbols"]:
        raise ValueError("Symbol is outside the explicit episode universe")
    if type(lookback) is not int or not 1 <= lookback <= 120:
        raise ValueError("lookback must be 1..120")
    day = _as_of(state)
    index = state["snapshot"]["dates"].index(day)
    start = max(0, index - lookback + 1)
    bars = [{"date": state["snapshot"]["dates"][i], **dict(zip(COLUMNS, state["snapshot"]["prices"][symbol][i]))}
            for i in range(start, index + 1)]
    return {"episode_id": episode_id, "as_of": day, "symbol": symbol, "price_basis": "hfq",
            "source": state["snapshot"]["metadata"][symbol], "metrics": _metrics(state, symbol),
            "metric_refs": _metric_refs(state, symbol), "bars": bars,
            "account": _account_view(state, state["account"], day), "limitations": LIMITATIONS}


def search_episode_evidence(home, episode_id, query="", limit=3):
    state = _load(_path(home, episode_id))
    if not isinstance(query, str) or len(query) > 500 or type(limit) is not int or not 1 <= limit <= 10:
        raise ValueError("Require bounded query and limit 1..10")
    visible = _available(state)
    tokens = query.casefold().split()
    if tokens:
        visible = [row for row in visible if any(t in json.dumps(row, ensure_ascii=False).casefold() for t in tokens)]
    visible.sort(key=lambda r: (_timestamp(r["available_at"]), r["source_id"]), reverse=True)
    return {"episode_id": episode_id, "as_of": _as_of(state), "query": query, "sources": visible[:limit], "items": visible[:limit],
            "source_ids": [r["source_id"] for r in visible[:limit]],
            "scope": "frozen evidence archive available by this market close; not a live web search"}


def _validate_decision(state, decision):
    if not isinstance(decision, dict):
        raise ValueError("Decision must be an object")
    try:
        if len(json.dumps(decision, ensure_ascii=False, allow_nan=False).encode("utf-8")) > 30000:
            raise ValueError
    except (TypeError, ValueError):
        raise ValueError("Decision must be finite JSON within 30000 bytes") from None
    result = deepcopy(decision)
    action, symbol = result.get("action"), result.get("symbol")
    if action not in ACTIONS:
        raise ValueError("Unsupported episode action")
    if symbol is not None and symbol not in state["snapshot"]["symbols"]:
        raise ValueError("Symbol is outside the explicit episode universe")
    if not isinstance(result.get("reasoning_summary"), str) or not 1 <= len(result["reasoning_summary"].strip()) <= 3000:
        raise ValueError("A bounded decision rationale is required")
    if not isinstance(result.get("hypothesis"), str) or len(result["hypothesis"]) > 1000:
        raise ValueError("A bounded hypothesis is required")
    alternatives = result.get("alternatives")
    if (not isinstance(alternatives, list) or not 3 <= len(alternatives) <= 6
            or any(not isinstance(row, dict) or row.get("action") not in ACTIONS
                   or not isinstance(row.get("reason"), str) or not 1 <= len(row["reason"]) <= 1500 for row in alternatives)):
        raise ValueError("Require 3..6 alternatives with actions and reasons")
    for name in ("risk_plan", "management"):
        if not isinstance(result.get(name), dict):
            raise ValueError(f"{name} must be an object")
    if "max_loss_pct" in result["risk_plan"] and not 0 <= _decimal(result["risk_plan"]["max_loss_pct"]) <= 100:
        raise ValueError("max_loss_pct must be a percentage in 0..100")
    uncertainties = result.get("uncertainties")
    if (not isinstance(uncertainties, list) or len(uncertainties) > 20
            or any(not isinstance(v, str) or len(v) > 1000 for v in uncertainties)):
        raise ValueError("uncertainties must be a bounded string list")
    for key, valid, maximum in (("evidence_ids", {s["source_id"] for s in _available(state)}, 10),
                                ("metric_refs", set(_metric_refs(state)), 20)):
        values = result.get(key)
        if (not isinstance(values, list) or len(values) > maximum or any(not isinstance(v, str) or v not in valid for v in values)
                or len(set(values)) != len(values)):
            raise ValueError(f"{key} must reference currently available inputs")
    if action in ("hold", "wait"):
        if result.get("target_weight") is not None:
            raise ValueError("hold/wait must use target_weight=null")
        return result
    if symbol is None:
        raise ValueError("A trade requires a symbol")
    weight = _decimal(result.get("target_weight"))
    if not 0 <= weight <= Decimal("0.6"):
        raise ValueError("target_weight must be in 0..0.6")
    quantity = _decimal(state["account"]["positions"][symbol])
    prices = _bars(state, _as_of(state))
    equity = _decimal(state["account"]["cash"]) + sum(
        (_decimal(q) * prices[s]["Close"] for s, q in state["account"]["positions"].items()), Decimal(0))
    actual = quantity * prices[symbol]["Close"] / equity
    if action == "buy" and (quantity > 0 or weight <= 0):
        raise ValueError("buy requires no position and a positive target")
    if action == "increase" and (quantity <= 0 or weight <= actual):
        raise ValueError("increase requires a position and a higher target weight")
    if action == "reduce" and (quantity <= 0 or weight >= actual):
        raise ValueError("reduce requires a position and a lower target weight")
    if action == "sell" and (quantity <= 0 or weight != 0):
        raise ValueError("sell requires a position and target_weight=0")
    result["target_weight"] = float(weight)
    return result


def _execute(account, previous, opening, targets):
    """Only selected symbols get new targets; all other quantities remain fixed."""
    cash = _decimal(account["cash"])
    positions = {s: _decimal(q) for s, q in account["positions"].items()}
    equity = cash + sum((positions[s] * previous[s]["Close"] for s in positions), Decimal(0))
    desired = dict(positions)
    for symbol, weight in targets.items():
        desired[symbol] = (_decimal(weight) * equity / previous[symbol]["Close"]).quantize(UNIT, rounding=ROUND_DOWN)
    fills, fees, notional = [], Decimal(0), Decimal(0)
    for side in ("sell", "buy"):
        for symbol in positions:
            delta = desired[symbol] - positions[symbol]
            if (side == "sell" and delta >= 0) or (side == "buy" and delta <= 0):
                continue
            price = opening[symbol]["Open"]
            quantity = (-delta if side == "sell" else min(delta, cash / price / (1 + FEE))).quantize(UNIT, rounding=ROUND_DOWN)
            if quantity <= 0:
                continue
            amount, fee = quantity * price, quantity * price * FEE
            positions[symbol] += -quantity if side == "sell" else quantity
            cash += amount - fee if side == "sell" else -amount - fee
            fees += fee
            notional += amount
            fills.append({"symbol": symbol, "side": side, "quantity": float(quantity), "price": float(price),
                          "notional": float(amount), "fees": float(fee), "price_basis": "hfq"})
    if cash < 0 or any(q < 0 for q in positions.values()):
        raise ArithmeticError("Episode account constraint violated")
    account.update(cash=str(cash), positions={s: str(q) for s, q in positions.items()},
                   fees=str(_decimal(account["fees"]) + fees), notional=str(_decimal(account["notional"]) + notional))
    return {"fills": fills, "fees": float(fees), "target_quantities": {s: float(q) for s, q in desired.items()},
            "partial_or_unfilled": any(positions[s] != desired[s] for s in positions)}


def _mark(account, bars):
    equity = _decimal(account["cash"]) + sum((_decimal(q) * bars[s]["Close"] for s, q in account["positions"].items()), Decimal(0))
    peak = max(_decimal(account["peak_equity"]), equity)
    account["peak_equity"] = str(peak)
    account["max_drawdown"] = str(max(_decimal(account["max_drawdown"]), 1 - equity / peak))


def _audit_value(value):
    if value is None:
        return {}
    if not isinstance(value, dict):
        raise ValueError("Trusted audit context must be an object")
    try:
        if len(json.dumps(value, ensure_ascii=False, allow_nan=False).encode("utf-8")) > 1_000_000:
            raise ValueError
    except (TypeError, ValueError):
        raise ValueError("Trusted audit context exceeds JSON bounds") from None
    return deepcopy(value)


def _metric_values(state, day, portfolio):
    records = {}
    for symbol in state["snapshot"]["symbols"]:
        for name, value in _metrics(state, symbol, day).items():
            unit = "hfq_price_units" if name == "price" or name.startswith("ma_") else "ratio"
            records[f"metric:{symbol}:{day}:{name}"] = {"value": value, "as_of": day, "unit": unit}
    for name in ("equity", "exposure", "pnl", "fees", "max_drawdown", "turnover"):
        records[f"metric:portfolio:{day}:{name}"] = {
            "value": portfolio[name], "as_of": day,
            "unit": "research_cash" if name in ("equity", "pnl", "fees") else "ratio"}
    return records


def decide_episode(home, episode_id, decision, *, expected_as_of=None, audit_context=None):
    audit = _audit_value(audit_context)
    with _locked(home, episode_id) as path:
        state = _load(path)
        if len(state["attempts"]) >= 2500:
            raise ValueError("Episode attempt limit reached")
        if expected_as_of is not None and expected_as_of != _as_of(state):
            state["attempts"].append({"status": "rejected_stale", "expected_as_of": str(expected_as_of)[:80],
                                      "run_id": str(audit.get("run_id", ""))[:100]})
            _persist(path, state)
            raise ValueError("Stale episode observation; no action executed or later prices returned")
        if state["cursor"] >= len(state["execution_dates"]):
            raise ValueError("Episode is completed")
        chosen = _validate_decision(state, decision)
        day, execution = _as_of(state), state["execution_dates"][state["cursor"]]
        before = _account_view(state, state["account"], day)
        targets = {} if chosen["action"] in ("hold", "wait") else {chosen["symbol"]: chosen["target_weight"]}
        result = _execute(state["account"], _bars(state, day), _bars(state, execution), targets)
        _mark(state["account"], _bars(state, execution))
        after = _account_view(state, state["account"], execution)
        available = {s["source_id"]: s for s in _available(state, day)}
        metric_data = _metric_values(state, day, before)
        tool_log = audit.pop("tool_log", [])
        if not isinstance(tool_log, list):
            raise ValueError("tool_log must be a list")
        row = {"step_id": uuid.uuid4().hex, "as_of": day, "execution_date": execution, "advanced": True,
               "decision": chosen, "portfolio_before": before, "portfolio_after": after,
               "fills": result["fills"], "fees": result["fees"], "execution": result,
               "tools": deepcopy(tool_log), "evidence": [available[s] for s in chosen["evidence_ids"]],
               "metrics": metric_data, "metric_refs": chosen["metric_refs"], "generation": audit,
               "snapshot_id": state["snapshot_id"], "engine_version": VERSION,
               "audit_attached": bool(tool_log)}
        state["steps"].append(row)
        state["attempts"].append({"status": "executed", "step_id": row["step_id"], "as_of": day})
        state["cursor"] += 1
        _persist(path, state)
    return {**_observe(state), "step": deepcopy(row), "last_step": deepcopy(row), "advanced": True}


def attach_episode_audit(home, episode_id, step_id, tool_log):
    """Trusted entry point: bind actual tool events after an atomic financial step.

    Existing audit cannot be replaced; an identical retry is idempotent. Never
    expose this function as a model tool.
    """
    checked = _audit_value({"tool_log": tool_log})["tool_log"]
    if not isinstance(checked, list) or len(checked) > 100:
        raise ValueError("tool_log must be a bounded list")
    with _locked(home, episode_id) as path:
        state = _load(path)
        row = next((s for s in state["steps"] if s["step_id"] == step_id), None)
        if row is None:
            raise ValueError("Unknown episode step")
        if row["audit_attached"]:
            if row["tools"] != checked:
                raise ValueError("Episode tool audit is immutable")
        else:
            row["tools"], row["audit_attached"] = checked, True
            _persist(path, state)
    return {"episode_id": episode_id, "step_id": step_id, "audit_hash": _digest(checked), "tool_count": len(checked)}


def _baseline(state, kind):
    symbols = state["snapshot"]["symbols"]
    account = _new_account(_decimal(state["initial_cash"]), symbols)
    initial_index = state["snapshot"]["dates"].index(state["execution_dates"][0])
    records = []
    for step, day in enumerate(state["execution_dates"]):
        index = initial_index + step
        previous_day = state["snapshot"]["dates"][index - 1]
        targets = {}
        if kind == "buy_hold_50pct" and step == 0:
            targets = {symbols[0]: .5}
        elif kind == "delayed_3_sessions_50pct" and step == 3:
            targets = {symbols[0]: .5}
        elif kind == "fixed_momentum_60_2_weekly":
            # Like the original fixed rule, a new account waits for a scheduled
            # weekly execution; it does not backfill a trade at episode start.
            previous_week = date.fromisoformat(previous_day).isocalendar()[:2]
            current_week = date.fromisoformat(day).isocalendar()[:2]
            if previous_week != current_week:
                momentum = {s: float(_decimal(state["snapshot"]["prices"][s][index - 1][3]) /
                                      _decimal(state["snapshot"]["prices"][s][index - 61][3]) - 1) for s in symbols}
                targets, _ = rank_momentum(momentum, 2)
        fills = _execute(account, _bars(state, previous_day), _bars(state, day), targets)
        _mark(account, _bars(state, day))
        records.append({"date": day, "account": _account_view(state, account, day), "fills": fills["fills"]})
    final = _account_view(state, account, state["execution_dates"][-1])
    return {"id": kind, "metrics": final, "daily": records,
            "assumptions": {"fee_bps": 5, "quantity_basis": "previous_close_equity", "fill": "next_session_open",
                            "initial_weight": .5 if kind in ("buy_hold_50pct", "delayed_3_sessions_50pct") else None,
                            "symbol": symbols[0] if kind in ("buy_hold_50pct", "delayed_3_sessions_50pct") else None,
                            "slots": 2 if kind == "fixed_momentum_60_2_weekly" else None,
                            "slot_weight": .495 if kind == "fixed_momentum_60_2_weekly" else None,
                            "universe_scope": "declared episode symbols; this is not the original full ten-ETF universe",
                            "universe": symbols, "delay_sessions": 3 if kind == "delayed_3_sessions_50pct" else 0,
                            "no_automatic_liquidation": True}}


def _review(state):
    if state["cursor"] != len(state["execution_dates"]):
        raise ValueError("Result and counterfactual review requires a completed episode")
    final = _account_view(state, state["account"], _as_of(state))
    baselines = [_baseline(state, kind) for kind in ("cash", "buy_hold_50pct", "delayed_3_sessions_50pct", "fixed_momentum_60_2_weekly")]
    for row in baselines:
        row["excess_return_vs_episode"] = row["metrics"]["total_return"] - final["total_return"]
    return {"episode_id": state["episode_id"], "status": "completed", "summary": final,
            "lifecycle_open": any(_decimal(q) > 0 for q in state["account"]["positions"].values()),
            "counterfactuals": baselines, "counterfactual_design": "pre-registered deterministic comparisons; not causal estimates",
            "lifecycle_note": "Remaining positions are marked at the final close; no model exit is inferred or forced.",
            "limitations": LIMITATIONS}


def review_episode(home, episode_id):
    state = _load(_path(home, episode_id))
    result = _review(state)
    if "public_review" in state:
        result["public_review"] = deepcopy(state["public_review"])
    return result


def save_episode_review(home, episode_id, review, *, audit_context=None):
    """Save a public post-episode assessment without modifying computed results."""
    checked = _audit_value({"review": review, "generation": _audit_value(audit_context)})
    if not isinstance(review, dict):
        raise ValueError("Public episode review must be an object")
    with _locked(home, episode_id) as path:
        state = _load(path)
        if state["cursor"] != len(state["execution_dates"]):
            raise ValueError("Public review requires a completed episode")
        if "public_review" in state and state["public_review"] != checked:
            raise ValueError("Saved public review is immutable")
        state["public_review"] = checked
        _persist(path, state)
    return {"episode_id": episode_id, "status": "saved", "review_hash": _digest(checked)}


def episode_trajectory(home, episode_id):
    state = _load(_path(home, episode_id))
    observation = _observe(state)
    completed = observation["status"] == "completed"
    return {"episode_id": episode_id, "sample_origin": _sample_origin(state), "snapshot_id": state["snapshot_id"],
            "opportunity": {**deepcopy(state.get("opportunity", _opportunity(None))),
                            "symbols": state["snapshot"]["symbols"], "initial_as_of": state["snapshot"]["dates"][65],
                            "price_basis": "hfq", "initial_cash": float(_decimal(state["initial_cash"]))},
            "steps": deepcopy(state["steps"]),
            "result": {"status": observation["status"], "account": observation["account"],
                       "lifecycle_open": observation["lifecycle_open"], "steps_completed": state["cursor"]},
            "review": deepcopy(state.get("public_review", {}).get("review")),
            "review_generation": deepcopy(state.get("public_review", {}).get("generation")),
            "program_result": _review(state) if completed else None, "limitations": LIMITATIONS}
