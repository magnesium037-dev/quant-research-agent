"""Deterministic, manual ETF plans. No broker connection or execution side effects."""
import hashlib
import json
import math
import re
from datetime import datetime, timedelta, timezone
from decimal import Decimal, ROUND_CEILING

MARKET_TZ = timezone(timedelta(hours=8))
LOT = 100  # Fixed pool, secondary-market ETF buys; actual sellability is user supplied.


def _now():
    return datetime.now(MARKET_TZ)


def _number(value, label, maximum=1e10):
    if type(value) not in (float, int) or not math.isfinite(value) or not 0 <= value <= maximum:
        raise ValueError(f"{label} 必须是有限的非负数，且不超过 {maximum:g}")
    return Decimal(str(value))


def validate_portfolio(value):
    """Accept only an explicit user snapshot, never inferred account information."""
    if not isinstance(value, dict) or set(value) - {"cash", "positions", "fee_bps", "min_fee", "as_of"}:
        raise ValueError("持仓字段仅支持 cash、positions、fee_bps、min_fee、as_of")
    cash = _number(value.get("cash"), "cash")
    positions = value.get("positions")
    if not isinstance(positions, list) or len(positions) > 20:
        raise ValueError("positions 须为最多 20 项的列表；空仓使用 []")
    result, seen = [], set()
    for row in positions:
        if not isinstance(row, dict) or set(row) != {"symbol", "quantity", "available_quantity"}:
            raise ValueError("每项持仓须含 symbol、quantity、available_quantity")
        symbol, qty, available = row["symbol"], row["quantity"], row["available_quantity"]
        if not isinstance(symbol, str) or not re.fullmatch(r"[0-9]{6}", symbol) or symbol in seen:
            raise ValueError("持仓代码须为不重复的六位代码")
        if type(qty) is not int or type(available) is not int or not 0 <= available <= qty <= 10**10:
            raise ValueError("持仓与可卖份额须为整数，且 0 <= 可卖 <= 持仓")
        seen.add(symbol)
        result.append(dict(row))
    stamp = value.get("as_of") or _now().isoformat()
    try:
        parsed = datetime.fromisoformat(stamp)
        if parsed.tzinfo is None:
            raise ValueError()
    except (TypeError, ValueError):
        raise ValueError("as_of 须为带时区的 ISO 时间") from None
    return {"cash": float(cash), "positions": sorted(result, key=lambda r: r["symbol"]),
            "fee_bps": float(_number(value.get("fee_bps", 5), "fee_bps", 1000)),
            "min_fee": float(_number(value.get("min_fee", 5), "min_fee", 10000)), "as_of": stamp}


def parse_portfolio(text):
    try:
        return validate_portfolio(json.loads(text))
    except json.JSONDecodeError:
        raise ValueError('请输入 JSON，例如 {"cash":10000,"positions":[]}') from None


def _fee(notional, rate, minimum):
    return max(notional * rate, minimum).quantize(Decimal("0.01"), rounding=ROUND_CEILING) if notional else Decimal(0)


def _prices(payload, symbols, now, recent=True):
    rows = {r["symbol"]: r for r in payload.get("data", []) if isinstance(r, dict) and "symbol" in r}
    prices, errors = {}, []
    for symbol in symbols:
        row = rows.get(symbol, {})
        try:
            price = _number(row.get("latest_price"), "price")
            stamp = datetime.fromisoformat(row.get("quote_time", ""))
            # Only current-day, recent quotes can support concrete share quantities.
            if price <= 0 or stamp.tzinfo is None or (recent and stamp.astimezone(MARKET_TZ).date() != now.date()):
                raise ValueError()
            age = (now - stamp).total_seconds()
            if age < -60 or (recent and age >= 300):
                raise ValueError()
            prices[symbol] = (price, stamp.isoformat())
        except (ValueError, TypeError):
            errors.append(f"{symbol} 缺少{'当日五分钟内的' if recent else '非未来且带来源时间的'}有效实价")
    return prices, errors


def _identity(plan):
    plan.pop("plan_id", None)
    plan["plan_id"] = hashlib.sha256(json.dumps(plan, ensure_ascii=False, sort_keys=True,
        separators=(",", ":"), allow_nan=False).encode()).hexdigest()
    return plan


