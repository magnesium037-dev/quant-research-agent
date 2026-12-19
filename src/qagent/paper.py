"""Deterministic historical paper sessions; future bars stay inside the snapshot.

The caller chooses only execute/hold.  Sizing, shared cash, fees and fills are
computed here, using the same fixed universe and weekly rule as allocation.
Public decision summaries are audit data, never private model reasoning.
"""
from contextlib import contextmanager
from copy import deepcopy
from datetime import date, datetime, timedelta, timezone
from decimal import Decimal, InvalidOperation, ROUND_DOWN, localcontext
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile
import time
import uuid

from .data import ETF_UNIVERSE, get_calendar, get_history
from .strategy import (LOOKBACK, TOP_K, STRATEGY_ID, STRATEGY_VERSION,
                       UNIVERSE_VERSION, rank_momentum, validate_calendar,
                       validate_frame, weekly_schedule)

STATE_VERSION = 1
FEE_BPS = 5
MAX_SESSIONS = 1250
MAX_ATTEMPTS = 2500
MAX_SUMMARY = 600
MAX_TRACE_LIMIT = 2000
SYMBOLS = tuple(sorted(ETF_UNIVERSE))
PRICE_COLUMNS = ("Open", "High", "Low", "Close", "Volume")
MARKET_TZ = timezone(timedelta(hours=8))
FEE = Decimal("0.0005")
UNIT = Decimal("0.000000000001")
LIMITATIONS = [
    "后复权小数研究单位；同一开盘价先卖后买，固定单边5bp费用。",
    "未模拟整手、最低佣金、分红到账、涨跌停排队、流动性和市场冲击。",
    "固定ETF池及后复权数据有选择与修订偏差；当前下载重构的后复权序列不是历史点时价格数据库。",
    "历史观察不含实时新闻或报价。",
    "连续步骤相互相关，不是独立试验；公开决策摘要不代表模型私有推理。",
]


def _today():
    return datetime.now(MARKET_TZ).date()


def _encoded(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True,
                      separators=(",", ":"), allow_nan=False).encode("utf-8")


def _digest(value):
    return hashlib.sha256(_encoded(value)).hexdigest()


def _decimal(value):
    if isinstance(value, bool):
        raise ValueError("Expected a finite number")
    try:
        result = Decimal(str(value))
    except (ValueError, InvalidOperation):
        raise ValueError("Expected a finite number") from None
    if not result.is_finite():
        raise ValueError("Expected a finite number")
    return result


def _folder(home, create=False):
    base = Path(home).expanduser().resolve()
    folder = base / "paper"
    if folder.resolve().parent != base:
        raise ValueError("Invalid paper storage path")
    if create:
        folder.mkdir(parents=True, exist_ok=True)
    return folder


def _path(home, session_id):
    if not isinstance(session_id, str) or not re.fullmatch(r"[0-9a-f]{32}", session_id):
        raise ValueError("Invalid paper session ID")
    folder = _folder(home)
    path = folder / (session_id + ".json")
    if path.resolve().parent != folder:
        raise ValueError("Invalid paper storage path")
    return path


@contextmanager
def _locked(home, session_id):
    """A bounded OS lock also protects two local processes sharing a session."""
    path = _path(home, session_id)
    lock_path = path.with_suffix(".lock")
    if lock_path.resolve().parent != path.parent:
        raise ValueError("Invalid paper storage path")
    with lock_path.open("a+b") as handle:
        if handle.seek(0, os.SEEK_END) == 0:
            handle.write(b"0")
            handle.flush()
        deadline = time.monotonic() + 5
        acquired = False
        while not acquired:
            try:
                handle.seek(0)
                if os.name == "nt":
                    import msvcrt
                    msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                else:
                    import fcntl
                    fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
                acquired = True
            except OSError:
                if time.monotonic() >= deadline:
                    raise TimeoutError("Paper session is busy") from None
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


