//! Direct Rust API tests: the scenarios of `tests/test_backtest.py` plus boundary cases
//! (cost levels, 70/30 split, snapshot hash by store presence, failed-experiment records,
//! missing/corrupt history, partial fills, NaN targets, qagent-data provider wiring).
//! Fixture/golden parity lives in `tests/golden.rs` and `tests/differential.py`.

use std::cell::RefCell;
use std::collections::BTreeMap;

use jiff::civil::Date;
use jiff::Span;

use qagent_backtest::{
    run_backtest, simulate, split_index, BacktestError, BacktestProvider, BacktestRequest,
    ExperimentStore, History, Json, MarketDataProvider, MemoryStore, PyNumber, SimMetrics,
    StoreContext,
};
use qagent_core::{
    rotation_targets, CalendarInput, DailyFrame, FrameInput, PyValue, RawDateFrame, RawIndex,
    SymbolFrame, TradingCalendar,
};
use qagent_data::time::{date_to_days, days_to_date, parse_py_date};
use qagent_data::{DataError, HistoryAttrs, HistoryFrame, MarketData, PyDateTime, QuotesResult};

const OHLCV: [&str; 5] = ["Open", "High", "Low", "Close", "Volume"];
const STORE_SNAPSHOT_ID: &str = "307fd393074ca19d07a1ef27353929a89f4341c2785336a4c452c7c1aadace91";
const NO_STORE_SNAPSHOT_ID: &str =
    "2b6c3dfc962b7395c4052c9a9e840bafcea7a4d65702c8629f062929e4bf335e";

type HistoryCorruption = Box<dyn Fn(&mut Vec<Vec<f64>>, &mut Vec<Date>)>;

fn date(text: &str) -> Date {
    parse_py_date(text).expect("valid date")
}

fn d(year: i16, month: i8, day: i8) -> Date {
    Date::new(year, month, day).expect("valid date")
}

fn bdays(start: Date, end: Date) -> Vec<Date> {
    let mut out = Vec::new();
    let mut current = start;
    while current <= end {
        if current.weekday().to_monday_zero_offset() < 5 {
            out.push(current);
        }
        current = current
            .checked_add(Span::new().days(1))
            .expect("date in range");
    }
    out
}

fn symbol_frame(dates: &[Date], columns: &[&str], values: Vec<Vec<f64>>) -> SymbolFrame {
    SymbolFrame::from_dates(
        dates.iter().copied(),
        columns.iter().map(|name| (*name).to_string()).collect(),
        values,
    )
    .expect("symbol frame")
}

fn history(dates: &[Date], rows: Vec<Vec<f64>>, attrs: Vec<(String, Json)>) -> History {
    let raw = RawDateFrame::new(
        RawIndex::from_dates(dates.iter().copied()),
        OHLCV.iter().map(|name| (*name).to_string()).collect(),
        rows,
    )
    .expect("raw frame");
    History {
        frame: FrameInput::DataFrame(raw),
        attrs,
    }
}

fn linear_rows(dates: &[Date]) -> Vec<Vec<f64>> {
    (0..dates.len())
        .map(|index| {
            let value = 10.0 + index as f64 * 0.01;
            vec![value, value + 0.1, value - 0.1, value, 1000.0]
        })
        .collect()
}

fn linear_history(dates: &[Date]) -> History {
    history(dates, linear_rows(dates), Vec::new())
}

struct TestProvider {
    today: Date,
    calendar: Result<Vec<Date>, BacktestError>,
    histories: BTreeMap<String, Result<History, BacktestError>>,
    calls: RefCell<Vec<String>>,
}

impl TestProvider {
    fn new(today: Date, calendar: Vec<Date>) -> Self {
        Self {
            today,
            calendar: Ok(calendar),
            histories: BTreeMap::new(),
            calls: RefCell::new(Vec::new()),
        }
    }

    fn with_linear(&mut self, symbols: &[&str], dates: &[Date]) -> &mut Self {
        for symbol in symbols {
            self.histories
                .insert((*symbol).to_string(), Ok(linear_history(dates)));
        }
        self
    }
}

impl BacktestProvider for TestProvider {
    fn market_today(&self) -> Date {
        self.today
    }

    fn get_calendar(&self) -> Result<CalendarInput, BacktestError> {
        self.calls.borrow_mut().push("get_calendar".to_string());
        match &self.calendar {
            Ok(dates) => Ok(CalendarInput::from_dates(dates.iter().copied())),
            Err(error) => Err(error.clone()),
        }
    }

    fn get_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<History, BacktestError> {
        self.calls
            .borrow_mut()
            .push(format!("{symbol}|{start}|{end}|{adjust}"));
        match self.histories.get(symbol) {
            Some(Ok(history)) => Ok(history.clone()),
            Some(Err(error)) => Err(error.clone()),
            None => Err(BacktestError::value(format!(
                "fixture: no history for {symbol}"
            ))),
        }
    }
}

fn expected_dates(
    calendar: &[Date],
    start: &str,
    end: &str,
    lookback: i64,
    today: Date,
) -> Vec<Date> {
    let first = date(start);
    let last_raw = date(end);
    let yesterday = days_to_date(date_to_days(today) - 1).expect("yesterday");
    let last = if last_raw <= yesterday {
        last_raw
    } else {
        yesterday
    };
    let evaluation: Vec<Date> = calendar
        .iter()
        .copied()
        .filter(|day| *day >= first && *day <= last)
        .collect();
    let position = calendar
        .iter()
        .position(|day| *day == evaluation[0])
        .expect("position");
    let end_position = calendar
        .iter()
        .position(|day| *day == *evaluation.last().expect("non-empty"))
        .expect("end position");
    calendar[position - lookback as usize - 1..=end_position].to_vec()
}

fn public_request() -> BacktestRequest {
    BacktestRequest::new(
        vec!["510300".to_string(), "510500".to_string()],
        "2024-01-01",
        "2024-01-31",
    )
    .with_lookback(20)
    .with_rebalance("daily")
}

fn public_setup() -> (Vec<Date>, TestProvider) {
    let calendar = bdays(d(2023, 10, 1), d(2024, 3, 1));
    let today = d(2024, 2, 1);
    let expected = expected_dates(&calendar, "2024-01-01", "2024-01-31", 20, today);
    let mut provider = TestProvider::new(today, calendar);
    provider.with_linear(&["510300", "510500"], &expected);
    (expected, provider)
}

fn value<'a>(json: &'a Json, path: &[&str]) -> &'a Json {
    let mut current = json;
    for key in path {
        current = current
            .get(key)
            .unwrap_or_else(|| panic!("missing key `{key}` in path {path:?}"));
    }
    current
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * (1.0 + a.abs().max(b.abs()))
}

// ---------------------------------------------------------------------------------------
// Original tests/test_backtest.py scenarios (1-4: simulate / rotation_targets)
// ---------------------------------------------------------------------------------------