def build_plan(allocation, portfolio=None, quotes=None, now=None):
    """Pure calculation: immutable inputs -> conditional manual plan, never fills."""
    now = (now or _now()).astimezone(MARKET_TZ)
    plan = {key: allocation.get(key) for key in ("strategy_id", "strategy_version", "universe_version",
        "price_basis", "signal_date", "execution_date", "next_execution_date", "snapshot_id", "source")}
    plan.update(generated_at=now.isoformat(), target_weights=allocation.get("target_weights", {}),
        cash_weight=allocation.get("cash_weight"), orders=[], rows=[], warnings=list(allocation.get("warnings", [])),
        execution_status="not_executed", reference_prices={}, portfolio=None)
    if allocation.get("status") != "success":
        plan.update(status="data_blocked", action="data_blocked", reason="固定池信号数据不完整，暂不能形成策略方案。")
        return _identity(plan)
    weights = allocation["target_weights"]
    if not weights or any(not re.fullmatch(r"[0-9]{6}", s) or
        type(w) not in (int, float) or not math.isfinite(w) or not 0 <= w <= 1 for s, w in weights.items()) or sum(weights.values()) > 1 + 1e-9:
        raise ValueError("非法目标权重")
    due = allocation.get("action") == "rebalance" and allocation.get("execution_date") == now.date().isoformat()
    plan.update(status="allocation_ready", action="rebalance" if due else "wait",
        reason="本次为策略调仓日。" if due else "未到策略调仓日，等待下次执行；不按盘中变化临时换仓。")
    if due and (now.hour, now.minute) >= (15, 0):
        plan.update(status="expired", action="wait", reason="本次执行交易日已收盘，原计划不再用于当日执行；等待下次调仓。")
        return _identity(plan)
    if portfolio is None:
        plan["warnings"].append("已有目标权重；计算份额差额需要 /portfolio 输入现金和持仓。")
        return _identity(plan)
    portfolio = validate_portfolio(portfolio)
    plan["portfolio"] = portfolio
    managed = {r["symbol"]: r for r in portfolio["positions"] if r["symbol"] in weights}
    plan["unmanaged_positions"] = [r for r in portfolio["positions"] if r["symbol"] not in weights]
    if plan["unmanaged_positions"]:
        plan["warnings"].append("池外持仓保持未管理，不计入本策略权益，不产生卖出建议。")
    stamp = datetime.fromisoformat(portfolio["as_of"]).astimezone(MARKET_TZ)
    if stamp.date() != now.date() or stamp > now + timedelta(seconds=60):
        plan.update(status="needs_input", reason="请更新当日现金、持仓及可卖份额；旧持仓仅供查看。")
        return _identity(plan)
    if not due:
        return _identity(plan)
    symbols = sorted({s for s, w in weights.items() if w > 0} | {s for s, r in managed.items() if r["quantity"]})
    prices, errors = _prices(quotes or {}, symbols, now)
    if errors:
        plan.update(status="quotes_blocked", action="data_blocked", reason="目标权重已算出，份额清单缺少有效实价。")
        plan["warnings"].extend(errors)
        return _identity(plan)
    rate, minimum = Decimal(str(portfolio["fee_bps"])) / 10000, Decimal(str(portfolio["min_fee"]))
    cash = Decimal(str(portfolio["cash"]))
    equity = cash + sum((prices[s][0] * r["quantity"] for s, r in managed.items() if r["quantity"]), Decimal(0))
    if equity <= 0:
        plan.update(status="needs_input", reason="本策略可用权益为零，请提供可用现金或受管持仓。")
        return _identity(plan)
    reserve = equity * Decimal(str(max(0, 1 - sum(weights.values()))))
    plan.update(equity=float(equity), cash_before=float(cash), fee_assumptions={"fee_bps": portfolio["fee_bps"],
        "min_fee": portfolio["min_fee"], "label": "估算参数，需按券商实际费用核对"})
    plan.update(quote_source=(quotes or {}).get("source"), quote_fetched_at=(quotes or {}).get("fetched_at"))
    current, desired, constraints = {}, {}, []
    for s in symbols:
        price, quote_time = prices[s]
        current[s] = managed.get(s, {}).get("quantity", 0)
        desired[s] = int(equity * Decimal(str(weights.get(s, 0))) / price / LOT) * LOT
        plan["reference_prices"][s] = {"price": float(price), "quote_time": quote_time}
    # Never use a sale as settled cash. These proceeds remain explicitly conditional.
    for s in symbols:
        difference = current[s] - desired[s]
        if difference <= 0:
            continue
        amount = min(difference, managed[s]["available_quantity"])
        if amount != current[s]:
            amount = amount // LOT * LOT
        if amount < difference:
            constraints.append(f"{s} 可卖量或交易单位限制，未能全部减至目标")
        if amount:
            value = prices[s][0] * amount
            fee = _fee(value, rate, minimum)
            if fee > value:
                constraints.append(f"{s} 卖出金额不足估算费用，未生成该项")
                continue
            cash += value - fee
            current[s] -= amount
            plan["orders"].append({"symbol": s, "side": "sell", "quantity": amount,
                "reference_price": float(prices[s][0]), "estimated_fee": float(fee), "depends_on_sales": []})
    plan["cash_after_conditional_sales"] = float(cash)
    sales = [o["symbol"] for o in plan["orders"] if o["side"] == "sell"]
    rank = {r["symbol"]: r.get("rank", 100) for r in allocation.get("data", [])}
    for s in sorted(symbols, key=lambda s: (rank.get(s, 100), s)):
        difference = max(0, desired[s] - current[s]) // LOT * LOT
        if not difference:
            continue
        budget = max(Decimal(0), cash - reserve)
        low, high = 0, difference // LOT
        while low < high:
            middle = (low + high + 1) // 2
            value = prices[s][0] * middle * LOT
            if value + _fee(value, rate, minimum) <= budget:
                low = middle
            else:
                high = middle - 1
        amount = low * LOT
        if amount < difference:
            constraints.append(f"{s} 费用、现金或现金保留比例限制，买入量低于理论目标")
        if amount:
            value, fee = prices[s][0] * amount, _fee(prices[s][0] * amount, rate, minimum)
            cash -= value + fee
            current[s] += amount
            plan["orders"].append({"symbol": s, "side": "buy", "quantity": amount,
                "reference_price": float(prices[s][0]), "estimated_fee": float(fee), "depends_on_sales": list(sales)})
    if cash < 0 or any(q < 0 for q in current.values()):
        raise ArithmeticError("计划违反现金或只做多约束")
    for s in symbols:
        original = managed.get(s, {}).get("quantity", 0)
        plan["rows"].append({"symbol": s, "current_quantity": original, "target_weight": weights.get(s, 0),
            "target_quantity": desired[s], "planned_quantity": current[s], "difference": current[s] - original,
            "reference_price": float(prices[s][0])})
    plan.update(status="plan_ready", action="rebalance" if plan["orders"] else "hold",
        reason="按清单先卖后买，卖出完成后更新持仓重算买入；数量为参考价格下估算。" if plan["orders"] else "当前份额无需或暂无法按交易单位调整，维持并核对限制项。",
        estimated_cash_after=float(cash), estimated_fees=sum(o["estimated_fee"] for o in plan["orders"]),
        valid_until=min([datetime.fromisoformat(stamp) + timedelta(minutes=5) for _, stamp in prices.values()] +
            [now + timedelta(minutes=5), now.replace(hour=15, minute=0, second=0, microsecond=0)]).isoformat())
    plan["warnings"].extend(constraints)
    plan["warnings"].append("价格或持仓变化后重算；清单未成交。历史回测为复权小数单位研究，未验证此份额清单的真实成交表现。")
    return _identity(plan)