def _save(path, state):
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="wb", dir=path.parent,
                                         prefix="." + path.stem + "-", suffix=".tmp", delete=False) as handle:
            temporary = Path(handle.name)
            handle.write(_encoded(state))
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary, path)
    finally:
        if temporary is not None and temporary.exists():
            temporary.unlink()


def _load(path):
    try:
        if path.stat().st_size > 50_000_000:
            raise ValueError
        state = json.loads(path.read_text(encoding="utf-8"))
        if (state["version"] != STATE_VERSION or state["session_id"] != path.stem or
                _digest(state["snapshot"]) != state["snapshot_id"] or
                type(state["cursor"]) is not int or not 0 <= state["cursor"] <= len(state["evaluation_dates"]) or
                len(state["trajectory"]) > MAX_ATTEMPTS):
            raise ValueError
        return state
    except (OSError, ValueError, TypeError, KeyError, json.JSONDecodeError):
        # Never echo malformed stored data, which may contain future prices.
        raise ValueError("Paper session unavailable or invalid") from None


def _new_account(cash):
    return {"cash": str(cash), "positions": {s: "0" for s in SYMBOLS},
            "fees": "0", "notional": "0", "peak_equity": str(cash), "max_drawdown": "0"}


def create_session(home, start, end, initial_cash=100000, *, histories=None, calendar=None,
                   history_source="akshare"):
    """Capture complete fixed-universe hfq history; reveal only the prior close.

    Injected histories are mappings of all ten symbols to daily DataFrames. They
    may include surrounding dates, but every required warmup/session must exist.
    Production provider failures are intentionally reduced to a safe error: a
    provider exception must not accidentally reveal a later historical price.
    """
    import pandas as pd
    try:
        if not isinstance(start, str) or not isinstance(end, str):
            raise ValueError("Dates must use YYYY-MM-DD")
        if history_source not in ("akshare", "tencent"):
            raise ValueError("history_source must be akshare or tencent")
        first, requested_last = date.fromisoformat(start), date.fromisoformat(end)
        if first.isoformat() != start or requested_last.isoformat() != end:
            raise ValueError("Dates must use YYYY-MM-DD")
        if first > requested_last or (requested_last - first).days > 366 * 6:
            raise ValueError("Paper date range must be ordered and at most six years")
        last = min(requested_last, _today() - timedelta(days=1))
        if last < first:
            raise ValueError("Paper sessions require completed historical days; today is excluded")
        cash = _decimal(initial_cash)
        if not 0 < cash <= 1_000_000_000:
            raise ValueError("initial_cash must be positive and at most 1000000000")
        days = validate_calendar(get_calendar() if calendar is None else calendar)
        if days[0] > pd.Timestamp(first) or days[-1] <= pd.Timestamp(last):
            raise ValueError("Trading calendar must cover the requested range and its next session")
        evaluation = days[(days >= pd.Timestamp(first)) & (days <= pd.Timestamp(last))]
        if evaluation.empty or len(evaluation) > MAX_SESSIONS:
            raise ValueError("Paper date range must contain 1..1250 trading sessions")
        first_pos = days.get_loc(evaluation[0])
        prior_schedule = [(s, e) for s, e in weekly_schedule(days) if e <= evaluation[0]]
        if first_pos < 1 or not prior_schedule:
            raise ValueError("Insufficient weekly signal warmup")
        warmup_pos = days.get_loc(prior_schedule[-1][0]) - LOOKBACK
        if warmup_pos < 0:
            raise ValueError("Insufficient 60-session weekly signal warmup")
        final_pos = days.get_loc(evaluation[-1])
        expected = days[warmup_pos:final_pos + 1]
        if histories is not None and (not isinstance(histories, dict) or set(histories) != set(SYMBOLS)):
            raise ValueError("Injected histories must cover the fixed ten ETF universe")
    except (TypeError, OverflowError):
        raise ValueError("Invalid paper session parameters") from None
    provider = get_history
    if histories is None and history_source == "tencent":
        from .paper_data import get_tencent_history
        provider = get_tencent_history
    source = ("AKShare/fund_etf_hist_em" if history_source == "akshare"
              else "Tencent Finance/fqkline/hfqday")
    frames, metadata = {}, {}
    for symbol in SYMBOLS:
        try:
            if histories is None:
                frame = provider(symbol, expected[0].date().isoformat(),
                                 expected[-1].date().isoformat(), adjust="hfq")
            else:
                frame = histories[symbol]
                if not isinstance(frame, pd.DataFrame) or not isinstance(frame.index, pd.DatetimeIndex):
                    raise ValueError
                frame = frame.loc[(frame.index >= expected[0]) & (frame.index <= expected[-1])]
            if frame.attrs.get("adjust", "hfq") != "hfq":
                raise ValueError
            checked = validate_frame(frame, expected, symbol)
            metadata[symbol] = {"source": str(frame.attrs.get("source", "injected_synthetic" if histories is not None
                                                                    else source))[:200],
                                "adjust": "hfq"}
            frames[symbol] = checked.to_numpy().tolist()
        except Exception:
            raise ValueError(f"{symbol}: paper history unavailable, incomplete, or invalid; no session created") from None
    snapshot = {"strategy_id": STRATEGY_ID, "strategy_version": STRATEGY_VERSION,
                "universe_version": UNIVERSE_VERSION, "price_basis": "hfq",
                "source": "injected historical fixture" if histories is not None
                          else source + " + AKShare/tool_trade_date_hist_sina",
                "metadata": metadata, "dates": [d.date().isoformat() for d in expected],
                "calendar": [d.date().isoformat() for d in days[warmup_pos:final_pos + 2]],
                "columns": list(PRICE_COLUMNS), "prices": frames}
    session_id = uuid.uuid4().hex
    state = {"version": STATE_VERSION, "session_id": session_id, "snapshot": snapshot,
             "snapshot_id": _digest(snapshot), "initial_cash": str(cash),
             "evaluation_dates": [d.date().isoformat() for d in evaluation], "cursor": 0,
             "account": _new_account(cash), "benchmark": _new_account(cash), "trajectory": []}
    _folder(home, create=True)
    path = _path(home, session_id)
    with _locked(home, session_id):
        _save(path, state)
    return _public(state)


