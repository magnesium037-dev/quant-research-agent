#!/usr/bin/env python3
"""Python <-> Rust differential harness for `src/qagent/planning.py` vs `rust/qagent-planning`.

Reads `tests/fixtures/scenarios.json` (regenerate with `--write-fixtures`), runs every case through
the original `qagent.planning` (from `src/`, with its `data` module patched by in-memory fixtures;
`Store`/archive/store fixtures are in-memory objects, never network) and through the Rust
`planning-driver` binary, then compares the complete compact Python-JSON output byte for byte:
returned structures (insertion order, int/float types, float repr, nulls, strings), error class
and message text, and the provider/store call log (which pins "wait days never fetch quotes").

Offline only: no network, no model calls, no changes to the original source.

Usage (from the repo root):
  .venv/Scripts/python.exe rust/qagent-planning/tests/differential.py
  .venv/Scripts/python.exe rust/qagent-planning/tests/differential.py --write-fixtures
  .venv/Scripts/python.exe rust/qagent-planning/tests/differential.py --write-golden
  .venv/Scripts/python.exe rust/qagent-planning/tests/differential.py --rust-bin path/to/planning-driver.exe
"""

from __future__ import annotations

import argparse
import datetime as _dt
import hashlib
import json
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
CRATE = HERE.parent
REPO = CRATE.parent.parent
sys.path.insert(0, str(REPO / "src"))

from qagent import planning  # noqa: E402
import qagent.data as data_module  # noqa: E402

FIXTURES = HERE / "fixtures" / "scenarios.json"
GOLDEN = HERE / "golden" / "scenarios.expected.json"
TZ = planning.MARKET_TZ


def _iso(value: _dt.datetime) -> str:
    return value.isoformat()


NOW = "2026-09-21T10:00:00+08:00"
NOW_DT = _dt.datetime.fromisoformat(NOW)


def stamp(minutes: float = 0, hours: float = 0, days: float = 0, base: _dt.datetime | None = None) -> str:
    value = (base or NOW_DT) + _dt.timedelta(minutes=minutes, hours=hours, days=days)
    return value.isoformat()


def allocation(**changes):
    value = {
        "strategy_id": "etf_momentum_60_2_weekly",
        "strategy_version": 1,
        "universe_version": 1,
        "price_basis": "hfq",
        "status": "success",
        "signal_date": "2026-09-18",
        "execution_date": "2026-09-21",
        "next_execution_date": "2026-09-28",
        "action": "rebalance",
        "snapshot_id": "fixture",
        "target_weights": {"510300": 0.495, "510500": 0.495, "518880": 0},
        "cash_weight": 0.01,
        "source": "synthetic daily bars",
        "data": [{"symbol": "510300", "rank": 1}, {"symbol": "510500", "rank": 2}],
        "warnings": [],
    }
    value.update(changes)
    return value


def portfolio(cash=10000, positions=None, **changes):
    return dict({"cash": cash, "positions": positions or [], "as_of": NOW}, **changes)


def quotes(stamp_value=NOW, **prices):
    prices = prices or {"510300": 10, "510500": 10, "518880": 10}
    return {
        "source": "synthetic raw quotes",
        "fetched_at": stamp_value,
        "data": [
            {"symbol": s, "latest_price": p, "quote_time": stamp_value}
            for s, p in prices.items()
        ],
    }


def quote_data(stamp_value, prices=None):
    """A quote payload with a chosen quote timestamp (default NOW) for the requested symbols."""
    prices = prices or {"510300": 10, "510500": 10, "518880": 10}
    return {
        "source": "synthetic raw quotes",
        "fetched_at": stamp_value,
        "data": [
            {"symbol": s, "latest_price": p, "quote_time": stamp_value}
            for s, p in prices.items()
        ],
    }


def build_case(name, allocation_value=None, portfolio_value=None, quotes_value=None, now=NOW, clock=None):
    case = {
        "name": name,
        "fn": "build_plan",
        "args": {
            "allocation": allocation_value if allocation_value is not None else allocation(),
            "portfolio": portfolio_value,
            "quotes": quotes_value,
            "now": now,
        },
    }
    if clock is not None:
        case["clock"] = clock
    return case


def render_case(name, build_args):
    return {"name": name, "fn": "render_plan", "args": {"build": build_args}}