def plan_rebalance(portfolio=None, allocation=None, now=None):
    from . import data
    allocation = allocation if allocation is not None else data.get_etf_allocation(now=now)
    now = (now or _now()).astimezone(MARKET_TZ)
    quotes = None
    if portfolio is not None and allocation.get("status") == "success" and allocation.get("action") == "rebalance":
        portfolio = validate_portfolio(portfolio)
        weights = allocation["target_weights"]
        symbols = sorted({s for s, w in weights.items() if w > 0} |
            {r["symbol"] for r in portfolio["positions"] if r["symbol"] in weights and r["quantity"]})
        if symbols:
            try:
                quotes = data.get_quotes(symbols)
            except (ValueError, TimeoutError) as exc:
                quotes = {"data": [], "warnings": [str(exc)]}
    plan = build_plan(allocation, portfolio, quotes, now)
    if "_snapshot" in allocation:
        plan["_snapshot"] = allocation["_snapshot"]
    return plan


def persist_plan(store, plan):
    """Persist full signal inputs once, keep only their hash in model/report payloads."""
    snapshot = plan.pop("_snapshot", None)
    if snapshot is not None:
        plan["snapshot_id"] = store.save_snapshot(snapshot)
    return _identity(plan)


def render_plan(plan):
    labels = {"rebalance": "按策略调仓", "wait": "等待下次调仓", "hold": "维持持仓", "data_blocked": "数据受阻"}
    text = f"## 建议：{labels.get(plan['action'], plan['action'])}\n\n{plan['reason']}\n\n"
    text += f"信号日：{plan.get('signal_date') or '未知'} · 本次执行日：{plan.get('execution_date') or '未知'} · 下次检查：{plan.get('next_execution_date') or '未知'}\n\n"
    text += f"状态：{plan['status']} · 策略：{plan.get('strategy_id')} v{plan.get('strategy_version')} · 未执行\n\n"
    if plan.get("target_weights"):
        text += "| 标的 | 目标比例 |\n| --- | ---: |\n"
        text += "".join(f"| {s} | {w:.1%} |\n" for s, w in plan["target_weights"].items() if w > 0)
        text += f"| 现金 | {plan['cash_weight']:.1%} |\n\n"
    if plan.get("rows"):
        text += "| 标的 | 当前份额 | 理论目标 | 计划后份额 | 调整份额 | 参考价 |\n| --- | ---: | ---: | ---: | ---: | ---: |\n"
        for r in plan["rows"]:
            text += f"| {r['symbol']} | {r['current_quantity']} | {r['target_quantity']} | {r['planned_quantity']} | {r['difference']:+d} | {r['reference_price']:.3f} |\n"
        text += "\n"
    for o in plan.get("orders", []):
        dependency = "；以卖出完成后的资金为条件，更新后重算" if o["depends_on_sales"] else ""
        text += f"- {'卖出' if o['side'] == 'sell' else '买入'} {o['symbol']}：{o['quantity']} 份，参考价 {o['reference_price']:.3f}，估算费用 {o['estimated_fee']:.2f} 元{dependency}。\n"
    if "estimated_cash_after" in plan:
        text += f"\n条件全部成立时预计余款：{plan['estimated_cash_after']:.2f} 元；合计估算费用：{plan['estimated_fees']:.2f} 元。\n"
        text += f"费用假设：单边 {plan['fee_assumptions']['fee_bps']:g}bp，每笔最低 {plan['fee_assumptions']['min_fee']:g} 元；请按券商费用核对。\n\n价格参考有效至：{plan['valid_until']}；持仓或价格变化即重算。\n"
        text += f"\n实价来源：{plan.get('quote_source') or '未提供'}；各参考时间保存在本次方案记录。\n"
    if plan.get("snapshot_id"):
        text += f"\n信号来源：{plan.get('source')}；快照：`{plan['snapshot_id']}`。\n"
    if plan.get("warnings"):
        text += "\n" + "\n".join("- " + w for w in plan["warnings"]) + "\n"
    return text