def _bars(state, day):
    i = state["snapshot"]["dates"].index(day)
    return {s: {col: _decimal(value) for col, value in zip(PRICE_COLUMNS, state["snapshot"]["prices"][s][i])}
            for s in SYMBOLS}


def _as_of(state):
    dates = state["evaluation_dates"]
    if state["cursor"]:
        return dates[state["cursor"] - 1]
    idx = state["snapshot"]["dates"].index(dates[0])
    return state["snapshot"]["dates"][idx - 1]


def _target(state, observed, execution):
    import pandas as pd
    snapshot = state["snapshot"]
    schedule = weekly_schedule(pd.DatetimeIndex(snapshot["calendar"]))
    available = [(s.date().isoformat(), e.date().isoformat()) for s, e in schedule
                 if s.date().isoformat() <= observed and e.date().isoformat() <= (execution or observed)]
    if not available:
        raise ValueError("Paper session has no observable weekly signal")
    signal, scheduled = available[-1]
    idx = snapshot["dates"].index(signal)
    momentum = {s: float(_decimal(snapshot["prices"][s][idx][3]) /
                         _decimal(snapshot["prices"][s][idx - LOOKBACK][3]) - 1) for s in SYMBOLS}
    weights, ranks = rank_momentum(momentum, TOP_K)
    return {"action": "rebalance" if execution == scheduled else "wait", "signal_date": signal,
            "execution_date": scheduled, "target_weights": weights,
            "cash_weight": float(Decimal(1) - sum((_decimal(w) for w in weights.values()), Decimal(0))),
            "rankings": ranks}