#[test]
fn shared_cash_next_open_sell_before_buy_and_cost() {
    let days = vec![d(2024, 1, 1), d(2024, 1, 2), d(2024, 1, 3), d(2024, 1, 4)];
    let close_frame = symbol_frame(&days, &["a", "b"], vec![vec![10.0, 10.0]; 4]);
    let targets = symbol_frame(
        &days,
        &["a", "b"],
        vec![
            vec![f64::NAN, f64::NAN],
            vec![0.99, 0.0],
            vec![0.0, 0.99],
            vec![0.0, 0.0],
        ],
    );
    let (metrics, detail) = simulate(
        &close_frame,
        &close_frame,
        &targets,
        &PyNumber::int(100),
        0.0005,
    )
    .expect("simulate");
    assert!(close(detail.orders[0].quantity, 9.9));
    assert!(close(detail.daily[0].cash, 0.9505));
    assert_eq!(
        detail
            .orders
            .iter()
            .map(|order| order.side.as_str())
            .collect::<Vec<_>>(),
        vec!["buy", "sell", "buy", "sell"]
    );
    assert_eq!(detail.orders[0].date, "2024-01-02");
    assert!(close(metrics.final_equity, 100.0 - metrics.cost));
    assert!(detail.daily.iter().all(|day| day.cash >= 0.0));
    assert_eq!(metrics.order_count, 4);
    assert_eq!(metrics.partial_days, 0);
    assert_eq!(
        metrics.turnover_definition,
        "sum absolute traded notional / mean daily equity"
    );
    // Exact Python golden values for this scenario (golden line `sim_shared_...`).
    assert_eq!(metrics.final_equity, 99.80204900500001);
    assert_eq!(metrics.cost, 0.19795099500000002);
    assert_eq!(metrics.turnover, 3.96425174095728);
}

#[test]
fn gap_uses_prior_close_quantity_and_partial_fill() {
    let days = vec![d(2024, 1, 1), d(2024, 1, 2)];
    let close_frame = symbol_frame(&days, &["a", "b"], vec![vec![10.0, 10.0], vec![20.0, 10.0]]);
    let targets = symbol_frame(
        &days,
        &["a", "b"],
        vec![vec![f64::NAN, f64::NAN], vec![0.99, 0.0]],
    );
    let (metrics, detail) = simulate(
        &close_frame,
        &close_frame,
        &targets,
        &PyNumber::int(100),
        0.001,
    )
    .expect("simulate");
    let quantities = detail.daily[0].target_quantities.as_ref().expect("targets");
    assert!(close(quantities[0].1, 9.9));
    assert!(close(detail.orders[0].quantity, 100.0 / 20.0 / 1.001));
    assert!(detail.daily[0].partial_or_unfilled);
    assert!(close(metrics.final_equity, 100.0 / 1.001));
    assert_eq!(metrics.order_count, 1);
    assert_eq!(metrics.partial_days, 1);
}

#[test]
fn signals_no_future_leak_short_week_and_negative() {
    let mut calendar = bdays(d(2024, 1, 1), d(2024, 1, 31));
    calendar.retain(|day| *day != d(2024, 1, 5));
    calendar.truncate(12);
    let close_values: Vec<Vec<f64>> = (0..calendar.len())
        .map(|row| vec![10.0 + row as f64, 10.0 + row as f64])
        .collect();
    let close_frame = symbol_frame(&calendar, &["a", "b"], close_values);
    let input = CalendarInput::from_dates(calendar.iter().copied());
    let targets = rotation_targets(
        &close_frame,
        &input,
        &PyValue::int(1),
        &PyValue::int(1),
        &PyValue::string("weekly"),
    )
    .expect("targets");
    let row = calendar
        .iter()
        .position(|day| *day == d(2024, 1, 8))
        .expect("row");
    assert_eq!(targets.values()[row], vec![0.99, 0.0]);

    // Future changes do not alter earlier target rows.
    let changed_values: Vec<Vec<f64>> = close_frame
        .values()
        .iter()
        .enumerate()
        .map(|(index, row)| {
            if index >= 6 {
                row.iter().map(|value| value * 10.0).collect()
            } else {
                row.clone()
            }
        })
        .collect();
    let changed = symbol_frame(&calendar, &["a", "b"], changed_values);
    let changed_targets = rotation_targets(
        &changed,
        &input,
        &PyValue::int(1),
        &PyValue::int(1),
        &PyValue::string("weekly"),
    )
    .expect("targets");
    for (left, right) in targets.values()[..7]
        .iter()
        .flatten()
        .zip(changed_targets.values()[..7].iter().flatten())
    {
        assert!(
            left == right || (left.is_nan() && right.is_nan()),
            "future change leaked into earlier target rows"
        );
    }

    let negative_values: Vec<Vec<f64>> = close_frame
        .values()
        .iter()
        .map(|row| row.iter().map(|value| 100.0 - value).collect())
        .collect();
    let negative = symbol_frame(&calendar, &["a", "b"], negative_values);
    let negative_targets = rotation_targets(
        &negative,
        &input,
        &PyValue::int(1),
        &PyValue::int(2),
        &PyValue::string("daily"),
    )
    .expect("targets");
    let sum: f64 = negative_targets.values()[2..]
        .iter()
        .flat_map(|row| row.iter())
        .sum();
    assert_eq!(sum, 0.0);

    let one_positive_values: Vec<Vec<f64>> = close_frame
        .values()
        .iter()
        .map(|row| vec![row[0], 100.0 - row[1]])
        .collect();
    let one_positive = symbol_frame(&calendar, &["a", "b"], one_positive_values);
    let one_positive_targets = rotation_targets(
        &one_positive,
        &input,
        &PyValue::int(1),
        &PyValue::int(2),
        &PyValue::string("daily"),
    )
    .expect("targets");
    let row_sum: f64 = one_positive_targets.values()[2].iter().sum();
    assert_eq!(row_sum, 0.495);
}

#[test]
fn supported_lookbacks_share_code_tie_break_and_fixed_slots() {
    let calendar = bdays(d(2023, 12, 1), d(2024, 6, 30));
    let calendar = &calendar[..140];
    let close_values: Vec<Vec<f64>> = (0..calendar.len())
        .map(|row| vec![10.0 + row as f64, 10.0 + row as f64])
        .collect();
    let close_frame = symbol_frame(calendar, &["510500", "510300"], close_values);
    let input = CalendarInput::from_dates(calendar.iter().copied());
    for lookback in [20i64, 60, 120] {
        let targets = rotation_targets(
            &close_frame,
            &input,
            &PyValue::int(lookback),
            &PyValue::int(1),
            &PyValue::string("daily"),
        )
        .expect("targets");
        let row = lookback as usize + 1;
        assert_eq!(
            targets.values()[row],
            vec![0.0, 0.99],
            "lookback {lookback}"
        );
    }
}

// ---------------------------------------------------------------------------------------
// Original test 5: public run, 70/30 split, snapshots, repeat holdout
// ---------------------------------------------------------------------------------------

