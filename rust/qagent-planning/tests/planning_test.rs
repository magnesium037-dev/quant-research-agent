//! Rust-side tests mirroring `tests/test_planning.py` plus the numeric/timezone boundaries, at
//! the typed API level. The Python <-> Rust byte-level differential lives in `differential.py`
//! and `golden.rs`.

use qagent_planning::deps::{AllocationProvider, QuoteProvider, RunArchive, SnapshotStore};
use qagent_planning::model::{ArchivedPlan, PlanAction, PlanStatus, ReviewStatus};
use qagent_planning::number::Number;
use qagent_planning::out::{sha256_hex, Out};
use qagent_planning::{
    build_plan, parse_iso, parse_portfolio, persist_plan, plan_rebalance, render_plan, review_plan,
    validate_portfolio, Allocation, MarketTime, Plan, PlanningError, Portfolio, QuoteBook,
};
use serde_json::{json, Value};

fn now() -> MarketTime {
    parse_iso("2026-09-21T10:00:00+08:00").unwrap()
}

fn at(text: &str) -> MarketTime {
    parse_iso(text).unwrap()
}

fn allocation(changes: Value) -> Allocation {
    let mut value = json!({
        "strategy_id": "etf_momentum_60_2_weekly", "strategy_version": 1, "universe_version": 1,
        "price_basis": "hfq", "status": "success", "signal_date": "2026-09-18",
        "execution_date": "2026-09-21", "next_execution_date": "2026-09-28",
        "action": "rebalance", "snapshot_id": "fixture",
        "target_weights": {"510300": 0.495, "510500": 0.495, "518880": 0}, "cash_weight": 0.01,
        "source": "synthetic daily bars",
        "data": [{"symbol": "510300", "rank": 1}, {"symbol": "510500", "rank": 2}],
        "warnings": []
    });
    if let (Some(target), Some(extra)) = (value.as_object_mut(), changes.as_object()) {
        for (k, v) in extra {
            target.insert(k.clone(), v.clone());
        }
    }
    Allocation::from_value(&value).unwrap()
}

fn portfolio(cash: f64, positions: Vec<Value>, extra: Value) -> Portfolio {
    let mut value = json!({"cash": cash, "positions": positions, "as_of": now().isoformat()});
    if let (Some(target), Some(extra)) = (value.as_object_mut(), extra.as_object()) {
        for (k, v) in extra {
            target.insert(k.clone(), v.clone());
        }
    }
    validate_portfolio(&value, Some(&now())).unwrap()
}

fn default_portfolio() -> Portfolio {
    portfolio(10000.0, vec![], json!({}))
}

fn quotes_at(stamp: MarketTime, prices: Value) -> QuoteBook {
    let data: Vec<Value> = prices
        .as_object()
        .unwrap()
        .iter()
        .map(|(symbol, price)| {
            json!({"symbol": symbol, "latest_price": price, "quote_time": stamp.isoformat()})
        })
        .collect();
    QuoteBook::from_value(&json!({
        "source": "synthetic raw quotes",
        "fetched_at": stamp.isoformat(),
        "data": data
    }))
    .unwrap()
}

fn default_quotes() -> QuoteBook {
    quotes_at(now(), json!({"510300": 10, "510500": 10, "518880": 10}))
}

fn default_quotes_at(stamp: MarketTime) -> QuoteBook {
    quotes_at(stamp, json!({"510300": 10, "510500": 10, "518880": 10}))
}

#[derive(Default)]
struct FakeMarket {
    allocation: Option<Allocation>,
    quotes: Option<QuoteBook>,
    calls: Vec<String>,
}

impl AllocationProvider for FakeMarket {
    fn etf_allocation(&mut self, now: Option<&MarketTime>) -> Result<Allocation, PlanningError> {
        self.calls.push(format!(
            "etf_allocation:{}",
            now.map(|t| t.isoformat()).unwrap_or_else(|| "None".into())
        ));
        self.allocation
            .clone()
            .ok_or_else(|| PlanningError::type_error("no allocation fixture"))
    }
}