def build_scenarios() -> dict:
    default_alloc = allocation()
    default_portfolio = portfolio()
    default_quotes = quotes(NOW)
    cases: list[dict] = []

    # --- existing tests/test_planning.py scenarios -----------------------------------------
    cases.append(build_case("no_portfolio_still_gives_allocation", default_alloc, None, None, NOW))
    cases.append(
        build_case(
            "integer_buys_fees_cash_expiry_from_quote_time",
            default_alloc,
            default_portfolio,
            quotes(stamp(-4)),
            NOW,
        )
    )
    held = [{"symbol": "518880", "quantity": 500, "available_quantity": 500}]
    cases.append(
        build_case(
            "sales_precede_conditional_buys",
            default_alloc,
            portfolio(0, held),
            default_quotes,
            NOW,
        )
    )
    held = [{"symbol": "518880", "quantity": 500, "available_quantity": 50}]
    cases.append(
        build_case(
            "sellability_and_small_cash_block_buys",
            default_alloc,
            portfolio(0, held),
            default_quotes,
            NOW,
        )
    )
    held = [{"symbol": "518880", "quantity": 155, "available_quantity": 155}]
    cases.append(
        build_case(
            "odd_lot_full_sale_and_minimum_commission",
            default_alloc,
            portfolio(0, held),
            default_quotes,
            NOW,
        )
    )
    held = [{"symbol": "600000", "quantity": 90000, "available_quantity": 90000}]
    cases.append(
        build_case(
            "outside_pool_not_sold_or_counted",
            default_alloc,
            portfolio(10000, held),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "close_expiration_applies_without_portfolio",
            default_alloc,
            None,
            None,
            "2026-09-21T15:00:00+08:00",
        )
    )
    cases.append(
        build_case(
            "incomplete_pool_is_not_a_cash_signal",
            allocation(status="data_blocked", target_weights={}, cash_weight=None),
            None,
            None,
            NOW,
        )
    )
    cases.append(
        build_case(
            "missing_stale_future_invalid_quote_blocks_quantities_stale",
            default_alloc,
            default_portfolio,
            quotes(stamp(-6)),
            NOW,
        )
    )
    cases.append(
        build_case(
            "missing_stale_future_invalid_quote_blocks_quantities_future",
            default_alloc,
            default_portfolio,
            quotes(stamp(2)),
            NOW,
        )
    )
    cases.append(
        build_case(
            "missing_stale_future_invalid_quote_blocks_quantities_null_price",
            default_alloc,
            default_portfolio,
            quotes(NOW, **{"510300": None}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "missing_stale_future_invalid_quote_blocks_quantities_empty",
            default_alloc,
            default_portfolio,
            {"data": []},
            NOW,
        )
    )
    old_portfolio = portfolio(as_of=stamp(days=-1))
    cases.append(
        build_case(
            "old_portfolio_is_not_reused_as_current",
            default_alloc,
            old_portfolio,
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "expensive_fees_cannot_make_cash_negative",
            default_alloc,
            portfolio(1100, min_fee=900),
            default_quotes,
            NOW,
        )
    )

    # --- numeric boundaries: weights, fees, lots, cash, prices ------------------------------
    cases.append(build_case("weights_empty_is_invalid", allocation(target_weights={}), None, None, NOW))
    cases.append(
        build_case("weights_bad_symbol_is_invalid", allocation(target_weights={"51030": 0.5}), None, None, NOW)
    )
    cases.append(
        build_case("weights_negative_is_invalid", allocation(target_weights={"510300": -0.1}), None, None, NOW)
    )
    cases.append(
        build_case("weights_over_one_is_invalid", allocation(target_weights={"510300": 1.5}), None, None, NOW)
    )
    cases.append(
        build_case(
            "weights_sum_over_tolerance_is_invalid",
            allocation(target_weights={"510300": 0.6, "510500": 0.5}),
            None,
            None,
            NOW,
        )
    )
    cases.append(
        build_case(
            "weights_sum_within_tolerance_is_accepted",
            allocation(
                target_weights={"510300": 0.5, "510500": 0.5000000005},
                cash_weight=-0.0000000005,
                execution_date="2026-09-21",
            ),
            portfolio(10000),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "weights_non_numeric_string_is_invalid",
            allocation(target_weights={"510300": "0.5"}),
            None,
            None,
            NOW,
        )
    )
    cases.append(
        build_case(
            "weights_nan_is_invalid",
            allocation(target_weights={"510300": {"$num": "NaN"}}),
            None,
            None,
            NOW,
        )
    )
    cases.append(
        build_case(
            "weights_inf_is_invalid",
            allocation(target_weights={"510300": {"$num": "Infinity"}}),
            None,
            None,
            NOW,
        )
    )
    cases.append(build_case("weights_missing_key_is_key_error", {"strategy_id": "x", "status": "success"}, None, None, NOW))
    cases.append(
        build_case(
            "weights_list_is_attribute_error",
            {"status": "success", "target_weights": ["510300", 0.5]},
            None,
            None,
            NOW,
        )
    )
    cases.append(
        build_case(
            "weights_int_one_and_zero",
            allocation(target_weights={"510300": 1, "518880": 0}, cash_weight=0),
            portfolio(10000),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "weights_float_zero_row_and_plan",
            allocation(target_weights={"510300": 0.495, "510500": 0.495, "518880": 0.0}),
            default_portfolio,
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "weight_0_33_decimal_rounding",
            allocation(target_weights={"510300": 0.33, "510500": 0.33, "518880": 0.34}, cash_weight=0.0),
            portfolio(10000),
            quotes(NOW, **{"510300": 3.33, "510500": 7.77, "518880": 1.23}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "price_zero_blocks_quotes",
            allocation(target_weights={"510300": 0.5, "510500": 0.5, "518880": 0}),
            portfolio(10000),
            quotes(NOW, **{"510300": 0}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "price_negative_blocks_quotes",
            allocation(target_weights={"510300": 0.5, "510500": 0.5, "518880": 0}),
            portfolio(10000),
            quotes(NOW, **{"510300": -1}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "price_over_max_blocks_quotes",
            allocation(target_weights={"510300": 0.5, "510500": 0.5, "518880": 0}),
            portfolio(10000),
            quotes(NOW, **{"510300": 10000000001}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "price_nan_blocks_quotes",
            allocation(target_weights={"510300": 0.5, "510500": 0.5, "518880": 0}),
            portfolio(10000),
            quotes(NOW, **{"510300": {"$num": "NaN"}}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "quote_time_naive_blocks_quotes",
            default_alloc,
            default_portfolio,
            quotes("2026-09-21T10:00:00"),
            NOW,
        )
    )
    cases.append(
        build_case(
            "quote_time_wrong_day_blocks_quotes",
            default_alloc,
            default_portfolio,
            quotes("2026-09-20T10:00:00+08:00"),
            NOW,
        )
    )
    cases.append(
        build_case(
            "quote_age_exactly_300s_blocks_quotes",
            default_alloc,
            default_portfolio,
            quotes(stamp(-5)),
            NOW,
        )
    )
    cases.append(
        build_case(
            "quote_age_299s_is_valid",
            default_alloc,
            default_portfolio,
            quotes(stamp(-4, base=NOW_DT) if False else (NOW_DT - _dt.timedelta(minutes=4, seconds=59)).isoformat()),
            NOW,
        )
    )
    cases.append(
        build_case(
            "quote_future_exactly_60s_is_valid",
            default_alloc,
            default_portfolio,
            quotes((NOW_DT + _dt.timedelta(seconds=60)).isoformat()),
            NOW,
        )
    )
    cases.append(
        build_case(
            "quote_future_61s_blocks_quotes",
            default_alloc,
            default_portfolio,
            quotes((NOW_DT + _dt.timedelta(seconds=61)).isoformat()),
            NOW,
        )
    )
    cases.append(
        build_case(
            "quote_same_instant_other_offset_keeps_quote_offset",
            default_alloc,
            default_portfolio,
            quotes("2026-09-21T02:00:00+00:00"),
            NOW,
        )
    )
    cases.append(
        build_case(
            "quote_cross_day_offset_uses_market_date",
            allocation(execution_date="2026-09-21"),
            portfolio(as_of="2026-09-21T00:30:00+08:00"),
            quotes("2026-09-20T16:30:00+00:00"),
            "2026-09-21T00:30:00+08:00",
        )
    )
    cases.append(
        build_case(
            "future_portfolio_61s_needs_input",
            default_alloc,
            portfolio(as_of=(NOW_DT + _dt.timedelta(seconds=61)).isoformat()),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "future_portfolio_60s_is_current",
            default_alloc,
            portfolio(as_of=(NOW_DT + _dt.timedelta(seconds=60)).isoformat()),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "portfolio_as_of_other_offset_same_instant",
            default_alloc,
            portfolio(as_of="2026-09-21T02:00:00+00:00"),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "zero_cash_zero_holdings_needs_input",
            default_alloc,
            portfolio(0, []),
            default_quotes,
            NOW,
        )
    )
    held = [{"symbol": "510300", "quantity": 100, "available_quantity": 100}]
    cases.append(
        build_case(
            "zero_cash_with_managed_holding_sells_odd_lot_allowed",
            default_alloc,
            portfolio(0, held),
            default_quotes,
            NOW,
        )
    )
    held = [{"symbol": "510300", "quantity": 100, "available_quantity": 100}]
    cases.append(
        build_case(
            "negative_zero_cash_signed_zero_outputs",
            allocation(target_weights={"510300": 1.0, "518880": 0.0}, cash_weight=0.0),
            portfolio(-0.0, held),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "odd_lot_partial_sell_floors_to_lot",
            allocation(target_weights={"510300": 0.3, "510500": 0.7, "518880": 0}),
            portfolio(0, [{"symbol": "510300", "quantity": 555, "available_quantity": 155}]),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "buy_fee_ceiling_rounds_up_to_cent",
            allocation(target_weights={"510300": 0.5, "510500": 0.5, "518880": 0}),
            portfolio(10000, fee_bps=25, min_fee=0),
            quotes(NOW, **{"510300": 10.01, "510500": 10.01}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "min_fee_and_rate_zero_float_fee_sum",
            allocation(target_weights={"510300": 0.5, "510500": 0.5, "518880": 0}),
            portfolio(10000, fee_bps=0, min_fee=0),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "sell_fee_exceeds_value_skips_sell_order",
            allocation(target_weights={"510300": 0.495, "510500": 0.495, "518880": 0}),
            portfolio(0, [{"symbol": "518880", "quantity": 1, "available_quantity": 1}], min_fee=900),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "buy_budget_exact_boundary",
            allocation(target_weights={"510300": 1.0}),
            portfolio(1005),
            quotes(NOW, **{"510300": 10}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "buy_budget_just_short",
            allocation(target_weights={"510300": 1.0}),
            portfolio(1004.99),
            quotes(NOW, **{"510300": 10}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "buy_rank_order_limits_third_buy",
            allocation(
                target_weights={"510300": 0.3, "510500": 0.3, "518880": 0.3},
                cash_weight=0.1,
                data=[
                    {"symbol": "510300", "rank": 3},
                    {"symbol": "510500", "rank": 1},
                    {"symbol": "518880", "rank": 2},
                    {"symbol": "600000", "rank": 0},
                ],
            ),
            portfolio(10000),
            default_quotes,
            NOW,
        )
    )
    cases.append(
        build_case(
            "buy_default_rank_symbol_order",
            allocation(
                target_weights={"510300": 0.3, "510500": 0.3, "518880": 0.3},
                cash_weight=0.1,
                data=[],
            ),
            portfolio(10000),
            default_quotes,
            NOW,
        )
    )
    ten_symbols = [
        "510300",
        "510500",
        "518880",
        "159915",
        "588000",
        "512480",
        "512880",
        "513100",
        "513500",
        "511260",
    ]
    cases.append(
        build_case(
            "ten_buy_fees_use_neumaier_sum",
            allocation(
                target_weights={s: 0.04 for s in ten_symbols},
                cash_weight=0.6,
                data=[],
            ),
            portfolio(39000, fee_bps=1.25, min_fee=0),
            quotes(NOW, **{s: 8 for s in ten_symbols}),
            NOW,
        )
    )
    cases.append(
        build_case(
            "unmanaged_and_empty_managed_weight_zero",
            allocation(target_weights={"510300": 0.5, "518880": 0}),
            portfolio(10000, [{"symbol": "600000", "quantity": 100, "available_quantity": 100}]),
            quotes(NOW, **{"510300": 10, "510500": 10, "518880": 10}),
            NOW,
        )
    )

    # --- portfolio validation / parse ------------------------------------------------------
    def vcase(name, value, clock=None):
        case = {"name": name, "fn": "validate_portfolio", "args": {"value": value}}
        if clock is not None:
            case["clock"] = clock
        return case

    cases.append(vcase("validate_defaults_and_missing_as_of_uses_clock", {"cash": 10000, "positions": []}, NOW))
    cases.append(
        vcase(
            "validate_sorts_positions_and_keeps_as_of",
            {
                "cash": 10000,
                "positions": [
                    {"symbol": "510500", "quantity": 100, "available_quantity": 100},
                    {"symbol": "510300", "quantity": 0, "available_quantity": 0},
                ],
                "fee_bps": 2.5,
                "min_fee": 0,
                "as_of": "2026-09-21 10:00:00+08:00",
            },
        )
    )
    cases.append(
        vcase(
            "validate_as_of_offsets_canonicalized_or_kept",
            {"cash": 1, "positions": [], "as_of": "2026-09-21T02:00:00+00:00"},
        )
    )
    cases.append(vcase("validate_negative_zero_cash", {"cash": -0.0, "positions": [], "as_of": NOW}))
    cases.append(vcase("validate_falsy_as_of_uses_clock", {"cash": 1, "positions": [], "as_of": ""}, NOW))
    cases.append(vcase("validate_truthy_non_str_as_of_errors", {"cash": 1, "positions": [], "as_of": 5}))
    cases.append(vcase("validate_naive_as_of_errors", {"cash": 1, "positions": [], "as_of": "2026-09-21T10:00:00"}))
    cases.append(vcase("validate_bad_as_of_errors", {"cash": 1, "positions": [], "as_of": "2026-13-01T10:00:00+08:00"}))
    cases.append(vcase("validate_non_dict", ["x"]))
    cases.append(vcase("validate_extra_field", {"cash": 1, "positions": [], "shell": "x"}))
    cases.append(vcase("validate_bool_cash", {"cash": True, "positions": []}))
    cases.append(vcase("validate_nan_cash", {"cash": {"$num": "NaN"}, "positions": []}))
    cases.append(vcase("validate_inf_cash", {"cash": {"$num": "Infinity"}, "positions": []}))
    cases.append(vcase("validate_negative_cash", {"cash": -1, "positions": []}))
    cases.append(vcase("validate_cash_over_max", {"cash": 10000000001, "positions": []}))
    cases.append(vcase("validate_cash_big_int", {"cash": {"$int": "123456789012345678901234567890"}, "positions": []}))
    cases.append(vcase("validate_cash_huge_int_overflows", {"cash": {"$int": "1" + "0" * 400}, "positions": []}))
    cases.append(vcase("validate_positions_missing", {"cash": 1}))
    cases.append(vcase("validate_positions_too_many", {"cash": 1, "positions": [{"symbol": f"{i:06d}", "quantity": 0, "available_quantity": 0} for i in range(21)]}))
    cases.append(vcase("validate_position_missing_field", {"cash": 1, "positions": [{"symbol": "510300", "quantity": 100}]}))
    cases.append(vcase("validate_position_extra_field", {"cash": 1, "positions": [{"symbol": "510300", "quantity": 100, "available_quantity": 100, "x": 1}]}))
    cases.append(vcase("validate_position_not_dict", {"cash": 1, "positions": [["510300", 1, 1]]}))
    cases.append(vcase("validate_symbol_bad", {"cash": 1, "positions": [{"symbol": "51030", "quantity": 1, "available_quantity": 1}]}))
    cases.append(vcase("validate_symbol_duplicate", {"cash": 1, "positions": [{"symbol": "510300", "quantity": 1, "available_quantity": 1}, {"symbol": "510300", "quantity": 2, "available_quantity": 2}]}))
    cases.append(vcase("validate_symbol_non_str", {"cash": 1, "positions": [{"symbol": 510300, "quantity": 1, "available_quantity": 1}]}))
    cases.append(vcase("validate_qty_bool", {"cash": 1, "positions": [{"symbol": "510300", "quantity": True, "available_quantity": 0}]}))
    cases.append(vcase("validate_qty_float", {"cash": 1, "positions": [{"symbol": "510300", "quantity": 100.0, "available_quantity": 100}]}))
    cases.append(vcase("validate_available_over_qty", {"cash": 1, "positions": [{"symbol": "510300", "quantity": 100, "available_quantity": 101}]}))
    cases.append(vcase("validate_negative_available", {"cash": 1, "positions": [{"symbol": "510300", "quantity": 100, "available_quantity": -1}]}))
    cases.append(vcase("validate_qty_over_max", {"cash": 1, "positions": [{"symbol": "510300", "quantity": 10000000001, "available_quantity": 1}]}))
    cases.append(vcase("validate_fee_bps_over_max", {"cash": 1, "positions": [], "fee_bps": 1000.0001}))
    cases.append(vcase("validate_min_fee_over_max", {"cash": 1, "positions": [], "min_fee": 10000.0001}))
    cases.append(vcase("validate_fee_bps_nan", {"cash": 1, "positions": [], "fee_bps": {"$num": "NaN"}}))

    def pcase(name, text, clock=None):
        case = {"name": name, "fn": "parse_portfolio", "args": {"text": text}}
        if clock is not None:
            case["clock"] = clock
        return case

    cases.append(pcase("parse_valid_json", '{"cash": 10000, "positions": [{"symbol": "510300", "quantity": 100, "available_quantity": 50}]}', NOW))
    cases.append(pcase("parse_not_json", "not json", NOW))
    cases.append(pcase("parse_nan_literal_cash", '{"cash": NaN, "positions": []}', NOW))
    cases.append(pcase("parse_infinity_literal_cash", '{"cash": Infinity, "positions": []}', NOW))
    cases.append(pcase("parse_overflow_float_cash", '{"cash": 1e400, "positions": []}', NOW))
    cases.append(pcase("parse_big_int_cash", '{"cash": 123456789012345678901234567890, "positions": []}', NOW))
    cases.append(pcase("parse_huge_int_cash", '{"cash": 1' + '0' * 400 + ', "positions": []}', NOW))
    cases.append(pcase("parse_duplicate_keys_last_wins", '{"cash": 1, "positions": [], "cash": 2}', NOW))
    cases.append(pcase("parse_negative_zero_cash", '{"cash": -0.0, "positions": []}', NOW))
    cases.append(pcase("parse_default_as_of_clock", '{"cash": 1, "positions": []}', NOW))
    cases.append(pcase("parse_trailing_comma", '{"cash": 1, "positions": [],}', NOW))

    # --- render ---------------------------------------------------------------------------
    cases.append(
        render_case(
            "render_allocation_ready_no_portfolio",
            {"allocation": default_alloc, "portfolio": None, "quotes": None, "now": NOW},
        )
    )
    cases.append(
        render_case(
            "render_plan_ready_buys",
            {"allocation": default_alloc, "portfolio": default_portfolio, "quotes": default_quotes, "now": NOW},
        )
    )
    cases.append(
        render_case(
            "render_plan_ready_sells_and_buys",
            {
                "allocation": default_alloc,
                "portfolio": portfolio(0, [{"symbol": "518880", "quantity": 500, "available_quantity": 500}]),
                "quotes": default_quotes,
                "now": NOW,
            },
        )
    )
    cases.append(
        render_case(
            "render_data_blocked",
            {
                "allocation": allocation(status="data_blocked", target_weights={}, cash_weight=None),
                "portfolio": None,
                "quotes": None,
                "now": NOW,
            },
        )
    )
    cases.append(
        render_case(
            "render_expired",
            {"allocation": default_alloc, "portfolio": None, "quotes": None, "now": "2026-09-21T15:00:00+08:00"},
        )
    )
    cases.append(
        render_case(
            "render_hold_with_fee_g_format",
            {
                "allocation": allocation(target_weights={"510300": 1.0, "518880": 0.0}, cash_weight=0.0),
                "portfolio": portfolio(1005, fee_bps=2.5, min_fee=0),
                "quotes": quotes(NOW, **{"510300": 10}),
                "now": NOW,
            },
        )
    )
    cases.append(
        render_case(
            "render_snapshot_id_present",
            {
                "allocation": allocation(snapshot_id="abc123"),
                "portfolio": None,
                "quotes": None,
                "now": NOW,
            },
        )
    )
    cases.append(
        render_case(
            "render_quotes_blocked_warnings",
            {
                "allocation": default_alloc,
                "portfolio": default_portfolio,
                "quotes": quotes(stamp(-6)),
                "now": NOW,
            },
        )
    )

    # --- plan_rebalance with injected data -------------------------------------------------
    def rebalance_case(name, portfolio_value, allocation_value, now, market, clock=None):
        case = {
            "name": name,
            "fn": "plan_rebalance",
            "args": {
                "portfolio": portfolio_value,
                "allocation": allocation_value,
                "now": now,
                "market": market,
            },
        }
        if clock is not None:
            case["clock"] = clock
        return case

    cases.append(
        rebalance_case(
            "rebalance_fetches_allocation_and_quotes",
            default_portfolio,
            None,
            NOW,
            {"allocation": default_alloc, "quotes": default_quotes},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_allocation_not_fetched_when_supplied",
            default_portfolio,
            default_alloc,
            NOW,
            {"allocation": {"$error": "should not be called"}, "quotes": default_quotes},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_wait_day_fetches_nothing",
            default_portfolio,
            allocation(action="wait"),
            (NOW_DT + _dt.timedelta(days=1)).isoformat(),
            {"allocation": {"$error": "should not be called"}, "quotes": {"$error": "should not be called"}},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_data_blocked_fetches_no_quotes",
            default_portfolio,
            None,
            NOW,
            {
                "allocation": allocation(status="data_blocked", target_weights={}, cash_weight=None),
                "quotes": {"$error": "should not be called"},
            },
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_stale_portfolio_still_fetches_quotes",
            portfolio(as_of=stamp(days=-1)),
            default_alloc,
            NOW,
            {"quotes": default_quotes},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_symbols_include_weight_zero_holding",
            portfolio(0, [{"symbol": "518880", "quantity": 500, "available_quantity": 500}]),
            default_alloc,
            NOW,
            {"quotes": default_quotes},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_quotes_value_error_becomes_quotes_blocked",
            default_portfolio,
            default_alloc,
            NOW,
            {"quotes_error": "ValueError: Tencent realtime quotes failed (URLError)"},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_quotes_timeout_error_becomes_quotes_blocked",
            default_portfolio,
            default_alloc,
            NOW,
            {"quotes_error": "TimeoutError: timed out"},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_quotes_other_error_propagates",
            default_portfolio,
            default_alloc,
            NOW,
            {"quotes_error": "RuntimeError: boom"},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_allocation_provider_error_propagates",
            default_portfolio,
            None,
            NOW,
            {"allocation_error": "ValueError: AKShare tool_trade_date_hist_sina failed"},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_no_portfolio_fetches_nothing",
            None,
            default_alloc,
            NOW,
            {"quotes": {"$error": "should not be called"}},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_allocation_none_with_portfolio_none_fetches_allocation",
            None,
            None,
            NOW,
            {"allocation": default_alloc, "quotes": {"$error": "should not be called"}},
        )
    )
    cases.append(
        rebalance_case(
            "rebalance_now_none_defaults_clock_for_build",
            None,
            default_alloc,
            None,
            {},
            clock=NOW,
        )
    )

    # --- persist_plan with injected snapshot store -----------------------------------------
    def persist_case(name, allocation_value, portfolio_value, now, store, quotes_value=None):
        return {
            "name": name,
            "fn": "persist_plan",
            "args": {
                "rebalance": {
                    "allocation": allocation_value,
                    "portfolio": portfolio_value,
                    "now": now,
                    "market": {"quotes": quotes_value} if quotes_value is not None else {},
                },
                "store": store,
            },
        }

    snapshot = {"prices": [[1, 2, 3]], "calendar": ["2026-09-18"]}
    snap_alloc = allocation(snapshot_id="fixture", _snapshot=snapshot)
    cases.append(persist_case("persist_snapshot_stored_once", snap_alloc, None, NOW, {}))
    cases.append(persist_case("persist_no_snapshot_keeps_plan_id", default_alloc, None, NOW, {}))
    cases.append(
        persist_case(
            "persist_null_snapshot_is_not_saved",
            allocation(snapshot_id="fixture", _snapshot=None),
            None,
            NOW,
            {},
        )
    )
    cases.append(
        persist_case(
            "persist_store_error_after_pop",
            snap_alloc,
            None,
            NOW,
            {"error": "ValueError: 快照不存在"},
        )
    )
    cases.append(
        persist_case(
            "persist_snapshot_with_portfolio_and_quotes",
            snap_alloc,
            default_portfolio,
            NOW,
            {},
            quotes_value=default_quotes,
        )
    )

    # --- review_plan with archived run fixtures and injected quotes ------------------------
    def review_case(name, builds, run_id="run-1", now=None, quotes_value=None, quotes_error=None, run_error=None):
        args = {"run_id": run_id, "builds": builds or [], "now": now}
        if run_error is not None:
            args["run_error"] = run_error
        if quotes_error is not None:
            args["quotes_error"] = quotes_error
        if quotes_value is not None:
            args["quotes"] = quotes_value
        return {"name": name, "fn": "review_plan", "args": args}

    def plan_build(allocation_value=None, portfolio_value=None, quotes_value=None, now=NOW):
        return {
            "allocation": allocation_value if allocation_value is not None else allocation(),
            "portfolio": portfolio_value,
            "quotes": quotes_value,
            "now": now,
        }

    original_build = plan_build(allocation(), portfolio(), quotes(NOW))
    later = (NOW_DT + _dt.timedelta(minutes=2)).isoformat()
    cases.append(
        review_case(
            "review_success_price_change",
            [original_build],
            now=later,
            quotes_value=quotes(later, **{"510300": 11, "510500": 9}),
        )
    )
    cases.append(
        review_case(
            "review_partial_missing_quote",
            [original_build],
            now=later,
            quotes_value={"source": "synthetic raw quotes", "fetched_at": later, "data": [{"symbol": "510300", "latest_price": 11, "quote_time": later}]},
        )
    )
    cases.append(
        review_case(
            "review_not_later_than_original_partial",
            [original_build],
            now=NOW,
            quotes_value=quotes(NOW),
        )
    )
    cases.append(
        review_case(
            "review_invalid_quote_blocks_that_symbol",
            [original_build],
            now=later,
            quotes_value={"source": "synthetic raw quotes", "fetched_at": later, "data": [{"symbol": "510300", "latest_price": 0, "quote_time": later}, {"symbol": "510500", "latest_price": 9, "quote_time": later}]},
        )
    )
    original_close = plan_build(allocation(), portfolio(), quotes(NOW))
    close = "2026-09-21T15:00:00+08:00"
    cases.append(
        review_case(
            "review_after_close_uses_timestamped_prices",
            [original_close],
            now="2026-09-21T18:00:00+08:00",
            quotes_value=quotes(close, **{"510300": 11, "510500": 9}),
        )
    )
    cases.append(
        review_case(
            "review_future_quote_is_not_valid",
            [original_build],
            now=later,
            quotes_value=quotes((_dt.datetime.fromisoformat(later) + _dt.timedelta(seconds=120)).isoformat(), **{"510300": 11, "510500": 9}),
        )
    )
    no_reference_build = plan_build(allocation(), None, None)
    cases.append(review_case("review_no_reference_does_not_fetch", [no_reference_build], now=later))
    cases.append(review_case("review_no_plans_errors", [], now=later))
    cases.append(review_case("review_run_missing_propagates", [], now=later, run_error="ValueError: 运行不存在"))
    cases.append(
        review_case(
            "review_quotes_error_propagates",
            [original_build],
            now=later,
            quotes_error="ValueError: Tencent realtime quotes failed (URLError)",
        )
    )
    # Last plan of several is reviewed.
    earlier_plan = plan_build(allocation(), None, None)
    cases.append(
        review_case(
            "review_uses_last_archived_plan",
            [earlier_plan, original_build],
            now=later,
            quotes_value=quotes(later, **{"510300": 11, "510500": 9}),
        )
    )

    return {"clock": NOW, "cases": cases}


# ---------------------------------------------------------------------------------------------
# Python side execution (mirrors src/bin/planning-driver.rs run_case)

def decode(value):
    """Decode the driver's special-number tags into Python values."""
    if isinstance(value, dict):
        if len(value) == 1:
            if "$num" in value:
                return {
                    "NaN": float("nan"),
                    "Infinity": float("inf"),
                    "-Infinity": float("-inf"),
                    "-0": -0.0,
                }[value["$num"]]
            if "$int" in value:
                return int(value["$int"])
        return {key: decode(inner) for key, inner in value.items()}
    if isinstance(value, list):
        return [decode(item) for item in value]
    return value


def raise_error(text: str):
    kind, _, message = text.partition(": ")
    error_class = {
        "ValueError": ValueError,
        "TypeError": TypeError,
        "TimeoutError": TimeoutError,
        "RuntimeError": RuntimeError,
        "KeyError": KeyError,
    }.get(kind, ValueError)
    if error_class is KeyError:
        raise KeyError(message.strip("'"))
    raise error_class(message)


def error_text(error: BaseException) -> str:
    cls = type(error)
    kind = cls.__name__ if cls.__module__ == "builtins" else f"{cls.__module__}.{cls.__name__}"
    return f"{kind}: {error}"


def compact(value) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=True)


def python_now(text):
    if text is None:
        return None
    return _dt.datetime.fromisoformat(text)


class FakeArchive:
    def __init__(self, plans, error, calls):
        self.plans = plans
        self.error = error
        self.calls = calls

    def get_run(self, run_id):
        self.calls.append(f"get_run:{run_id}")
        if self.error is not None:
            raise_error(self.error)
        return {"result": {"action_plans": self.plans}}


class FakeStore:
    def __init__(self, error, calls):
        self.error = error
        self.calls = calls
        self.saved = []

    def save_snapshot(self, payload):
        text = json.dumps(
            payload, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False
        )
        self.calls.append("save_snapshot:" + text)
        if self.error is not None:
            raise_error(self.error)
        snapshot_id = hashlib.sha256(text.encode("utf-8")).hexdigest()
        self.saved.append((snapshot_id, payload))
        return snapshot_id


def run_python_case(case: dict, clock_text: str | None) -> dict:
    name = case.get("name", "")
    function = case.get("fn", "")
    args = case.get("args", {})
    calls: list[str] = []
    clock_text = case.get("clock", clock_text)
    try:
        if function == "validate_portfolio":
            with _patched_now(clock_text):
                value = planning.validate_portfolio(decode(args.get("value")))
            result = value
        elif function == "parse_portfolio":
            text = decode(args.get("text"))
            with _patched_now(clock_text):
                if not isinstance(text, str):
                    raise TypeError(
                        "the JSON object must be str, bytes or bytearray, not "
                        + type(text).__name__
                    )
                result = planning.parse_portfolio(text)
        elif function == "build_plan":
            result = run_python_build(args, clock_text)
        elif function == "render_plan":
            plan = run_python_build(args.get("build", {}), clock_text)
            result = planning.render_plan(plan)
        elif function == "plan_rebalance":
            result = run_python_rebalance(args, clock_text, calls)
        elif function == "persist_plan":
            rebalance_args = args.get("rebalance", {})
            plan = run_python_rebalance(rebalance_args, clock_text, calls)
            store_args = args.get("store", {})
            store = FakeStore(store_args.get("error"), calls)
            result = planning.persist_plan(store, plan)
        elif function == "review_plan":
            result = run_python_review(args, clock_text, calls)
        else:
            raise TypeError(f"unknown scenario function {function}")
    except BaseException as error:  # noqa: BLE001 - mirrors the driver's catch-all
        return {"name": name, "calls": calls, "error": error_text(error)}
    return {"name": name, "calls": calls, "ok": result}


class _patched_now:
    def __init__(self, clock_text):
        self.clock_text = clock_text
        self.fixed = _dt.datetime.fromisoformat(clock_text) if clock_text else planning._now()

    def __enter__(self):
        self._original = planning._now
        planning._now = lambda: self.fixed
        return self.fixed

    def __exit__(self, *exc):
        planning._now = self._original
        return False


def run_python_build(args, clock_text):
    allocation = decode(args.get("allocation"))
    portfolio = decode(args.get("portfolio"))
    quotes_value = decode(args.get("quotes"))
    now = python_now(args.get("now"))
    with _patched_now(clock_text):
        if now is None:
            now = planning._now()
        return planning.build_plan(allocation, portfolio, quotes_value, now)


def run_python_rebalance(args, clock_text, calls):
    portfolio = decode(args.get("portfolio"))
    allocation = decode(args.get("allocation"))
    now = python_now(args.get("now"))
    market = args.get("market", {}) or {}

    def fake_allocation(now=None):
        calls.append(
            "etf_allocation:" + (now.isoformat() if now is not None else "None")
        )
        if market.get("allocation_error"):
            raise_error(market["allocation_error"])
        if "allocation" in market:
            return decode(market["allocation"])
        raise TypeError("etf_allocation fixture missing")

    def fake_quotes(symbols):
        calls.append("quotes:" + ",".join(symbols))
        if market.get("quotes_error"):
            raise_error(market["quotes_error"])
        if "quotes" in market:
            return decode(market["quotes"])
        raise TypeError("quotes fixture missing")

    original_allocation = data_module.get_etf_allocation
    original_quotes = data_module.get_quotes
    data_module.get_etf_allocation = fake_allocation
    data_module.get_quotes = fake_quotes
    try:
        with _patched_now(clock_text):
            return planning.plan_rebalance(portfolio=portfolio, allocation=allocation, now=now)
    finally:
        data_module.get_etf_allocation = original_allocation
        data_module.get_quotes = original_quotes


def run_python_review(args, clock_text, calls):
    builds = args.get("builds") or []
    plans = [run_python_build(item, clock_text) for item in builds]
    archive = FakeArchive(plans, args.get("run_error"), calls)
    now = python_now(args.get("now"))

    def fake_quotes(symbols):
        calls.append("quotes:" + ",".join(symbols))
        if args.get("quotes_error"):
            raise_error(args["quotes_error"])
        if "quotes" in args:
            return decode(args["quotes"])
        raise TypeError("quotes fixture missing")

    original_quotes = data_module.get_quotes
    data_module.get_quotes = fake_quotes
    try:
        with _patched_now(clock_text):
            return planning.review_plan(archive, args.get("run_id", ""), now)
    finally:
        data_module.get_quotes = original_quotes


def run_rust(scenario_path: Path, rust_bin: Path) -> list[dict]:
    completed = subprocess.run(
        [str(rust_bin), str(scenario_path)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    if completed.returncode != 0:
        raise SystemExit(
            f"planning-driver failed (exit {completed.returncode}):\n{completed.stderr}"
        )
    return json.loads(completed.stdout)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--write-fixtures", action="store_true")
    parser.add_argument("--write-golden", action="store_true")
    parser.add_argument("--rust-bin", default=None)
    parser.add_argument("--max-report", type=int, default=10)
    options = parser.parse_args()

    if options.write_fixtures or not FIXTURES.exists():
        FIXTURES.parent.mkdir(parents=True, exist_ok=True)
        FIXTURES.write_text(
            json.dumps(build_scenarios(), ensure_ascii=False, indent=1) + "\n",
            encoding="utf-8",
        )
        print(f"wrote fixtures: {FIXTURES}")

    scenario = json.loads(FIXTURES.read_text(encoding="utf-8"))
    clock_text = scenario.get("clock")

    python_output = [
        run_python_case(case, clock_text) for case in scenario["cases"]
    ]
    python_text = compact(python_output)
    if options.write_golden:
        GOLDEN.parent.mkdir(parents=True, exist_ok=True)
        GOLDEN.write_text(python_text + "\n", encoding="utf-8")
        print(f"wrote golden: {GOLDEN}")
        return 0

    rust_bin = (
        Path(options.rust_bin)
        if options.rust_bin
        else CRATE / "target" / "debug" / "planning-driver.exe"
    )
    if not rust_bin.exists():
        raise SystemExit(
            f"missing Rust driver {rust_bin}; build it with: cargo build --manifest-path {CRATE / 'Cargo.toml'}"
        )
    rust_output = run_rust(FIXTURES, rust_bin)
    rust_text = compact(rust_output)

    mismatches = []
    if len(python_output) != len(rust_output):
        mismatches.append(
            ("case-count", f"python {len(python_output)} vs rust {len(rust_output)}")
        )
    matched = 0
    for index, (py_case, rs_case) in enumerate(zip(python_output, rust_output)):
        py_bytes = compact(py_case)
        rs_bytes = compact(rs_case)
        if py_bytes == rs_bytes:
            matched += 1
        else:
            mismatches.append(
                (py_case.get("name", f"#{index}"), f"python: {py_bytes}\n    rust:   {rs_bytes}")
            )

    total = len(python_output)
    errors = sum(1 for row in python_output if "error" in row)
    calls = sum(len(row.get("calls", [])) for row in python_output)
    print(
        f"cases: {total} (ok {total - errors}, error {errors}); calls compared: {calls}; "
        f"byte-exact python==rust: {matched}/{total} (golden-exact: {python_text == rust_text})"
    )
    if mismatches:
        print(f"mismatches: {len(mismatches)}")
        for name, detail in mismatches[: options.max_report]:
            print(f"  - {name}\n    {detail}")
        return 1
    print("mismatches: 0")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