#[test]
fn public_run_splits_snapshots_and_repeat_holdout() {
    let (expected, provider) = public_setup();
    let request = public_request();
    let mut store = MemoryStore::new();

    let first = run_backtest(
        &provider,
        &request,
        Some(StoreContext {
            store: &mut store,
            run_id: "run-1",
        }),
    )
    .expect("first run");
    let second = run_backtest(
        &provider,
        &request,
        Some(StoreContext {
            store: &mut store,
            run_id: "run-1",
        }),
    )
    .expect("second run");

    assert_eq!(
        value(&first, &["holdout_previously_viewed"]),
        &Json::Bool(false)
    );
    assert_eq!(
        value(&second, &["holdout_previously_viewed"]),
        &Json::Bool(true)
    );
    assert_eq!(
        value(&first, &["snapshot_id"]),
        value(&second, &["snapshot_id"])
    );
    assert_eq!(
        value(&first, &["snapshot_id"]),
        &Json::str(STORE_SNAPSHOT_ID)
    );
    assert_eq!(value(&first, &["holdout_start"]), &Json::str("2024-01-23"));
    assert_eq!(value(&first, &["holdout_end"]), &Json::str("2024-01-31"));
    assert_eq!(store.experiments().len(), 2);
    assert_eq!(store.experiments()[0].status, "completed");
    assert_eq!(store.experiments()[1].status, "completed");
    assert!(!store.experiments()[0].holdout_previously_viewed);
    assert!(store.experiments()[1].holdout_previously_viewed);
    // The snapshot stored by the store is the compact canonical JSON hashing to snapshot_id.
    let payload = store
        .snapshot_payload(STORE_SNAPSHOT_ID)
        .expect("stored snapshot");
    assert_eq!(
        qagent_backtest::json::sha256_hex(payload),
        STORE_SNAPSHOT_ID
    );
    // Stored result is the sorted-key JSON round-trip; the no-store result keeps insertion order.
    assert_eq!(
        first
            .as_object()
            .expect("object")
            .first()
            .map(|(key, _)| key.as_str()),
        Some("details")
    );

    // Same inputs without a store: default-separator hash differs from the store hash.
    let no_store = run_backtest(&provider, &request, None).expect("no-store run");
    assert_eq!(
        value(&no_store, &["snapshot_id"]),
        &Json::str(NO_STORE_SNAPSHOT_ID)
    );
    assert_ne!(
        value(&no_store, &["snapshot_id"]),
        value(&first, &["snapshot_id"])
    );
    assert_eq!(
        no_store
            .as_object()
            .expect("object")
            .first()
            .map(|(key, _)| key.as_str()),
        Some("status")
    );
    assert_eq!(
        value(&no_store, &["holdout_previously_viewed"]),
        &Json::Bool(false)
    );

    // Periods, start/end, cost sensitivity keys/order, cash placeholder and initial_cash typing.
    for period in ["full", "development", "holdout"] {
        let overview = value(&no_store, &["summary", period]);
        assert_eq!(
            value(overview, &["strategy", "initial_cash"]),
            &Json::Int("100000".to_string()),
            "period {period}"
        );
        assert_eq!(
            value(overview, &["cost_sensitivity_bps"])
                .as_object()
                .expect("sensitivity")
                .iter()
                .map(|(key, _)| key.as_str())
                .collect::<Vec<_>>(),
            vec!["5", "0", "10"]
        );
        let cash = value(overview, &["cash"]);
        assert_eq!(
            cash.as_object()
                .expect("cash")
                .iter()
                .map(|(key, _)| key.as_str())
                .collect::<Vec<_>>(),
            vec![
                "initial_cash",
                "final_equity",
                "total_return",
                "annualized_return",
                "max_drawdown",
                "cost"
            ]
        );
        assert_eq!(
            value(cash, &["initial_cash"]),
            &Json::Int("100000".to_string())
        );
        assert_eq!(
            value(cash, &["final_equity"]),
            &Json::Int("100000".to_string())
        );
        assert_eq!(value(cash, &["cost"]), &Json::Float(0.0));
        let detail = value(&no_store, &["details", period]);
        assert_eq!(
            detail
                .as_object()
                .expect("detail")
                .iter()
                .map(|(key, _)| key.as_str())
                .collect::<Vec<_>>(),
            vec!["strategy", "equal_weight"]
        );
        assert_eq!(
            detail
                .as_object()
                .expect("detail")
                .iter()
                .map(|(key, _)| key.as_str())
                .collect::<Vec<_>>(),
            vec!["strategy", "equal_weight"]
        );
    }
    assert_eq!(
        value(&no_store, &["summary", "full", "start"]),
        &Json::str("2024-01-01")
    );
    assert_eq!(
        value(&no_store, &["summary", "full", "end"]),
        &Json::str("2024-01-31")
    );
    assert_eq!(
        value(&no_store, &["details", "full", "equal_weight", "daily"])
            .as_array()
            .expect("daily")
            .first()
            .map(|day| value(day, &["target_weights"]).clone()),
        Some(Json::object(vec![
            ("510300", Json::Float(0.5)),
            ("510500", Json::Float(0.5)),
        ]))
    );
    // target_quantities[510300] = .495 * 100000 / previous close.
    let previous = date("2023-12-29");
    let previous_index = expected
        .iter()
        .position(|day| *day == previous)
        .expect("previous close");
    let previous_close = 10.0 + previous_index as f64 * 0.01;
    let first_day = value(&no_store, &["details", "full", "strategy", "daily"])
        .as_array()
        .expect("daily")
        .first()
        .expect("first day");
    assert_eq!(value(first_day, &["date"]), &Json::str("2024-01-01"));
    let target_quantity = value(first_day, &["target_quantities", "510300"])
        .as_f64()
        .expect("quantity");
    assert!(close(target_quantity, 0.495 * 100000.0 / previous_close));
    // Equal-weight day 1: first buy fills, second is partial (fees exceed the 1.0 weight sum).
    let equal_first = value(&no_store, &["details", "full", "equal_weight", "daily"])
        .as_array()
        .expect("daily")[0]
        .clone();
    assert_eq!(
        value(&equal_first, &["partial_or_unfilled"]),
        &Json::Bool(true)
    );
    // Provider call log: calendar once per run, then sorted symbols with the warmup range
    // (three runs in this test: two through the store, one without).
    assert_eq!(provider.calls.borrow().len(), 9);
}

#[test]
fn float_initial_cash_keeps_python_type_and_model_contract() {
    let (_expected, provider) = public_setup();
    let request = public_request().with_initial_cash(PyNumber::float(100000.0));
    let result = run_backtest(&provider, &request, None).expect("run");
    assert_eq!(
        value(&result, &["parameters", "initial_cash"]),
        &Json::Float(100000.0)
    );
    assert_eq!(
        value(&result, &["summary", "full", "strategy", "initial_cash"]),
        &Json::Float(100000.0)
    );
    assert_eq!(
        value(&result, &["summary", "full", "cash", "final_equity"]),
        &Json::Float(100000.0)
    );
    // The snapshot payload does not contain initial_cash, so the hash is unchanged.
    assert_eq!(
        value(&result, &["snapshot_id"]),
        &Json::str(NO_STORE_SNAPSHOT_ID)
    );
}

