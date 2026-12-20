//! Shared offline fixtures for the paper integration tests (mirroring tests/test_paper.py).
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use jiff::civil::Date;
use qagent_data::time::parse_py_date;
use qagent_paper::{HistoryInput, Json, SYMBOLS};

pub fn base_calendar() -> Vec<Date> {
    let start = parse_py_date("2023-08-01").unwrap();
    let end = parse_py_date("2024-03-01").unwrap();
    let mut dates = Vec::new();
    let mut day = start;
    while day <= end {
        let weekday = day.weekday();
        if weekday != jiff::civil::Weekday::Saturday && weekday != jiff::civil::Weekday::Sunday {
            dates.push(day);
        }
        day = day.tomorrow().unwrap();
    }
    dates
}

pub fn short_calendar() -> Vec<Date> {
    base_calendar()
        .into_iter()
        .filter(|date| !(date.year() == 2023 && date.month() == 12 && date.day() == 29))
        .collect()
}

fn linear_rows(length: usize, step: f64) -> Vec<[f64; 5]> {
    (0..length)
        .map(|i| {
            let value = 10.0 + i as f64 * step;
            [value, value + 1.0, value - 1.0, value, 1000.0]
        })
        .collect()
}

/// `base` recipe: first two symbols rise 0.02/session, the rest fall 0.01.
pub fn base_histories(source: &str) -> BTreeMap<String, HistoryInput> {
    let calendar = base_calendar();
    let mut histories = BTreeMap::new();
    for (number, symbol) in SYMBOLS.iter().enumerate() {
        let step = if number < 2 { 0.02 } else { -0.01 };
        histories.insert(
            (*symbol).to_string(),
            HistoryInput {
                dates: calendar.clone(),
                rows: linear_rows(calendar.len(), step),
                adjust: Some("hfq".to_string()),
                source: Some(source.to_string()),
            },
        );
    }
    histories
}

fn index_of(dates: &[Date], text: &str) -> Option<usize> {
    let target = parse_py_date(text).ok()?;
    dates.iter().position(|date| *date == target)
}

/// `gap`: 2024-01-01 OHLC x20 (the test's gap/open jump).
pub fn gap_histories() -> BTreeMap<String, HistoryInput> {
    let mut histories = base_histories("synthetic fixture");
    let calendar = base_calendar();
    let index = index_of(&calendar, "2024-01-01").unwrap();
    for history in histories.values_mut() {
        for value in history.rows[index].iter_mut().take(4) {
            *value *= 20.0;
        }
    }
    histories
}

/// `switch`: 2024-01-05 rotation changes the ranked symbols.
pub fn switch_histories() -> BTreeMap<String, HistoryInput> {
    let mut histories = base_histories("synthetic fixture");
    let calendar = base_calendar();
    let index = index_of(&calendar, "2024-01-05").unwrap();
    for symbol in &SYMBOLS[..2] {
        histories.get_mut(*symbol).unwrap().rows[index] = [1.0, 2.0, 0.5, 1.0, 1000.0];
    }
    for symbol in &SYMBOLS[2..4] {
        histories.get_mut(*symbol).unwrap().rows[index] = [40.0, 41.0, 39.0, 40.0, 1000.0];
    }
    histories
}

/// `future`: rows from 2024-01-03 on are mutated (must never influence the observed target).
pub fn future_histories() -> BTreeMap<String, HistoryInput> {
    let mut histories = base_histories("synthetic fixture");
    let calendar = base_calendar();
    let start = index_of(&calendar, "2024-01-03").unwrap();
    for history in histories.values_mut() {
        for row in history.rows.iter_mut().skip(start) {
            for value in row.iter_mut().take(4) {
                *value *= 7777.0;
            }
        }
    }
    histories
}

/// `short`: no 2023-12-29 session, all closes fall 0.10/session -> non-positive momentum.
pub fn short_histories() -> (Vec<Date>, BTreeMap<String, HistoryInput>) {
    let calendar = short_calendar();
    let mut histories = BTreeMap::new();
    let rows: Vec<[f64; 5]> = (0..calendar.len())
        .map(|i| {
            let value = 100.0 - i as f64 * 0.1;
            [value, value + 1.0, value - 1.0, value, 1000.0]
        })
        .collect();
    for symbol in SYMBOLS {
        histories.insert(
            symbol.to_string(),
            HistoryInput {
                dates: calendar.clone(),
                rows: rows.clone(),
                adjust: Some("hfq".to_string()),
                source: Some("synthetic fixture".to_string()),
            },
        );
    }
    (calendar, histories)
}

pub fn temp_home(prefix: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let serial = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "qagent-paper-{prefix}-{}-{serial}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A fixed clock date for `create_session` (`_today`).
pub struct FixedToday {
    date: Date,
}

impl FixedToday {
    pub fn new(text: &str) -> Self {
        Self {
            date: parse_py_date(text).unwrap(),
        }
    }
}

impl qagent_data::time::Clock for FixedToday {
    fn now_utc(&self) -> qagent_data::time::PyDateTime {
        qagent_data::time::PyDateTime::utc_midnight(
            self.date.year(),
            self.date.month() as u8,
            self.date.day() as u8,
        )
    }
}

pub fn session_id(seed: u8) -> String {
    format!("{:030x}{:02x}", 0u128, seed)
}

pub fn int(seed: i64) -> Json {
    Json::int(seed)
}

/// Walk an object path (`cursor`, `last_step`, `outcome`, ...).
pub fn at<'a>(value: &'a Json, path: &[&str]) -> &'a Json {
    let mut current = value;
    for key in path {
        current = current
            .get(key)
            .unwrap_or_else(|| panic!("missing path segment {key:?} in {}", value.dumps()));
    }
    current
}

pub fn num(value: &Json) -> f64 {
    match value {
        Json::Float(number) => *number,
        Json::Int(digits) => digits.parse().unwrap(),
        other => panic!("not a number: {}", other.dumps()),
    }
}

pub fn text(value: &Json) -> &str {
    value.as_str().expect("string value")
}

pub fn date_is(date: Date, text: &str) -> bool {
    parse_py_date(text)
        .map(|target| target == date)
        .unwrap_or(false)
}