def _account_view(state, account, day):
    bars = _bars(state, day)
    cash = _decimal(account["cash"])
    values = {s: _decimal(account["positions"][s]) * bars[s]["Close"] for s in SYMBOLS}
    equity = cash + sum(values.values(), Decimal(0))
    initial = _decimal(state["initial_cash"])
    return {"as_of": day, "cash": float(cash), "positions": {s: float(_decimal(account["positions"][s])) for s in SYMBOLS},
            "equity": float(equity), "net_value": float(equity / initial),
            "total_return": float(equity / initial - 1), "fees": float(_decimal(account["fees"])),
            "max_drawdown": float(_decimal(account["max_drawdown"])),
            "turnover": float(_decimal(account["notional"]) / initial),
            "turnover_definition": "cumulative absolute traded notional / initial cash",
            "actual_weights": {s: float(v / equity) if equity else 0.0 for s, v in values.items()}}


def _observation(state):
    observed = _as_of(state)
    execution = (state["evaluation_dates"][state["cursor"]]
                 if state["cursor"] < len(state["evaluation_dates"]) else None)
    snapshot = state["snapshot"]
    idx = snapshot["dates"].index(observed)
    rows = []
    for i in range(max(0, idx - 4), idx + 1):
        rows.append({"date": snapshot["dates"][i], "bars": {
            s: dict(zip(PRICE_COLUMNS, snapshot["prices"][s][i])) for s in SYMBOLS}})
    return {"as_of": observed, "next_session_date": execution,
            "price_basis": "hfq", "bars": rows,
            "program_target": _target(state, observed, execution)}


def _public(state):
    observed = _as_of(state)
    return {"version": STATE_VERSION, "session_id": state["session_id"],
            "status": "completed" if state["cursor"] == len(state["evaluation_dates"]) else "active",
            "snapshot_id": state["snapshot_id"], "source": state["snapshot"]["source"],
            "strategy_id": STRATEGY_ID, "strategy_version": STRATEGY_VERSION,
            "universe_version": UNIVERSE_VERSION, "fee_bps": FEE_BPS,
            "initial_cash": float(_decimal(state["initial_cash"])),
            "start": state["evaluation_dates"][0],
            "training_cutoff": state["evaluation_dates"][0],
            "completed_steps": state["cursor"], "planned_steps": len(state["evaluation_dates"]),
            "attempt_count": len(state["trajectory"]), "observation": _observation(state),
            "account": _account_view(state, state["account"], observed),
            "benchmark": _account_view(state, state["benchmark"], observed),
            "benchmark_definition": "equal-weight buy-and-hold from first execution, same fees and prior-close sizing",
            "cash_benchmark_net_value": 1.0,
            "last_step": deepcopy(state["trajectory"][-1]) if state["trajectory"] else None,
            "limitations": list(LIMITATIONS)}


def status_session(home, session_id):
    """Read only information already observed by this session."""
    return _public(_load(_path(home, session_id)))


def list_sessions(home):
    folder = _folder(home)
    if not folder.exists():
        return []
    result = []
    for path in sorted(folder.glob("*.json")):
        if not re.fullmatch(r"[0-9a-f]{32}", path.stem) or path.is_symlink():
            continue
        try:
            state = _load(path)
            result.append({"session_id": state["session_id"], "status": "completed" if
                           state["cursor"] == len(state["evaluation_dates"]) else "active",
                           "as_of": _as_of(state), "completed_steps": state["cursor"],
                           "planned_steps": len(state["evaluation_dates"]), "snapshot_id": state["snapshot_id"]})
        except ValueError:
            continue
    return result[-100:]


def get_trajectory(home, session_id, limit=20):
    """Return bounded, already-revealed audit rows, including holds and failures."""
    if type(limit) is not int or not 1 <= limit <= MAX_TRACE_LIMIT:
        raise ValueError("trajectory limit must be 1..2000")
    state = _load(_path(home, session_id))
    return {"session_id": session_id, "as_of": _as_of(state),
            "total_attempts": len(state["trajectory"]), "items": deepcopy(state["trajectory"][-limit:])}