// ---------------------------------------------------------------------------------------
// Original test 6: invalid data, calendar, warmup, failed attempts; plus failure-after-snapshot
// ---------------------------------------------------------------------------------------

#[test]
fn invalid_data_calendar_warmup_and_failed_attempts() {
    let (expected, _base) = public_setup();
    let request = public_request();

    // Corruptions on the validated-frame path, with the original check order/messages.
    let mut corruptions: Vec<(&str, HistoryCorruption)> = vec![
        (
            "missing",
            Box::new(|rows: &mut Vec<Vec<f64>>, dates: &mut Vec<Date>| {
                rows.remove(0);
                dates.remove(0);
            }),
        ),
        (
            "zero_volume",
            Box::new(|rows: &mut Vec<Vec<f64>>, _dates: &mut Vec<Date>| {
                rows[0][4] = 0.0;
            }),
        ),
        (
            "high_zero",
            Box::new(|rows: &mut Vec<Vec<f64>>, _dates: &mut Vec<Date>| {
                rows[0][1] = 0.0;
            }),
        ),
        (
            "illegal_ohlc",
            Box::new(|rows: &mut Vec<Vec<f64>>, _dates: &mut Vec<Date>| {
                rows[0][1] = 5.0;
            }),
        ),
    ];
    let expected_messages = [
        "510500: missing or unexpected trading dates / insufficient warmup",
        "510500: nonfinite, nonpositive price or zero volume",
        "510500: nonfinite, nonpositive price or zero volume",
        "510500: illegal OHLC",
    ];
    for ((label, corrupt), message) in corruptions.iter_mut().zip(expected_messages) {
        let dates = expected.clone();
        let mut rows = linear_rows(&expected);
        let mut dates = dates;
        corrupt(&mut rows, &mut dates);
        let mut provider = TestProvider::new(d(2024, 2, 1), bdays(d(2023, 10, 1), d(2024, 3, 1)));
        provider
            .histories
            .insert("510300".into(), Ok(linear_history(&expected)));
        provider
            .histories
            .insert("510500".into(), Ok(history(&dates, rows, Vec::new())));
        let error = run_backtest(&provider, &request, None).expect_err(label);
        assert_eq!(error.class_name(), "ValueError", "{label}");
        assert_eq!(error.message(), message, "{label}");
    }

    // Insufficient warmup with a store: the failed attempt is recorded with snapshot_id None.
    // The calendar covers the range and a next session (2024-02-01) but starts at the
    // evaluation start, so position 0 < lookback + 1.
    let short_calendar = bdays(d(2024, 1, 1), d(2024, 3, 1));
    let warmup_provider = TestProvider::new(d(2024, 2, 1), short_calendar);
    let mut store = MemoryStore::new();
    let error = run_backtest(
        &warmup_provider,
        &request,
        Some(StoreContext {
            store: &mut store,
            run_id: "run-warmup",
        }),
    )
    .expect_err("warmup");
    assert_eq!(error.class_name(), "ValueError");
    assert!(error.message().contains("warmup"));
    assert_eq!(store.experiments().len(), 1);
    let failed = &store.experiments()[0];
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.snapshot_id, None);
    assert!(!failed.holdout_previously_viewed);
    assert_eq!(
        failed.result.get("error"),
        Some(&Json::str("Trading calendar has insufficient warmup"))
    );
    assert_eq!(failed.result.get("status"), Some(&Json::str("failed")));
    assert_eq!(failed.result.get("snapshot_id"), Some(&Json::Null));
    // Sorted-key round-trip with `holdout_previously_viewed` set (failed experiments too).
    assert_eq!(
        failed
            .result
            .as_object()
            .expect("object")
            .iter()
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>(),
        vec![
            "error",
            "holdout_previously_viewed",
            "parameters",
            "snapshot_id",
            "status"
        ]
    );

    // Calendar not covering the range plus a next session.
    let end_calendar = bdays(d(2023, 10, 1), d(2024, 1, 31));
    let uncovered = TestProvider::new(d(2024, 2, 1), end_calendar);
    let error = run_backtest(&uncovered, &request, None).expect_err("coverage");
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(
        error.message(),
        "Trading calendar does not cover requested range and next session"
    );
    assert!(uncovered
        .calls
        .borrow()
        .iter()
        .any(|call| call == "get_calendar"));

    // Invalid calendar shape: same coverage message, get_history never called.
    let mut bad_calendar = TestProvider::new(d(2024, 2, 1), Vec::new());
    bad_calendar.calendar = Ok(vec![d(2024, 1, 2), d(2024, 1, 2)]);
    let error = run_backtest(&bad_calendar, &request, None).expect_err("duplicate calendar");
    assert_eq!(
        error.message(),
        "Trading calendar does not cover requested range and next session"
    );
    assert_eq!(bad_calendar.calls.borrow().as_slice(), ["get_calendar"]);

    // Provider history error propagates and is recorded as a failed attempt.
    let mut provider_error = TestProvider::new(d(2024, 2, 1), bdays(d(2023, 10, 1), d(2024, 3, 1)));
    provider_error
        .histories
        .insert("510300".into(), Ok(linear_history(&expected)));
    provider_error.histories.insert(
        "510500".into(),
        Err(BacktestError::value(
            "AKShare fund_etf_hist_em failed (ConnectionError); no data available",
        )),
    );
    let mut store = MemoryStore::new();
    let error = run_backtest(
        &provider_error,
        &request,
        Some(StoreContext {
            store: &mut store,
            run_id: "run-provider",
        }),
    )
    .expect_err("provider error");
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(store.experiments().len(), 1);
    assert_eq!(store.experiments()[0].status, "failed");
    assert_eq!(store.experiments()[0].snapshot_id, None);

    // Failure after the snapshot step (momentum overflows to inf): snapshot_id is Some and the
    // snapshot was actually stored before rotation_targets raised.
    let calendar = bdays(d(2023, 10, 1), d(2024, 3, 1));
    let today = d(2024, 2, 1);
    let overflow_expected = expected_dates(&calendar, "2024-01-01", "2024-01-31", 20, today);
    let mut overflow_provider = TestProvider::new(today, calendar);
    for symbol in ["510300", "510500"] {
        let rows: Vec<Vec<f64>> = (0..overflow_expected.len())
            .map(|index| {
                let close = match index {
                    0 => 1e-300,
                    20 => 1e300,
                    _ => 10.0,
                };
                vec![close, close * 1.001, close * 0.999, close, 1000.0]
            })
            .collect();
        overflow_provider.histories.insert(
            symbol.to_string(),
            Ok(history(&overflow_expected, rows, Vec::new())),
        );
    }
    let mut store = MemoryStore::new();
    let error = run_backtest(
        &overflow_provider,
        &request,
        Some(StoreContext {
            store: &mut store,
            run_id: "run-overflow",
        }),
    )
    .expect_err("momentum overflow");
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(
        error.message(),
        "Momentum values must be finite with unique symbols"
    );
    assert_eq!(store.experiments().len(), 1);
    let failed = &store.experiments()[0];
    assert_eq!(failed.status, "failed");
    let snapshot_id = failed
        .snapshot_id
        .clone()
        .expect("snapshot was saved before failure");
    assert_eq!(
        failed.result.get("snapshot_id"),
        Some(&Json::str(snapshot_id.clone()))
    );
    assert!(store.snapshot_payload(&snapshot_id).is_some());
    assert_eq!(store.snapshot_ids().len(), 1);
}