def review_plan(store, run_id, now=None):
    """Compare archived reference quotes with new quotes; do not infer any fills."""
    from . import data
    now = (now or _now()).astimezone(MARKET_TZ)
    run = store.get_run(run_id)
    result = run.get("result") or {}
    plans = result.get("action_plans", [])
    if not plans:
        raise ValueError("该运行没有已留档的行动方案")
    original = plans[-1]
    references = original.get("reference_prices", {})
    if not references:
        return {"status": "no_reference", "run_id": run_id, "data": [],
            "note": "原方案未生成实价份额清单，没有可比较的原始报价；不能事后补造。"}
    quotes = data.get_quotes(sorted(references))
    prices, errors = _prices(quotes, sorted(references), now, recent=False)
    rows = []
    for symbol, (price, stamp) in prices.items():
        old = references[symbol]
        if datetime.fromisoformat(stamp) <= datetime.fromisoformat(old["quote_time"]):
            errors.append(f"{symbol} 报价尚未晚于原方案")
            continue
        before = Decimal(str(old["price"]))
        rows.append({"symbol": symbol, "reference_price": float(before), "latest_price": float(price),
            "price_change": float(price / before - 1), "quote_time": stamp})
    return {"status": "success" if len(rows) == len(references) else "partial", "run_id": run_id,
        "plan_id": original.get("plan_id"), "original_action": original["action"], "data": rows, "warnings": errors,
        "source": quotes.get("source"), "fetched_at": quotes.get("fetched_at"),
        "note": "仅比较原方案后的标的价格，未计费用、分红或交易；未确认的清单不代表真实持仓或收益。"}