impl QuoteProvider for FakeMarket {
    fn quotes(&mut self, symbols: &[String]) -> Result<QuoteBook, PlanningError> {
        self.calls.push(format!("quotes:{}", symbols.join(",")));
        self.quotes
            .clone()
            .ok_or_else(|| PlanningError::type_error("no quotes fixture"))
    }
}

#[derive(Default)]
struct FakeStore {
    saved: Vec<Value>,
}

impl SnapshotStore for FakeStore {
    fn save_snapshot(&mut self, payload: &Value) -> Result<String, PlanningError> {
        let canonical = Out::from_value(payload).to_canonical_json()?;
        self.saved.push(payload.clone());
        Ok(sha256_hex(canonical.as_bytes()))
    }
}

struct FakeArchive {
    plans: Vec<ArchivedPlan>,
    calls: usize,
}

impl RunArchive for FakeArchive {
    fn action_plans(&mut self, _run_id: &str) -> Result<Vec<ArchivedPlan>, PlanningError> {
        self.calls += 1;
        Ok(self.plans.clone())
    }
}

fn portfolio_min(cash: f64, positions: Vec<Value>) -> Portfolio {
    portfolio(cash, positions, json!({}))
}

#[test]
fn no_portfolio_still_gives_allocation_and_stable_content() {
    let source = allocation(json!({}));
    let before = source.clone();
    let plan = build_plan(&source, None, None, Some(&now())).unwrap();
    assert_eq!(plan.status, PlanStatus::AllocationReady);
    assert_eq!(plan.action, PlanAction::Rebalance);
    assert_eq!(
        plan.target_weights.get("510300"),
        Some(Number::Float(0.495))
    );
    assert!(plan.orders.is_empty());
    let plan2 = build_plan(&source, None, None, Some(&now())).unwrap();
    assert_eq!(plan.plan_id, plan2.plan_id);
    assert_eq!(plan.to_python_json(), plan2.to_python_json());
    // Immutable inputs: the allocation's identity is untouched.
    assert_eq!(source.snapshot_id, before.snapshot_id);
    assert_eq!(source.target_weights.unwrap().entries().len(), 3);
    assert!(render_plan(&plan).unwrap().contains("49.5%"));
}

#[test]
fn integer_buys_fees_cash_and_expiry_from_quote_time() {
    let plan = build_plan(
        &allocation(json!({})),
        Some(&default_portfolio()),
        Some(&default_quotes_at(at("2026-09-21T09:56:00+08:00"))),
        Some(&now()),
    )
    .unwrap();
    let quantities: Vec<i128> = plan.orders.iter().map(|o| o.quantity).collect();
    assert_eq!(quantities, vec![400, 400]);
    assert!(plan.orders.iter().all(|o| o.quantity % 100 == 0));
    assert_eq!(plan.estimated_cash_after, Some(1990.0));
    assert_eq!(plan.estimated_fees, Some(Number::Float(10.0)));
    assert_eq!(
        plan.valid_until.as_deref(),
        Some("2026-09-21T10:01:00+08:00")
    );
    assert_eq!(plan.execution_status.as_str(), "not_executed");
}