// ---------------------------------------------------------------------------------------
// Boundary tests: hash paths, split, NaN targets, no-order cost typing, adapter wiring
// ---------------------------------------------------------------------------------------

#[test]
fn split_index_matches_python_boundaries() {
    for (n, expected) in [
        (4usize, 2usize),
        (5, 3),
        (6, 4),
        (7, 4),
        (8, 5),
        (9, 6),
        (10, 7),
        (11, 7),
        (20, 14),
        (50, 35),
        (70, 49),
        (100, 70),
        (101, 70),
        (500, 350),
        (1000, 700),
        (1250, 875),
    ] {
        assert_eq!(split_index(n), expected, "n={n}");
    }
}

#[test]
fn cost_sensitivity_and_split_boundaries_are_exact() {
    // eval4: start 2024-01-26 -> 2024-01-26,29,30,31; split=int(4*0.7)=2 -> dev 26/29, holdout 30/31.
    let calendar = bdays(d(2023, 10, 1), d(2024, 3, 1));
    let today = d(2024, 2, 1);
    let eval4_expected = expected_dates(&calendar, "2024-01-26", "2024-01-31", 20, today);
    let mut provider = TestProvider::new(today, calendar);
    provider.with_linear(&["510300", "510500"], &eval4_expected);
    let request = BacktestRequest::new(
        vec!["510300".to_string(), "510500".to_string()],
        "2024-01-26",
        "2024-01-31",
    )
    .with_lookback(20)
    .with_rebalance("daily");
    let result = run_backtest(&provider, &request, None).expect("eval4 run");
    assert_eq!(
        value(&result, &["summary", "development", "start"]),
        &Json::str("2024-01-26")
    );
    assert_eq!(
        value(&result, &["summary", "development", "end"]),
        &Json::str("2024-01-29")
    );
    assert_eq!(
        value(&result, &["summary", "holdout", "start"]),
        &Json::str("2024-01-30")
    );
    assert_eq!(
        value(&result, &["summary", "holdout", "end"]),
        &Json::str("2024-01-31")
    );
    assert_eq!(value(&result, &["holdout_start"]), &Json::str("2024-01-30"));
    assert_eq!(value(&result, &["holdout_end"]), &Json::str("2024-01-31"));
    assert_eq!(
        value(&result, &["details", "development", "strategy", "daily"])
            .as_array()
            .expect("daily")
            .len(),
        2
    );
    assert_eq!(
        value(&result, &["details", "holdout", "strategy", "daily"])
            .as_array()
            .expect("daily")
            .len(),
        2
    );
}

#[test]
fn end_truncation_keeps_parameters_end_and_truncates_last() {
    let calendar = bdays(d(2023, 10, 1), d(2024, 3, 1));
    let today = d(2024, 1, 15);
    let expected = expected_dates(&calendar, "2024-01-01", "2024-01-31", 20, today);
    let mut provider = TestProvider::new(today, calendar);
    provider.with_linear(&["510300", "510500"], &expected);
    let request = BacktestRequest::new(
        vec!["510300".to_string(), "510500".to_string()],
        "2024-01-01",
        "2024-01-31",
    )
    .with_lookback(20)
    .with_rebalance("daily");
    let result = run_backtest(&provider, &request, None).expect("truncated run");
    assert_eq!(
        value(&result, &["parameters", "end"]),
        &Json::str("2024-01-31")
    );
    // yesterday = 2024-01-14 (Sunday); last session <= yesterday is Friday 2024-01-12.
    assert_eq!(
        value(&result, &["summary", "full", "end"]),
        &Json::str("2024-01-12")
    );
    assert_eq!(value(&result, &["holdout_end"]), &Json::str("2024-01-12"));
}

#[test]
fn simulate_no_orders_has_int_zero_cost_and_nan_targets_keep_python_semantics() {
    let days = vec![d(2024, 1, 1), d(2024, 1, 2)];
    let close_frame = symbol_frame(&days, &["a", "b"], vec![vec![10.0, 10.0], vec![10.0, 10.0]]);
    let targets = symbol_frame(
        &days,
        &["a", "b"],
        vec![vec![f64::NAN, f64::NAN], vec![f64::NAN, f64::NAN]],
    );
    let (metrics, detail): (SimMetrics, _) = simulate(
        &close_frame,
        &close_frame,
        &targets,
        &PyNumber::int(100),
        0.0005,
    )
    .expect("simulate");
    assert_eq!(metrics.order_count, 0);
    assert_eq!(metrics.cost, 0.0);
    // Python `sum(())` is the int 0, so the summary emits `"cost":0` (JSON int), not 0.0.
    let json = metrics.to_json();
    assert_eq!(json.get("cost"), Some(&Json::Int("0".to_string())));
    assert_eq!(json.get("turnover"), Some(&Json::Float(0.0)));
    assert_eq!(
        json.get("turnover_definition"),
        Some(&Json::str(
            "sum absolute traded notional / mean daily equity"
        ))
    );
    assert!(detail.daily[0].target_weights.is_none());
    assert!(detail.daily[0].target_quantities.is_none());
    assert!(!detail.daily[0].partial_or_unfilled);

    // Partial NaN target row: target/quantity dicts carry NaN and allclose fails -> partial.
    let targets = symbol_frame(
        &days,
        &["a", "b"],
        vec![vec![f64::NAN, f64::NAN], vec![0.5, f64::NAN]],
    );
    let (metrics, detail) = simulate(
        &close_frame,
        &close_frame,
        &targets,
        &PyNumber::int(100),
        0.0005,
    )
    .expect("simulate");
    assert_eq!(metrics.partial_days, 1);
    let weights = detail.daily[0].target_weights.as_ref().expect("weights");
    assert_eq!(weights[0], ("a".to_string(), 0.5));
    assert!(weights[1].1.is_nan());
    let quantities = detail.daily[0]
        .target_quantities
        .as_ref()
        .expect("quantities");
    assert_eq!(quantities[0].1, 5.0);
    assert!(quantities[1].1.is_nan());
    assert!(detail.daily[0].partial_or_unfilled);
    // `allow_nan=False` canonical serialization rejects the NaN, like json.dumps(..., allow_nan=False).
    let error = detail.to_json().canonical_dumps(true).unwrap_err();
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(
        error.message(),
        "Out of range float values are not JSON compliant: nan"
    );
}