def _execute(account, previous, opening, weights):
    """Size all targets at one previous-close equity, then sell before buying."""
    cash = _decimal(account["cash"])
    positions = {s: _decimal(account["positions"][s]) for s in SYMBOLS}
    equity = cash + sum((positions[s] * previous[s]["Close"] for s in SYMBOLS), Decimal(0))
    desired = {s: (_decimal(weights[s]) * equity / previous[s]["Close"]).quantize(UNIT, rounding=ROUND_DOWN)
               for s in SYMBOLS}
    orders, fees, notional = [], Decimal(0), Decimal(0)
    for side in ("sell", "buy"):
        for symbol in SYMBOLS:
            delta = desired[symbol] - positions[symbol]
            if (side == "sell" and delta >= 0) or (side == "buy" and delta <= 0):
                continue
            price = opening[symbol]["Open"]
            quantity = (-delta if side == "sell" else min(delta, cash / price / (1 + FEE))).quantize(UNIT, rounding=ROUND_DOWN)
            if quantity <= 0:
                continue
            amount = quantity * price
            cost = amount * FEE
            if side == "sell":
                positions[symbol] -= quantity
                cash += amount - cost
            else:
                positions[symbol] += quantity
                cash -= amount + cost
            fees += cost
            notional += amount
            orders.append({"symbol": symbol, "side": side, "quantity": float(quantity),
                           "price": float(price), "fees": float(cost)})
    if cash < 0 or any(q < 0 for q in positions.values()):
        raise ArithmeticError("Paper account constraint violated")
    account["cash"] = str(cash)
    account["positions"] = {s: str(q) for s, q in positions.items()}
    account["fees"] = str(_decimal(account["fees"]) + fees)
    account["notional"] = str(_decimal(account["notional"]) + notional)
    return {"orders": orders, "target_quantities": {s: float(q) for s, q in desired.items()},
            "partial_or_unfilled": any(positions[s] != desired[s] for s in SYMBOLS), "fees": float(fees)}


def _mark(account, bars):
    equity = _decimal(account["cash"]) + sum((_decimal(account["positions"][s]) * bars[s]["Close"]
                                                for s in SYMBOLS), Decimal(0))
    peak = max(_decimal(account["peak_equity"]), equity)
    account["peak_equity"] = str(peak)
    account["max_drawdown"] = str(max(_decimal(account["max_drawdown"]), 1 - equity / peak))