#[test]
fn sales_precede_conditional_buys_and_do_not_invent_fills() {
    let held = vec![json!({"symbol": "518880", "quantity": 500, "available_quantity": 500})];
    let p = portfolio(0.0, held.clone(), json!({}));
    let plan = build_plan(
        &allocation(json!({})),
        Some(&p),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(plan.orders[0].side, qagent_planning::Side::Sell);
    assert_eq!(plan.orders[0].quantity, 500);
    assert!(plan.orders[1..]
        .iter()
        .all(|o| o.depends_on_sales == vec!["518880".to_string()]));
    assert!(plan.estimated_cash_after.unwrap() >= 0.0);
    assert_eq!(plan.portfolio.as_ref().unwrap().positions[0].quantity, 500);
}

#[test]
fn sellability_and_small_cash_block_buys_without_negative_cash() {
    let held = vec![json!({"symbol": "518880", "quantity": 500, "available_quantity": 50})];
    let p = portfolio(0.0, held, json!({}));
    let plan = build_plan(
        &allocation(json!({})),
        Some(&p),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    assert!(plan.orders.is_empty());
    assert_eq!(plan.estimated_cash_after, Some(0.0));
    assert!(plan.warnings.iter().any(|w| w.contains("可卖量")));
}

#[test]
fn odd_lot_full_sale_and_minimum_commission() {
    let held = vec![json!({"symbol": "518880", "quantity": 155, "available_quantity": 155})];
    let p = portfolio(0.0, held, json!({}));
    let plan = build_plan(
        &allocation(json!({})),
        Some(&p),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(plan.orders[0].quantity, 155);
    assert_eq!(plan.orders[0].estimated_fee, 5.0);
    assert!(plan
        .orders
        .iter()
        .filter(|o| o.side == qagent_planning::Side::Buy)
        .all(|o| o.quantity % 100 == 0));
}

#[test]
fn outside_pool_is_not_sold_or_counted_as_strategy_equity() {
    let held = vec![json!({"symbol": "600000", "quantity": 90000, "available_quantity": 90000})];
    let p = portfolio(10000.0, held.clone(), json!({}));
    let plan = build_plan(
        &allocation(json!({})),
        Some(&p),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(plan.equity, Some(10000.0));
    assert_eq!(plan.unmanaged_positions.as_ref().unwrap().len(), 1);
    assert_eq!(
        plan.unmanaged_positions.as_ref().unwrap()[0].symbol,
        "600000"
    );
    assert!(!plan.orders.iter().any(|o| o.symbol == "600000"));
}

#[test]
fn weekday_wait_does_not_fetch_quotes() {
    let mut market = FakeMarket {
        allocation: Some(allocation(json!({}))),
        quotes: None,
        calls: Vec::new(),
    };
    let day_after = at("2026-09-22T10:00:00+08:00");
    let plan = plan_rebalance(
        Some(&default_portfolio()),
        Some(&allocation(json!({"action": "wait"}))),
        Some(&day_after),
        &mut market,
    )
    .unwrap();
    assert_eq!(plan.action, PlanAction::Wait);
    assert!(plan.orders.is_empty());
    assert_eq!(plan.status, PlanStatus::NeedsInput); // stale snapshot is never reused
    assert!(
        market.calls.is_empty(),
        "wait day must fetch nothing: {:?}",
        market.calls
    );
}

#[test]
fn close_expiration_applies_even_without_portfolio() {
    let plan = build_plan(
        &allocation(json!({})),
        None,
        None,
        Some(&at("2026-09-21T15:00:00+08:00")),
    )
    .unwrap();
    assert_eq!(plan.status, PlanStatus::Expired);
    assert_eq!(plan.action, PlanAction::Wait);
}

#[test]
fn incomplete_pool_is_not_a_cash_signal() {
    let plan = build_plan(
        &allocation(json!({"status": "data_blocked", "target_weights": {}, "cash_weight": null})),
        None,
        None,
        Some(&now()),
    )
    .unwrap();
    assert_eq!(plan.action, PlanAction::DataBlocked);
    assert!(plan.target_weights.is_empty());
    assert!(plan.to_python_json().contains("\"target_weights\":{}"));
}

#[test]
fn missing_stale_future_invalid_quote_blocks_quantities() {
    let stale = default_quotes_at(at("2026-09-21T09:54:00+08:00")); // 6 minutes old
    let future = default_quotes_at(at("2026-09-21T10:02:00+08:00"));
    let null_price = quotes_at(now(), json!({"510300": null, "510500": 10, "518880": 10}));
    let empty = QuoteBook::default();
    for quotes in [stale, future, null_price, empty] {
        let plan = build_plan(
            &allocation(json!({})),
            Some(&default_portfolio()),
            Some(&quotes),
            Some(&now()),
        )
        .unwrap();
        assert_eq!(plan.status, PlanStatus::QuotesBlocked);
        assert!(plan.orders.is_empty());
        assert!(!plan.target_weights.is_empty());
    }
}

#[test]
fn old_portfolio_is_not_reused_as_current() {
    let p = portfolio(
        10000.0,
        vec![],
        json!({"as_of": "2026-09-20T10:00:00+08:00"}),
    );
    let plan = build_plan(
        &allocation(json!({})),
        Some(&p),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(plan.status, PlanStatus::NeedsInput);
    assert!(plan.orders.is_empty());
}

#[test]
fn portfolio_validation_rejects_guessed_or_bad_fields() {
    let cases: Vec<Value> = vec![
        json!({"cash": true, "positions": []}),
        json!({"cash": {"$num": "NaN"}, "positions": []}),
        json!({"cash": 1, "positions": [], "shell": "x"}),
        json!({"cash": 1, "positions": [{"symbol": "510300", "quantity": 100}]}),
        json!({"cash": 1, "positions": [{"symbol": "510300", "quantity": 100, "available_quantity": 101}]}),
        json!({"cash": 1, "positions": [], "as_of": "2026-09-21T10:00:00"}),
    ];
    for value in cases {
        let error = validate_portfolio(&value, Some(&now())).unwrap_err();
        assert_eq!(
            error.kind(),
            qagent_planning::ErrorKind::ValueError,
            "{}",
            value
        );
    }
    let error = parse_portfolio("not json", Some(&now())).unwrap_err();
    assert_eq!(
        error.text(),
        r#"ValueError: 请输入 JSON，例如 {"cash":10000,"positions":[]}"#
    );
}

#[test]
fn expensive_fees_cannot_make_cash_negative() {
    let p = portfolio(1100.0, vec![], json!({"min_fee": 900}));
    let plan = build_plan(
        &allocation(json!({})),
        Some(&p),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    assert!(plan.orders.is_empty());
    assert_eq!(plan.estimated_cash_after, Some(1100.0));
}

#[test]
fn signal_snapshot_is_stored_once_and_not_sent_as_context() {
    let raw = json!({"prices": [[1, 2, 3]], "calendar": ["2026-09-18"]});
    let alloc = allocation(json!({"_snapshot": raw.clone()}));
    let mut market = FakeMarket::default();
    let plan = plan_rebalance(None, Some(&alloc), Some(&now()), &mut market).unwrap();
    assert!(market.calls.is_empty());
    let mut store = FakeStore::default();
    let mut plan = plan;
    let plan_id = persist_plan(&mut store, &mut plan).unwrap();
    assert_eq!(plan_id, plan.plan_id);
    assert!(!plan.to_python_json().contains("\"_snapshot\""));
    assert_eq!(store.saved, vec![raw.clone()]);
    assert_eq!(plan.snapshot_id.as_str(), Some(plan_id_hex(&raw).as_str()));
    // Persisting the already-persisted plan is a no-op and yields the same plan.
    let json_once = plan.to_python_json();
    let mut copy = plan.clone();
    persist_plan(&mut store, &mut copy).unwrap();
    assert_eq!(store.saved.len(), 1);
    assert_eq!(copy.to_python_json(), json_once);
}

fn plan_id_hex(snapshot: &Value) -> String {
    let canonical = Out::from_value(snapshot).to_canonical_json().unwrap();
    sha256_hex(canonical.as_bytes())
}

#[test]
fn review_is_price_only_and_no_reference_is_not_reconstructed() {
    let plan = build_plan(
        &allocation(json!({})),
        Some(&default_portfolio()),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    let later = at("2026-09-21T10:02:00+08:00");
    let mut archive = FakeArchive {
        plans: vec![ArchivedPlan::from_plan(&plan)],
        calls: 0,
    };
    let mut market = FakeMarket {
        quotes: Some(quotes_at(
            later,
            json!({"510300": 11, "510500": 9, "518880": 10}),
        )),
        ..FakeMarket::default()
    };
    let review = review_plan(&mut archive, "run-1", Some(&later), &mut market).unwrap();
    assert_eq!(review.status, ReviewStatus::Success);
    assert_eq!(review.run_id, "run-1");
    assert_eq!(review.plan_id.as_deref(), Some(plan.plan_id.as_str()));
    assert_eq!(review.original_action.as_deref(), Some("rebalance"));
    assert_eq!(review.data.len(), 2);
    assert!((review.data[0].price_change - 0.1).abs() < 1e-12);
    assert!((review.data[1].price_change + 0.1).abs() < 1e-12);
    assert!(review.note.contains("未确认"));
    assert!(!review.note.contains("收益，")); // wording: ...不代表真实持仓或收益。
    assert_eq!(review.source.as_deref(), Some("synthetic raw quotes"));
    assert_eq!(archive.calls, 1);
    assert_eq!(market.calls, vec!["quotes:510300,510500"]);

    // A plan without reference prices is "no_reference" and never triggers a quote fetch.
    let no_ref = build_plan(&allocation(json!({})), None, None, Some(&now())).unwrap();
    let mut archive2 = FakeArchive {
        plans: vec![ArchivedPlan::from_plan(&no_ref)],
        calls: 0,
    };
    let mut market2 = FakeMarket::default();
    let review2 = review_plan(&mut archive2, "run-2", Some(&later), &mut market2).unwrap();
    assert_eq!(review2.status, ReviewStatus::NoReference);
    assert!(review2.data.is_empty());
    assert!(market2.calls.is_empty());

    // Missing archive → ValueError with the original text.
    let mut empty = FakeArchive {
        plans: vec![],
        calls: 0,
    };
    let error = review_plan(&mut empty, "run-3", Some(&later), &mut market2).unwrap_err();
    assert_eq!(error.text(), "ValueError: 该运行没有已留档的行动方案");
}

#[test]
fn review_after_close_uses_timestamped_available_prices() {
    let plan = build_plan(
        &allocation(json!({})),
        Some(&default_portfolio()),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    let close = at("2026-09-21T15:00:00+08:00");
    let mut archive = FakeArchive {
        plans: vec![ArchivedPlan::from_plan(&plan)],
        calls: 0,
    };
    let mut market = FakeMarket {
        quotes: Some(quotes_at(
            close,
            json!({"510300": 10, "510500": 10, "518880": 10}),
        )),
        ..FakeMarket::default()
    };
    let review = review_plan(
        &mut archive,
        "original",
        Some(&at("2026-09-21T18:00:00+08:00")),
        &mut market,
    )
    .unwrap();
    assert_eq!(review.status, ReviewStatus::Success);
    assert!(review
        .data
        .iter()
        .all(|r| r.quote_time == close.isoformat()));
}

#[test]
fn numeric_boundaries_weights_cash_lots_and_signed_zero() {
    // Invalid weights: exact ValueError text.
    for weights in [
        json!({}),
        json!({"51030": 0.5}),
        json!({"510300": -0.1}),
        json!({"510300": 1.5}),
        json!({"510300": 0.6, "510500": 0.5}),
        json!({"510300": "0.5"}),
        json!({"510300": {"$num": "NaN"}}),
    ] {
        let err = build_plan(
            &allocation(json!({"target_weights": weights})),
            None,
            None,
            Some(&now()),
        )
        .unwrap_err();
        assert_eq!(err.text(), "ValueError: 非法目标权重", "weights {weights}");
    }
    // Missing target_weights on a successful allocation is a KeyError before any plan.
    let err = build_plan(
        &allocation(json!({"target_weights": null})),
        None,
        None,
        Some(&now()),
    )
    .unwrap_err();
    // null is falsy in Python -> 非法目标权重 (not KeyError); absence is the KeyError.
    assert_eq!(err.text(), "ValueError: 非法目标权重");
    let mut raw = json!({"status": "success"});
    raw.as_object_mut().unwrap().remove("target_weights");
    let alloc = Allocation::from_value(&raw).unwrap();
    let err = build_plan(&alloc, None, None, Some(&now())).unwrap_err();
    assert_eq!(err.text(), "KeyError: 'target_weights'");

    // Zero cash and no holdings -> needs_input.
    let plan = build_plan(
        &allocation(json!({})),
        Some(&portfolio_min(0.0, vec![])),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(plan.status, PlanStatus::NeedsInput);
    assert_eq!(
        plan.reason,
        "本策略可用权益为零，请提供可用现金或受管持仓。"
    );

    // Exact-budget buy: 100 shares at 10 + 5 fee == 1005 cash; one cent less blocks the buy.
    let exact = build_plan(
        &allocation(json!({"target_weights": {"510300": 1.0}})),
        Some(&portfolio_min(1005.0, vec![])),
        Some(&quotes_at(now(), json!({"510300": 10}))),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(exact.orders.len(), 1);
    assert_eq!(exact.orders[0].quantity, 100);
    assert_eq!(exact.estimated_cash_after, Some(0.0));
    let short = build_plan(
        &allocation(json!({"target_weights": {"510300": 1.0}})),
        Some(&portfolio_min(1004.99, vec![])),
        Some(&quotes_at(now(), json!({"510300": 10}))),
        Some(&now()),
    )
    .unwrap();
    assert!(short.orders.is_empty());
    assert_eq!(short.action, PlanAction::Hold);
    assert!(short
        .warnings
        .iter()
        .any(|w| w.contains("费用、现金或现金保留比例限制")));

    // Signed zero: cash -0.0 flows into the float fields as -0.0, and the hash sees "-0.0".
    let held = vec![json!({"symbol": "510300", "quantity": 100, "available_quantity": 100})];
    let p = validate_portfolio(
        &json!({"cash": -0.0, "positions": held, "as_of": now().isoformat()}),
        Some(&now()),
    )
    .unwrap();
    let plan = build_plan(
        &allocation(json!({"target_weights": {"510300": 1.0, "518880": 0.0}, "cash_weight": 0.0})),
        Some(&p),
        Some(&quotes_at(
            now(),
            json!({"510300": 10, "510500": 10, "518880": 10}),
        )),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(plan.action, PlanAction::Hold);
    assert!(plan.cash_before.unwrap().is_sign_negative());
    assert!(plan
        .cash_after_conditional_sales
        .unwrap()
        .is_sign_negative());
    assert!(plan.estimated_cash_after.unwrap().is_sign_negative());
    let text = plan.to_python_json();
    assert!(text.contains("\"cash_before\":-0.0"));
    assert!(text.contains("\"cash_after_conditional_sales\":-0.0"));
    assert!(text.contains("\"estimated_cash_after\":-0.0"));
    assert!(text.contains("\"estimated_fees\":0"));
}

#[test]
fn int_float_weights_and_ten_buy_neumaier_fee_sum() {
    // Int weight 1 vs float 1.0 stay distinct in the plan JSON and hash.
    let int_plan = build_plan(
        &allocation(json!({"target_weights": {"510300": 1}, "cash_weight": 0})),
        Some(&default_portfolio()),
        Some(&quotes_at(now(), json!({"510300": 10}))),
        Some(&now()),
    )
    .unwrap();
    let float_plan = build_plan(
        &allocation(json!({"target_weights": {"510300": 1.0}, "cash_weight": 0.0})),
        Some(&default_portfolio()),
        Some(&quotes_at(now(), json!({"510300": 10}))),
        Some(&now()),
    )
    .unwrap();
    let int_json = int_plan.to_python_json();
    let float_json = float_plan.to_python_json();
    assert!(int_json.contains("\"target_weights\":{\"510300\":1}"));
    assert!(int_json.contains("\"target_weight\":1,"));
    assert!(float_json.contains("\"target_weights\":{\"510300\":1.0}"));
    assert!(int_plan.plan_id != float_plan.plan_id);

    // Ten buys with fee 0.10 each: 3.12 sum() is Neumaier 1.0, naive float sum would be
    // 0.9999999999999999.
    let symbols = [
        "510300", "510500", "518880", "159915", "588000", "512480", "512880", "513100", "513500",
        "511260",
    ];
    let weights: serde_json::Map<String, Value> = symbols
        .iter()
        .map(|s| (s.to_string(), json!(0.04)))
        .collect();
    let prices: serde_json::Map<String, Value> =
        symbols.iter().map(|s| (s.to_string(), json!(8))).collect();
    let plan = build_plan(
        &allocation(
            json!({"target_weights": Value::Object(weights), "cash_weight": 0.6, "data": []}),
        ),
        Some(&portfolio(
            39000.0,
            vec![],
            json!({"fee_bps": 1.25, "min_fee": 0}),
        )),
        Some(&quotes_at(now(), Value::Object(prices))),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(plan.orders.len(), 10);
    assert!(plan.orders.iter().all(|o| o.estimated_fee == 0.1));
    assert_eq!(plan.estimated_fees, Some(Number::Float(1.0)));
}

#[test]
fn quote_time_rules_offsets_and_future_guards() {
    // Same instant with +00:00 offset: canonical quote_time keeps the quote's offset, and the
    // valid_until min() tie goes to the first candidate (the quote's +00:00 offset).
    let plan = build_plan(
        &allocation(json!({})),
        Some(&default_portfolio()),
        Some(&default_quotes_at(at("2026-09-21T02:00:00+00:00"))),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(
        plan.reference_prices[0].1.quote_time,
        "2026-09-21T02:00:00+00:00"
    );
    assert_eq!(
        plan.valid_until.as_deref(),
        Some("2026-09-21T02:05:00+00:00")
    );

    // Exactly 300 s old is stale; 60 s in the future is accepted; 61 s is rejected.
    let at_300 = build_plan(
        &allocation(json!({})),
        Some(&default_portfolio()),
        Some(&default_quotes_at(at("2026-09-21T09:55:00+08:00"))),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(at_300.status, PlanStatus::QuotesBlocked);
    let at_future_60 = build_plan(
        &allocation(json!({})),
        Some(&default_portfolio()),
        Some(&default_quotes_at(at("2026-09-21T10:01:00+08:00"))),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(at_future_60.status, PlanStatus::PlanReady);
    let at_future_61 = build_plan(
        &allocation(json!({})),
        Some(&default_portfolio()),
        Some(&default_quotes_at(at("2026-09-21T10:01:01+08:00"))),
        Some(&now()),
    )
    .unwrap();
    assert_eq!(at_future_61.status, PlanStatus::QuotesBlocked);

    // A quote whose own date is the previous day but whose market-timezone date is today.
    let early_now = at("2026-09-21T00:30:00+08:00");
    let p = validate_portfolio(
        &json!({"cash": 10000, "positions": [], "as_of": early_now.isoformat()}),
        Some(&early_now),
    )
    .unwrap();
    let plan = build_plan(
        &allocation(json!({"execution_date": "2026-09-21"})),
        Some(&p),
        Some(&quotes_at(
            at("2026-09-20T16:30:00+00:00"),
            json!({"510300": 10, "510500": 10, "518880": 10}),
        )),
        Some(&early_now),
    )
    .unwrap();
    assert_eq!(plan.status, PlanStatus::PlanReady);
}

#[test]
fn plan_rebalance_dependency_injection_behaviour() {
    // Allocation fetched when not supplied; quotes fetched only for needed symbols.
    let mut market = FakeMarket {
        allocation: Some(allocation(json!({}))),
        quotes: Some(default_quotes()),
        calls: vec![],
    };
    let plan = plan_rebalance(None, None, Some(&now()), &mut market).unwrap();
    // With no portfolio the original fetches the allocation but never quotes.
    assert_eq!(
        market.calls,
        vec!["etf_allocation:2026-09-21T10:00:00+08:00".to_string()]
    );
    assert_eq!(plan.status, PlanStatus::AllocationReady);

    // Recoverable quote errors (ValueError/TimeoutError) become quotes_blocked with no provider
    // message leaking into the plan; other errors propagate.
    for (kind, expected_status) in [
        (
            qagent_planning::ErrorKind::ValueError,
            PlanStatus::QuotesBlocked,
        ),
        (
            qagent_planning::ErrorKind::TimeoutError,
            PlanStatus::QuotesBlocked,
        ),
    ] {
        let mut market = ErrMarket::new(kind, "provider down");
        let plan = plan_rebalance(
            Some(&default_portfolio()),
            Some(&allocation(json!({}))),
            Some(&now()),
            &mut market,
        )
        .unwrap();
        assert_eq!(plan.status, expected_status);
        assert!(plan.warnings.iter().all(|w| !w.contains("provider down")));
    }
    let mut market = ErrMarket::new(qagent_planning::ErrorKind::RuntimeError, "boom");
    let err = plan_rebalance(
        Some(&default_portfolio()),
        Some(&allocation(json!({}))),
        Some(&now()),
        &mut market,
    )
    .unwrap_err();
    assert_eq!(err.text(), "RuntimeError: boom");

    // A stale snapshot still fetches quotes (the original fetches before validating as_of).
    let mut market = FakeMarket {
        allocation: Some(allocation(json!({}))),
        quotes: Some(default_quotes()),
        calls: vec![],
    };
    let stale = portfolio(
        10000.0,
        vec![],
        json!({"as_of": "2026-09-20T10:00:00+08:00"}),
    );
    let plan = plan_rebalance(
        Some(&stale),
        Some(&allocation(json!({}))),
        Some(&now()),
        &mut market,
    )
    .unwrap();
    assert_eq!(plan.status, PlanStatus::NeedsInput);
    assert_eq!(market.calls, vec!["quotes:510300,510500".to_string()]);
}

struct ErrMarket {
    kind: qagent_planning::ErrorKind,
    message: String,
    calls: Vec<String>,
}

impl ErrMarket {
    fn new(kind: qagent_planning::ErrorKind, message: &str) -> Self {
        ErrMarket {
            kind,
            message: message.to_string(),
            calls: vec![],
        }
    }
}

impl AllocationProvider for ErrMarket {
    fn etf_allocation(&mut self, _now: Option<&MarketTime>) -> Result<Allocation, PlanningError> {
        self.calls.push("etf_allocation".into());
        Err(PlanningError::value("not expected"))
    }
}

impl QuoteProvider for ErrMarket {
    fn quotes(&mut self, symbols: &[String]) -> Result<QuoteBook, PlanningError> {
        self.calls.push(format!("quotes:{}", symbols.join(",")));
        Err(PlanningError::new(self.kind, self.message.clone()))
    }
}

#[test]
fn render_output_is_exact_for_each_action() {
    let no_portfolio = build_plan(&allocation(json!({})), None, None, Some(&now())).unwrap();
    let text = render_plan(&no_portfolio).unwrap();
    assert_eq!(
        text,
        "## 建议：按策略调仓\n\n本次为策略调仓日。\n\n信号日：2026-09-18 · 本次执行日：2026-09-21 · 下次检查：2026-09-28\n\n状态：allocation_ready · 策略：etf_momentum_60_2_weekly v1 · 未执行\n\n| 标的 | 目标比例 |\n| --- | ---: |\n| 510300 | 49.5% |\n| 510500 | 49.5% |\n| 现金 | 1.0% |\n\n\n信号来源：synthetic daily bars；快照：`fixture`。\n\n- 已有目标权重；计算份额差额需要 /portfolio 输入现金和持仓。\n"
    );
    let plan = build_plan(
        &allocation(json!({})),
        Some(&default_portfolio()),
        Some(&default_quotes()),
        Some(&now()),
    )
    .unwrap();
    let text = render_plan(&plan).unwrap();
    assert!(text.contains("- 买入 510300：400 份，参考价 10.000，估算费用 5.00 元。"));
    assert!(text.contains("条件全部成立时预计余款：1990.00 元；合计估算费用：10.00 元。"));
    assert!(text.contains("费用假设：单边 5bp，每笔最低 5 元；请按券商费用核对。"));
    assert!(text.contains("实价来源：synthetic raw quotes；各参考时间保存在本次方案记录。"));
    // Mismatched cash_weight for formatting yields Python's TypeError text.
    let mut broken: Plan = no_portfolio.clone();
    broken.cash_weight = Value::Null;
    let err = render_plan(&broken).unwrap_err();
    assert_eq!(
        err.text(),
        "TypeError: unsupported format string passed to NoneType.__format__"
    );
}