#[test]
fn simulate_row0_target_is_ignored_and_equal_weight_fee_partial_fill() {
    // Row 0 is prior-close valuation only, even with a non-NaN target.
    let days = vec![d(2024, 1, 1), d(2024, 1, 2)];
    let close_frame = symbol_frame(&days, &["a", "b"], vec![vec![10.0, 10.0], vec![10.0, 10.0]]);
    let targets = symbol_frame(&days, &["a", "b"], vec![vec![0.5, 0.5], vec![0.5, 0.5]]);
    let (metrics, detail) = simulate(
        &close_frame,
        &close_frame,
        &targets,
        &PyNumber::int(1000),
        0.0,
    )
    .expect("simulate");
    assert_eq!(detail.daily.len(), 1);
    assert_eq!(detail.orders.len(), 2);
    assert_eq!(detail.orders[0].date, "2024-01-02");
    assert!(!detail.daily[0].partial_or_unfilled);
    assert_eq!(metrics.cost, 0.0);
    assert_eq!(metrics.to_json().get("cost"), Some(&Json::Float(0.0)));

    // With fee 0.0005 the second equal-weight buy is partially filled (fees exceed the cash).
    let (metrics, detail) = simulate(
        &close_frame,
        &close_frame,
        &targets,
        &PyNumber::int(1000),
        0.0005,
    )
    .expect("simulate");
    assert_eq!(detail.orders.len(), 2);
    assert!(detail.daily[0].partial_or_unfilled);
    assert_eq!(metrics.partial_days, 1);
    assert!(detail.daily[0].cash >= 0.0);
    let holdings = &detail.daily[0].holdings;
    assert!(
        holdings[0].1 > holdings[1].1,
        "first buy is full, second is partial"
    );
}

// ---------------------------------------------------------------------------------------
// qagent-data wiring: MarketData -> MarketDataProvider -> run_backtest
// ---------------------------------------------------------------------------------------

struct FakeMarket {
    calendar: TradingCalendar,
    expected: Vec<Date>,
    now_utc: PyDateTime,
}

impl MarketData for FakeMarket {
    fn now_utc(&self) -> PyDateTime {
        self.now_utc
    }

    fn get_calendar(&self) -> Result<TradingCalendar, DataError> {
        Ok(self.calendar.clone())
    }

    fn get_history(
        &self,
        symbol: &str,
        _start: &str,
        _end: &str,
        adjust: &str,
    ) -> Result<HistoryFrame, DataError> {
        if adjust != "hfq" {
            return Err(DataError::value(
                "Require start <= end and hfq research prices",
            ));
        }
        let n = self.expected.len();
        let close: Vec<f64> = (0..n).map(|index| 10.0 + 0.01 * index as f64).collect();
        let open = close.clone();
        let high: Vec<f64> = close.iter().map(|value| value + 0.1).collect();
        let low: Vec<f64> = close.iter().map(|value| value - 0.1).collect();
        let frame = DailyFrame::from_dates(
            self.expected.iter().copied(),
            open,
            high,
            low,
            close,
            vec![1000.0; n],
        )
        .expect("daily frame");
        Ok(HistoryFrame {
            frame,
            integer_columns: [false; 5],
            attrs: HistoryAttrs {
                source: "AKShare/fund_etf_hist_em".to_string(),
                fetched_at: "2024-01-31T15:00:00+08:00".to_string(),
                adjust: "hfq".to_string(),
                symbol: symbol.to_string(),
                limitation: None,
            },
        })
    }

    fn get_quotes(&self, _symbols: &[String]) -> Result<QuotesResult, DataError> {
        Err(DataError::value("quotes are not used by run_backtest"))
    }
}

#[test]
fn market_data_provider_adapter_runs_backtest_with_qagent_data_types() {
    let calendar_dates = bdays(d(2023, 10, 1), d(2024, 3, 1));
    let today = d(2024, 2, 1);
    let expected = expected_dates(&calendar_dates, "2024-01-01", "2024-01-31", 20, today);
    let market = FakeMarket {
        calendar: TradingCalendar::new(calendar_dates.iter().copied()).expect("calendar"),
        expected,
        now_utc: PyDateTime::from_iso("2024-02-01T15:00:00+08:00").expect("now"),
    };
    let provider = MarketDataProvider::new(market);
    let request = public_request();
    let result = run_backtest(&provider, &request, None).expect("adapter run");
    assert_eq!(value(&result, &["status"]), &Json::str("completed"));
    let snapshot_id = value(&result, &["snapshot_id"])
        .as_str()
        .expect("snapshot id");
    assert_eq!(snapshot_id.len(), 64);
    assert_ne!(
        snapshot_id, NO_STORE_SNAPSHOT_ID,
        "attrs make the snapshot hash differ"
    );
    // Fixed attrs are part of the snapshot metadata; the same payload hashed through the
    // adapter must be reproducible via MemoryStore's compact canonical hash.
    let mut store = MemoryStore::new();
    let store_result = run_backtest(
        &provider,
        &request,
        Some(StoreContext {
            store: &mut store,
            run_id: "adapter-run",
        }),
    )
    .expect("adapter store run");
    let store_id = value(&store_result, &["snapshot_id"]).as_str().expect("id");
    let payload = store.snapshot_payload(store_id).expect("snapshot payload");
    assert_eq!(qagent_backtest::json::sha256_hex(payload), store_id);
    assert!(payload.contains("\"source\":\"AKShare/fund_etf_hist_em\""));
    assert!(payload.contains("\"fetched_at\":\"2024-01-31T15:00:00+08:00\""));
    assert!(payload.contains("\"symbol\":\"510300\""));
    // `today` came from the injected clock at UTC+8: now=2024-02-01 15:00+08 -> yesterday 01-31.
    assert_eq!(
        value(&store_result, &["holdout_end"]),
        &Json::str("2024-01-31")
    );
}

#[test]
fn memory_store_validation_and_failed_json_roundtrip() {
    // Completed experiment without a snapshot id is rejected like store.py.
    let mut store = MemoryStore::new();
    let params = Json::object(vec![("symbols", Json::Array(vec![Json::str("510300")]))]);
    let result = Json::object(vec![
        ("status", Json::str("completed")),
        ("holdout_start", Json::str("2024-01-23")),
        ("holdout_end", Json::str("2024-01-31")),
    ]);
    let error = store
        .record_experiment("run", &params, None, result.clone())
        .expect_err("missing snapshot");
    assert_eq!(error.message(), "成功实验需要快照和有效留出区间");
    let error = store
        .record_experiment(
            "run",
            &params,
            Some("id"),
            Json::object(vec![("status", Json::str("weird"))]),
        )
        .expect_err("bad status");
    assert_eq!(error.message(), "实验状态须为 completed 或 failed");
    // Non-finite numbers in params/result are rejected by the sorted-key canonical `_json`
    // validation before insert (NaN initial_cash + store failure path).
    let nan_params = Json::object(vec![("initial_cash", Json::Float(f64::NAN))]);
    let error = store
        .record_experiment(
            "run",
            &nan_params,
            None,
            Json::object(vec![("status", Json::str("failed"))]),
        )
        .expect_err("nan params");
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(
        error.message(),
        "Out of range float values are not JSON compliant: nan"
    );
    assert!(store.experiments().is_empty());
}