def step_session(home, session_id, action, decision_summary="", case_ids=None, *, audit_context=None,
                 expected_as_of=None):
    """Reveal one next open/close after execute/hold; never accept model orders.

    Rejected actions and completed-session calls are audited without moving the
    cursor.  On an execution failure the entire candidate account is discarded.
    """
    generation = {"entrypoint": "direct"}
    if expected_as_of is not None and (not isinstance(expected_as_of, str) or
                                       not re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", expected_as_of)):
        raise ValueError("Invalid trusted paper observation date")
    if audit_context is not None:
        allowed = {"run_id", "model", "protocol_id", "prompt_version"}
        if not isinstance(audit_context, dict) or set(audit_context) != allowed:
            raise ValueError("Invalid trusted paper audit context")
        for key in ("run_id", "model", "protocol_id"):
            value = audit_context[key]
            if not isinstance(value, str) or not 1 <= len(value) <= 200 or any(ord(c) < 32 for c in value):
                raise ValueError("Invalid trusted paper audit context")
        if type(audit_context["prompt_version"]) is not int or audit_context["prompt_version"] < 1:
            raise ValueError("Invalid trusted paper prompt version")
        generation = {"entrypoint": "agent", **audit_context}
    with _locked(home, session_id) as path:
        state = _load(path)
        if len(state["trajectory"]) >= MAX_ATTEMPTS:
            raise ValueError("Paper session audit attempt limit reached")
        if expected_as_of is not None and expected_as_of != _as_of(state):
            state["trajectory"].append({"attempt": len(state["trajectory"]) + 1,
                "step": state["cursor"] + 1, "as_of": expected_as_of,
                "action": "invalid", "outcome": "rejected_stale", "advanced": False,
                "decision_summary": "", "case_ids": [], "fills": [], "generation": generation,
                "error": "Paper session changed after observation; start a new research run"})
            _save(path, state)
            # Do not return the newer account or bars to the stale research run.
            raise ValueError("Paper session changed after observation; start a new research run")
        before = {"observation": _observation(state), "account": _account_view(state, state["account"], _as_of(state))}
        safe_summary = decision_summary if isinstance(decision_summary, str) and len(decision_summary) <= MAX_SUMMARY else ""
        valid_ids = (case_ids is None or isinstance(case_ids, list) and len(case_ids) <= 10 and
                     all(isinstance(x, str) and re.fullmatch(r"[A-Za-z0-9_-]{1,80}", x) for x in case_ids))
        row = {"attempt": len(state["trajectory"]) + 1, "step": state["cursor"] + 1,
               "as_of": _as_of(state), "action": action if action in ("execute", "hold") else "invalid",
               "decision_summary": safe_summary, "case_ids": list(case_ids or []) if valid_ids else [],
               "input": before, "generation": generation, "outcome": "rejected", "fills": [], "advanced": False}
        if action not in ("execute", "hold") or not isinstance(decision_summary, str) or len(decision_summary) > MAX_SUMMARY or not valid_ids:
            row["error"] = "Require execute/hold, a public summary of at most 600 characters, and at most 10 case IDs"
        elif state["cursor"] >= len(state["evaluation_dates"]):
            row.update(outcome="rejected_completed", error="Paper session is completed; no further step is available")
        else:
            candidate = deepcopy(state)
            try:
                with localcontext() as context:
                    context.prec = 40
                    execution = candidate["evaluation_dates"][candidate["cursor"]]
                    previous, opening = _bars(candidate, row["as_of"]), _bars(candidate, execution)
                    target = before["observation"]["program_target"]
                    result = {"orders": [], "target_quantities": None, "partial_or_unfilled": False, "fees": 0.0}
                    if action == "execute" and target["action"] == "rebalance":
                        result = _execute(candidate["account"], previous, opening, target["target_weights"])
                        row["outcome"] = "executed"
                    else:
                        row["outcome"] = "held" if action == "hold" else "no_rebalance"
                    if candidate["cursor"] == 0:
                        benchmark_weights = {s: Decimal(1) / len(SYMBOLS) for s in SYMBOLS}
                        _execute(candidate["benchmark"], previous, opening, benchmark_weights)
                    _mark(candidate["account"], opening)
                    _mark(candidate["benchmark"], opening)
                    candidate["cursor"] += 1
                    row.update(advanced=True, execution_date=execution, fills=result["orders"],
                               target_quantities=result["target_quantities"], fees=result["fees"],
                               partial_or_unfilled=result["partial_or_unfilled"],
                               revealed_bars={s: {col: float(v) for col, v in bar.items()} for s, bar in opening.items()},
                               output={"account": _account_view(candidate, candidate["account"], execution),
                                       "benchmark": _account_view(candidate, candidate["benchmark"], execution)})
                state = candidate
            except Exception:
                # An error cannot reveal the as-yet-unobserved opening value.
                row.update(outcome="failed", advanced=False, error="Paper execution failed; state did not advance", fills=[])
                for key in ("execution_date", "target_quantities", "fees", "partial_or_unfilled", "revealed_bars", "output"):
                    row.pop(key, None)
        state["trajectory"].append(row)
        _save(path, state)
        return _public(state)
