//! Port of `tests/test_strategy.py` plus direct edge-case tests for the public Rust API.
//! The full Python<->Rust matrix lives in `tests/golden.rs` / `tests/differential.py`; these
//! tests pin the original three scenarios and the directly observable API contract.

use jiff::civil::{Date, Time};
use qagent_core::{
    rank_momentum, rotation_targets, validate_calendar, validate_frame, weekly_schedule,
    CalendarInput, DailyFrame, FrameInput, MomentumItem, MomentumSeries, PyInt, PyValue,
    RawDateFrame, RawIndex, RawTimestamp, StrategyError, SymbolFrame,
};

fn date(year: i16, month: i8, day: i8) -> Date {
    Date::new(year, month, day).unwrap()
}

fn short_calendar() -> Vec<Date> {
    vec![
        date(2024, 1, 1),
        date(2024, 1, 2),
        date(2024, 1, 3),
        date(2024, 1, 4),
        date(2024, 1, 8),
        date(2024, 1, 9),
        date(2024, 1, 10),
        date(2024, 1, 11),
        date(2024, 1, 12),
    ]
}

fn symbols(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

#[test]
fn original_ties_use_symbol_order_and_empty_slots_stay_cash() {
    let momentum = MomentumSeries::from_pairs([("510500", 0.1), ("510300", 0.1), ("159915", -0.1)]);
    let (weights, ranks) = {
        let output = rank_momentum(&momentum, &PyValue::int(1)).unwrap();
        (output.weights, output.ranks)
    };
    assert_eq!(
        ranks
            .iter()
            .map(|row| row.symbol.as_str())
            .collect::<Vec<_>>(),
        ["510300", "510500", "159915"]
    );
    assert_eq!(
        weights,
        vec![
            ("510300".to_string(), 0.99),
            ("510500".to_string(), 0.0),
            ("159915".to_string(), 0.0),
        ]
    );

    let momentum = MomentumSeries::from_pairs([("510300", 0.1), ("510500", 0.0), ("159915", -0.1)]);
    let output = rank_momentum(&momentum, &PyValue::int(2)).unwrap();
    let total: f64 = output.weights.iter().map(|(_, weight)| weight).sum();
    assert_eq!(total, 0.495);
    assert_eq!(output.weight("510300"), Some(0.495));
    assert_eq!(output.weight("510500"), Some(0.0));
}

#[test]
fn original_all_nonpositive_remain_in_cash_and_nonfinite_values_fail() {
    let momentum = MomentumSeries::from_pairs([("510300", -0.1), ("510500", 0.0)]);
    let output = rank_momentum(&momentum, &PyValue::int(2)).unwrap();
    let total: f64 = output.weights.iter().map(|(_, weight)| weight).sum();
    assert_eq!(total, 0.0);
    for (_, weight) in &output.weights {
        assert_eq!(*weight, 0.0);
    }
    let error = rank_momentum(
        &MomentumSeries::from_pairs([("510300", f64::NAN)]),
        &PyValue::int(2),
    )
    .unwrap_err();
    assert_eq!(error.class_name(), "ValueError");
    assert_eq!(
        error.message(),
        "Momentum values must be finite with unique symbols"
    );
}

#[test]
fn original_short_week_and_column_order_cannot_change_ties() {
    let calendar = short_calendar();
    let calendar_input = CalendarInput::from_dates(calendar.iter().copied());
    assert!(weekly_schedule(&calendar_input)
        .unwrap()
        .contains(&(date(2024, 1, 4), date(2024, 1, 8))));

    let values: Vec<Vec<f64>> = (0..calendar.len())
        .map(|row| vec![10.0 + row as f64, 10.0 + row as f64])
        .collect();
    let close = SymbolFrame::from_dates(
        calendar.iter().copied(),
        symbols(&["510500", "510300"]),
        values.clone(),
    )
    .unwrap();
    let targets = rotation_targets(
        &close,
        &calendar_input,
        &PyValue::int(1),
        &PyValue::int(1),
        &PyValue::string("weekly"),
    )
    .unwrap();
    // 2024-01-08 execution day: tie goes to 510300, never to column order.
    let row = targets
        .index()
        .iter()
        .position(|stamp| stamp.iso() == "2024-01-08")
        .unwrap();
    assert_eq!(targets.values()[row], vec![0.0, 0.99]);

    let reversed = SymbolFrame::from_dates(
        calendar.iter().copied(),
        symbols(&["510300", "510500"]),
        values,
    )
    .unwrap();
    let reversed_targets = rotation_targets(
        &reversed,
        &calendar_input,
        &PyValue::int(1),
        &PyValue::int(1),
        &PyValue::string("weekly"),
    )
    .unwrap();
    let row = reversed_targets
        .index()
        .iter()
        .position(|stamp| stamp.iso() == "2024-01-08")
        .unwrap();
    assert_eq!(reversed_targets.values()[row], vec![0.99, 0.0]);
}

#[test]
fn top_k_must_be_a_python_int_and_bool_is_not_int() {
    let momentum = MomentumSeries::from_pairs([("a", 0.1)]);
    for top_k in [
        PyValue::Bool(true),
        PyValue::Bool(false),
        PyValue::Int(PyInt::from(0)),
        PyValue::Int(PyInt::from(-1)),
        PyValue::Float(2.0),
        PyValue::Str("2".to_string()),
        PyValue::None,
    ] {
        let error = rank_momentum(&momentum, &top_k).unwrap_err();
        assert_eq!(
            error,
            StrategyError::value("top_k must be a positive integer")
        );
    }
    let error = rank_momentum(
        &momentum,
        &PyValue::Int(PyInt::parse(&format!("1{}", "0".repeat(400))).unwrap()),
    )
    .unwrap_err();
    assert_eq!(error.class_name(), "OverflowError");
    assert_eq!(error.message(), "int too large to convert to float");
}

#[test]
fn calendar_and_schedule_errors_are_exact() {
    let invalid = StrategyError::value("Invalid trading calendar");
    for input in [
        CalendarInput::NotDatetimeIndex,
        CalendarInput::Datetime(vec![]),
        CalendarInput::from_raw(vec![RawTimestamp::NaT]),
        CalendarInput::from_dates([date(2024, 1, 2), date(2024, 1, 2)]),
        CalendarInput::from_dates([date(2024, 1, 3), date(2024, 1, 2)]),
        CalendarInput::from_raw(vec![RawTimestamp::zoned(
            date(2024, 1, 2),
            Time::midnight(),
            0,
        )]),
        CalendarInput::from_raw(vec![RawTimestamp::naive(
            date(2024, 1, 2),
            Time::new(9, 30, 0, 0).unwrap(),
        )]),
    ] {
        assert_eq!(validate_calendar(&input).unwrap_err(), invalid);
        assert_eq!(weekly_schedule(&input).unwrap_err(), invalid);
    }
}

fn valid_daily_frame() -> DailyFrame {
    DailyFrame::from_dates(
        [
            date(2024, 1, 2),
            date(2024, 1, 3),
            date(2024, 1, 4),
            date(2024, 1, 5),
        ],
        vec![1.0, 1.1, 1.2, 1.3],
        vec![1.2, 1.3, 1.4, 1.5],
        vec![0.9, 1.0, 1.1, 1.2],
        vec![1.1, 1.2, 1.3, 1.4],
        vec![100.0, 200.0, 300.0, 400.0],
    )
    .unwrap()
}

#[test]
fn validate_frame_round_trips_validated_frames_and_checks_errors() {
    let expected = CalendarInput::from_dates([
        date(2024, 1, 2),
        date(2024, 1, 3),
        date(2024, 1, 4),
        date(2024, 1, 5),
    ]);
    let checked =
        validate_frame(&FrameInput::from(valid_daily_frame()), &expected, "510300").unwrap();
    assert_eq!(checked, valid_daily_frame());
    assert_eq!(
        DailyFrame::columns(),
        ["Open", "High", "Low", "Close", "Volume"]
    );

    // Raw frame with a missing column and wrong values reports the first failing check.
    let raw = RawDateFrame::new(
        RawIndex::from_dates([date(2024, 1, 2)]),
        symbols(&["Open"]),
        vec![vec![1.0]],
    )
    .unwrap();
    let error = validate_frame(
        &FrameInput::DataFrame(raw),
        &CalendarInput::from_dates([date(2024, 1, 2)]),
        "510300",
    )
    .unwrap_err();
    assert_eq!(error.message(), "510300: missing OHLCV columns");

    let raw = RawDateFrame::new(
        RawIndex::from_dates([date(2024, 1, 2)]),
        symbols(&["Open", "High", "Low", "Close", "Volume"]),
        vec![vec![1.0, 0.5, 0.9, 1.1, 100.0]],
    )
    .unwrap();
    let error = validate_frame(
        &FrameInput::DataFrame(raw),
        &CalendarInput::from_dates([date(2024, 1, 2)]),
        "510300",
    )
    .unwrap_err();
    assert_eq!(error.message(), "510300: illegal OHLC");
}

#[test]
fn rotation_targets_keeps_pandas_error_precedence_and_texts() {
    let calendar = short_calendar();
    let calendar_input = CalendarInput::from_dates(calendar.iter().copied());
    let mut values: Vec<Vec<f64>> = (0..calendar.len())
        .map(|row| vec![10.0 + row as f64, 10.0 + row as f64])
        .collect();
    let close = SymbolFrame::from_dates(
        calendar.iter().copied(),
        symbols(&["510500", "510300"]),
        values.clone(),
    )
    .unwrap();

    // Invalid schedule messages.
    for (lookback, rebalance) in [
        (PyValue::int(0), "weekly"),
        (PyValue::Bool(true), "weekly"),
        (PyValue::Float(1.0), "weekly"),
        (PyValue::int(1), "Daily"),
        (PyValue::int(1), ""),
    ] {
        let error = rotation_targets(
            &close,
            &calendar_input,
            &lookback,
            &PyValue::int(1),
            &PyValue::string(rebalance),
        )
        .unwrap_err();
        assert_eq!(error.message(), "Invalid momentum schedule");
    }

    // Weekly skip + invalid top_k: rank_momentum is never reached, so no error.
    let one_week = [
        date(2024, 1, 1),
        date(2024, 1, 2),
        date(2024, 1, 3),
        date(2024, 1, 4),
        date(2024, 1, 5),
    ];
    let week_close = SymbolFrame::from_dates(
        one_week.iter().copied(),
        symbols(&["a", "b"]),
        vec![vec![10.0, 10.0]; 5],
    )
    .unwrap();
    assert!(rotation_targets(
        &week_close,
        &CalendarInput::from_dates(one_week.iter().copied()),
        &PyValue::int(1),
        &PyValue::Bool(true),
        &PyValue::string("weekly"),
    )
    .is_ok());

    // KeyError for a visited close date absent from the calendar.
    values[1][0] = 11.0;
    let mut absent = calendar.clone();
    absent[1] = date(2024, 1, 6);
    let close_absent = SymbolFrame::from_dates(
        absent.iter().copied(),
        symbols(&["510500", "510300"]),
        values,
    )
    .unwrap();
    let error = rotation_targets(
        &close_absent,
        &calendar_input,
        &PyValue::int(1),
        &PyValue::int(1),
        &PyValue::string("daily"),
    )
    .unwrap_err();
    assert_eq!(error.class_name(), "KeyError");
    assert_eq!(error.message(), "Timestamp('2024-01-06 00:00:00')");

    // Huge lookback -> pandas shift int64 overflow for a non-empty frame.
    let error = rotation_targets(
        &close,
        &calendar_input,
        &PyValue::Int(PyInt::parse("10000000000000000000").unwrap()),
        &PyValue::int(1),
        &PyValue::string("daily"),
    )
    .unwrap_err();
    assert_eq!(error.class_name(), "OverflowError");
    assert_eq!(error.message(), "int too big to convert");
}

#[test]
fn duplicate_symbols_and_nonfinite_scores_share_one_message() {
    let duplicate = MomentumSeries::new(vec![
        MomentumItem {
            symbol: "a".to_string(),
            score: 0.1,
        },
        MomentumItem {
            symbol: "a".to_string(),
            score: 0.2,
        },
    ]);
    for momentum in [
        duplicate,
        MomentumSeries::from_pairs([("a", f64::INFINITY)]),
        MomentumSeries::from_pairs([("a", f64::NEG_INFINITY)]),
    ] {
        let error = rank_momentum(&momentum, &PyValue::int(1)).unwrap_err();
        assert_eq!(
            error.message(),
            "Momentum values must be finite with unique symbols"
        );
    }
}

#[test]
fn json_serialization_keeps_original_names_and_order() {
    let output = rank_momentum(
        &MomentumSeries::from_pairs([("510500", 0.1), ("510300", 0.1), ("159915", -0.1)]),
        &PyValue::int(1),
    )
    .unwrap();
    assert_eq!(
        output.to_json(),
        concat!(
            r#"{"weights":{"510300":0.99,"510500":0.0,"159915":0.0},"ranks":["#,
            r#"{"symbol":"510300","rank":1,"score":0.1,"eligible":true,"target_weight":0.99},"#,
            r#"{"symbol":"510500","rank":2,"score":0.1,"eligible":true,"target_weight":0.0},"#,
            r#"{"symbol":"159915","rank":3,"score":-0.1,"eligible":false,"target_weight":0.0}]}"#
        )
    );
}