// ---------------------------------------------------------------------------------------
// Independent-review fixes F1-F8 (direct API regressions; differential cases mirror them)
// ---------------------------------------------------------------------------------------

#[test]
fn min_size_default_rejects_tiny_buys_and_sells() {
    let days = vec![d(2024, 1, 1), d(2024, 1, 2)];
    // Target 0.99 * 100 / 1e10 = 9.9e-9 shares: below vectorbt's default min_size 1e-8.
    let close_frame = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![1e10, 10.0], vec![10.0, 10.0]],
    );
    let open_frame = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![10.0, 10.0]],
    );
    let targets = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![f64::NAN, f64::NAN], vec![0.99, 0.0]],
    );
    let (metrics, detail) = simulate(
        &close_frame,
        &open_frame,
        &targets,
        &PyNumber::int(100),
        0.0005,
    )
    .expect("simulate");
    assert_eq!(metrics.order_count, 0);
    assert!(detail.orders.is_empty());
    assert_eq!(metrics.final_equity, 100.0);
    assert_eq!(metrics.cost, 0.0);
    assert_eq!(
        metrics.to_json().get("cost"),
        Some(&Json::Int("0".to_string()))
    );
    // The target quantity dict is still emitted for the unfilled order.
    let quantities = detail.daily[0]
        .target_quantities
        .as_ref()
        .expect("quantities");
    assert_eq!(quantities[0].1, 9.9e-9);

    // Boundary: qty == 1e-8 exactly is within tolerance and fills.
    let boundary_close = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![9.9e9, 10.0], vec![10.0, 10.0]],
    );
    let (metrics, detail) = simulate(
        &boundary_close,
        &open_frame,
        &targets,
        &PyNumber::int(100),
        0.0005,
    )
    .expect("simulate");
    assert_eq!(metrics.order_count, 1);
    assert_eq!(detail.orders[0].quantity, 1e-8);
    assert_eq!(metrics.final_equity, 99.99999999994999);
    assert_eq!(metrics.cost, 5e-11);

    // Sell below min_size is rejected: buy 1e-8 shares, then a target quantity of ~5e-9.
    let sell_days = vec![d(2024, 1, 1), d(2024, 1, 2), d(2024, 1, 3)];
    let sell_close = symbol_frame(
        &sell_days,
        &["a0", "a1"],
        vec![vec![9.9e9, 10.0], vec![10.0, 10.0], vec![10.0, 10.0]],
    );
    let sell_open = symbol_frame(
        &sell_days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![10.0, 10.0], vec![10.0, 10.0]],
    );
    let sell_targets = symbol_frame(
        &sell_days,
        &["a0", "a1"],
        vec![vec![f64::NAN, f64::NAN], vec![0.99, 0.0], vec![5e-10, 0.0]],
    );
    let (metrics, detail) = simulate(
        &sell_close,
        &sell_open,
        &sell_targets,
        &PyNumber::int(100),
        0.0005,
    )
    .expect("simulate");
    assert_eq!(metrics.order_count, 1);
    assert_eq!(detail.orders[0].side.as_str(), "buy");
    assert_eq!(metrics.final_equity, 99.99999999994999);
}

#[test]
fn fillna_close_ffeeds_equity_and_pandas_sum_skips_nan_open() {
    let days = vec![d(2024, 1, 1), d(2024, 1, 2)];
    let targets = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![f64::NAN, f64::NAN], vec![0.99, 0.0]],
    );
    // Close NaN on the held row: Portfolio.value() uses ffill/bfill close; raw close is only
    // used for sizing/target_quantities.
    let close_frame = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![f64::NAN, 10.0]],
    );
    let open_frame = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![10.0, 10.0]],
    );
    let (metrics, detail) = simulate(
        &close_frame,
        &open_frame,
        &targets,
        &PyNumber::int(100),
        0.0005,
    )
    .expect("simulate");
    assert_eq!(metrics.final_equity, 99.9505);
    assert_eq!(metrics.total_return, -0.0004949999999999122);
    assert_eq!(metrics.max_drawdown, 0.0004949999999999122);
    assert_eq!(metrics.turnover, 0.9904902926948839);
    assert_eq!(detail.daily[0].equity, 99.9505);
    assert_eq!(
        detail.daily[0]
            .target_quantities
            .as_ref()
            .expect("quantities")[0]
            .1,
        9.9
    );
    assert_eq!(detail.daily[0].actual_open_weights[0].1, 0.9904902926948839);
    assert!(!detail.daily[0].partial_or_unfilled);

    // Opening NaN: pandas `(holdings * opening).sum()` skips NaN products, so b's weight is
    // 0.0 instead of NaN while a's product NaN propagates.
    let close_ok = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![10.0, 10.0]],
    );
    let open_nan = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![f64::NAN, 10.0]],
    );
    let (metrics, detail) =
        simulate(&close_ok, &open_nan, &targets, &PyNumber::int(100), 0.0005).expect("simulate");
    assert_eq!(metrics.order_count, 0);
    let weights = &detail.daily[0].actual_open_weights;
    assert!(weights[0].1.is_nan());
    assert_eq!(weights[1].1, 0.0);
    assert!(detail.daily[0].partial_or_unfilled);
}

#[test]
fn grouped_reduction_above_eight_columns_is_sequential_like_numba() {
    let days = vec![d(2024, 1, 1), d(2024, 1, 2)];
    let columns: Vec<String> = (0..8).map(|index| format!("s{index}")).collect();
    let close_frame = symbol_frame(
        &days,
        &columns.iter().map(String::as_str).collect::<Vec<_>>(),
        vec![vec![10.0; 8], vec![10.1; 8]],
    );
    let open_frame = symbol_frame(
        &days,
        &columns.iter().map(String::as_str).collect::<Vec<_>>(),
        vec![vec![10.0; 8], vec![10.0; 8]],
    );
    let targets = symbol_frame(
        &days,
        &columns.iter().map(String::as_str).collect::<Vec<_>>(),
        vec![vec![f64::NAN; 8], vec![0.125; 8]],
    );
    let (metrics, _detail) = simulate(
        &close_frame,
        &open_frame,
        &targets,
        &PyNumber::int(1000),
        0.0005,
    )
    .expect("simulate");
    assert_eq!(metrics.final_equity, 1009.4952523738131);
    assert_eq!(metrics.order_count, 8);
    assert_eq!(metrics.partial_days, 1);
}

#[test]
fn init_cash_mode_ints_zero_and_one_and_infinite_cash() {
    let days = vec![d(2024, 1, 1), d(2024, 1, 2)];
    let close_frame = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![10.0, 10.0]],
    );
    let positive_targets = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![f64::NAN, f64::NAN], vec![0.99, 0.0]],
    );
    let no_targets = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![f64::NAN, f64::NAN], vec![f64::NAN, f64::NAN]],
    );
    // Python int 0/1 are InitCashMode Auto/AutoAlign: simulation cash is inf, any positive
    // target raises the vectorbt error.
    for cash in [
        PyNumber::int(1),
        PyNumber::int(0),
        PyNumber::float(f64::INFINITY),
    ] {
        let error = simulate(&close_frame, &close_frame, &positive_targets, &cash, 0.0005)
            .expect_err("infinite long");
        assert_eq!(error.class_name(), "ValueError");
        assert_eq!(
            error.message(),
            "Attempt to go in long direction infinitely"
        );
    }
    // int 1 (AutoAlign) with no targets completes: auto initial cash reported as 1.0.
    let (metrics, detail) = simulate(
        &close_frame,
        &close_frame,
        &no_targets,
        &PyNumber::int(1),
        0.0005,
    )
    .expect("auto no orders");
    assert_eq!(metrics.initial_cash, PyNumber::int(1));
    assert_eq!(metrics.final_equity, 1.0);
    assert_eq!(metrics.total_return, 0.0);
    assert_eq!(metrics.order_count, 0);
    assert_eq!(detail.daily[0].cash, 1.0);
    // int 0 (Auto): reported cash/equity is 1.0, net_value divides by the original int 0.
    let (metrics, detail) = simulate(
        &close_frame,
        &close_frame,
        &no_targets,
        &PyNumber::int(0),
        0.0005,
    )
    .expect("auto zero no orders");
    assert_eq!(metrics.final_equity, 1.0);
    assert_eq!(metrics.total_return, f64::INFINITY);
    assert_eq!(metrics.annualized_return, None);
    assert_eq!(metrics.max_drawdown, 0.0);
    assert_eq!(metrics.turnover, 0.0);
    assert_eq!(metrics.order_count, 0);
    assert_eq!(detail.daily[0].equity, 1.0);
    assert_eq!(detail.daily[0].cash, 1.0);
    assert_eq!(detail.daily[0].net_value, f64::INFINITY);
    assert_eq!(
        metrics.to_json().get("cost"),
        Some(&Json::Int("0".to_string()))
    );
    // float 1.0 is an ordinary init_cash (not InitCashMode).
    let (metrics, detail) = simulate(
        &close_frame,
        &close_frame,
        &positive_targets,
        &PyNumber::float(1.0),
        0.0005,
    )
    .expect("float one");
    assert_eq!(metrics.order_count, 1);
    assert_eq!(detail.orders[0].quantity, 0.099);
    assert_eq!(metrics.final_equity, 0.999505);
    // float inf with no targets: inf equity, NaN return/drawdown, 0 turnover.
    let (metrics, _detail) = simulate(
        &close_frame,
        &close_frame,
        &no_targets,
        &PyNumber::float(f64::INFINITY),
        0.0005,
    )
    .expect("infinite no orders");
    assert_eq!(metrics.final_equity, f64::INFINITY);
    assert!(metrics.total_return.is_nan());
    assert_eq!(metrics.annualized_return, None);
    assert!(metrics.max_drawdown.is_nan());
    assert_eq!(metrics.turnover, 0.0);
}

#[test]
fn max_drawdown_propagates_nan_and_zero_mean_turnover_uses_float_message() {
    let days = vec![d(2024, 1, 1), d(2024, 1, 2)];
    let close_frame = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![1e-11, 10.0], vec![1e308, 10.0]],
    );
    let open_frame = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![1e-11, 10.0], vec![1e-11, 10.0]],
    );
    let targets = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![f64::NAN, f64::NAN], vec![0.99, 0.0]],
    );
    let (metrics, _detail) = simulate(
        &close_frame,
        &open_frame,
        &targets,
        &PyNumber::int(100),
        0.0005,
    )
    .expect("overflow");
    assert_eq!(metrics.final_equity, f64::INFINITY);
    assert_eq!(metrics.total_return, f64::INFINITY);
    assert_eq!(metrics.annualized_return, None);
    assert!(metrics.max_drawdown.is_nan());
    assert_eq!(metrics.turnover, 0.0);

    // Infinity in the middle then recovery: running max stays inf -> NaN drawdown wins.
    let mid_days = vec![d(2024, 1, 1), d(2024, 1, 2), d(2024, 1, 3)];
    let mid_close = symbol_frame(
        &mid_days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![1e308, 10.0], vec![10.0, 10.0]],
    );
    let mid_open = symbol_frame(
        &mid_days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![10.0, 10.0], vec![10.0, 10.0]],
    );
    let mid_targets = symbol_frame(
        &mid_days,
        &["a0", "a1"],
        vec![vec![f64::NAN, f64::NAN], vec![0.99, 0.0], vec![0.99, 0.0]],
    );
    let (metrics, _detail) = simulate(
        &mid_close,
        &mid_open,
        &mid_targets,
        &PyNumber::int(100),
        0.0005,
    )
    .expect("overflow then recover");
    assert!(metrics.max_drawdown.is_nan());
    assert!(metrics.final_equity.is_finite());

    // float initial_cash 0.0 with no orders: mean equity is 0 -> float division by zero.
    let flat_close = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![10.0, 10.0], vec![10.0, 10.0]],
    );
    let no_targets = symbol_frame(
        &days,
        &["a0", "a1"],
        vec![vec![f64::NAN, f64::NAN], vec![f64::NAN, f64::NAN]],
    );
    let error = simulate(
        &flat_close,
        &flat_close,
        &no_targets,
        &PyNumber::float(0.0),
        0.0005,
    )
    .expect_err("zero mean");
    assert_eq!(error.class_name(), "ZeroDivisionError");
    assert_eq!(error.message(), "float division by zero");
}

#[test]
fn iso_week_dates_match_python_in_run_backtest() {
    let (_expected, provider) = public_setup();
    let week_request = BacktestRequest::new(
        vec!["510300".to_string(), "510500".to_string()],
        "2024-W01",
        "2024-01-31",
    )
    .with_lookback(20)
    .with_rebalance("daily");
    let result = run_backtest(&provider, &week_request, None).expect("week-only start");
    assert_eq!(
        value(&result, &["parameters", "start"]),
        &Json::str("2024-W01")
    );
    assert_eq!(
        value(&result, &["snapshot_id"]),
        &Json::str(NO_STORE_SNAPSHOT_ID)
    );
    // Weekday 8 is outside 1..=7: invalid isoformat, before any provider call.
    let calls_before = provider.calls.borrow().len();
    let bad_weekday = BacktestRequest::new(
        vec!["510300".into(), "510500".into()],
        "2024-W01-8",
        "2024-01-31",
    );
    let error = run_backtest(&provider, &bad_weekday, None).expect_err("weekday 8");
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(error.message(), "Invalid isoformat string: '2024-W01-8'");
    assert_eq!(provider.calls.borrow().len(), calls_before);
    // Year 9999 week dates that spill into year 10000.
    let year_overflow = BacktestRequest::new(
        vec!["510300".into(), "510500".into()],
        "9999-W52-6",
        "2024-01-31",
    );
    let error = run_backtest(&provider, &year_overflow, None).expect_err("year 10000");
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(error.message(), "year 10000 is out of range");
}
