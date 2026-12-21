//! Injected market-data provider for `create_episode` (`get_calendar` plus
//! `get_history` / `paper_data.get_tencent_history`).
//!
//! `qagent_data::DataClient` backs the production adapter; tests and the differential
//! driver use synthetic fixtures. No network code lives in this crate.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use jiff::civil::Date;
use qagent_data::client::{DataClient, HistoryFrame};
use qagent_data::time::{format_date, parse_py_date, Clock};

use crate::error::{EpisodeError, EpisodeResult};

/// `history_source` choices in `create_episode` / `episode create --source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistorySource {
    Akshare,
    Tencent,
}

impl HistorySource {
    pub fn as_str(&self) -> &'static str {
        match self {
            HistorySource::Akshare => "akshare",
            HistorySource::Tencent => "tencent",
        }
    }

    pub fn parse(value: &str) -> Option<HistorySource> {
        match value {
            "akshare" => Some(HistorySource::Akshare),
            "tencent" => Some(HistorySource::Tencent),
            _ => None,
        }
    }
}

/// Raw daily history injected into `create_episode`: dates and `[Open, High, Low, Close,
/// Volume]` rows in the frame's order plus the original `DataFrame.attrs` fields that the
/// snapshot metadata keeps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryInput {
    pub dates: Vec<Date>,
    pub rows: Vec<[f64; 5]>,
    /// `attrs["adjust"]`; `None` means absent (injected histories default to `"hfq"`).
    pub adjust: Option<String>,
    /// `attrs["source"]`; `None` means absent (metadata default `"injected_synthetic"`).
    pub source: Option<String>,
    /// `attrs["fetched_at"]`; `None` means absent (`""`).
    pub fetched_at: Option<String>,
}

impl HistoryInput {
    pub fn new(dates: Vec<Date>, rows: Vec<[f64; 5]>) -> Self {
        Self {
            dates,
            rows,
            adjust: Some("hfq".to_string()),
            source: None,
            fetched_at: None,
        }
    }

    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    pub fn with_adjust(mut self, adjust: impl Into<String>) -> Self {
        self.adjust = Some(adjust.into());
        self
    }

    pub fn with_fetched_at(mut self, fetched_at: impl Into<String>) -> Self {
        self.fetched_at = Some(fetched_at.into());
        self
    }
}

impl From<&HistoryFrame> for HistoryInput {
    fn from(frame: &HistoryFrame) -> Self {
        let dates = frame.dates();
        let rows = (0..frame.len())
            .map(|row| {
                [
                    frame.frame.open()[row],
                    frame.frame.high()[row],
                    frame.frame.low()[row],
                    frame.frame.close()[row],
                    frame.frame.volume()[row],
                ]
            })
            .collect();
        Self {
            dates,
            rows,
            adjust: Some(frame.attrs.adjust.clone()),
            source: Some(frame.attrs.source.clone()),
            fetched_at: Some(frame.attrs.fetched_at.clone()),
        }
    }
}

/// `get_calendar` + history behind one injectable trait.
pub trait EpisodeDataProvider: Send + Sync {
    /// Raw trading calendar dates (the caller runs `validate_calendar` on them).
    fn get_calendar(&self) -> EpisodeResult<Vec<Date>>;
    /// Daily history for `symbol` between `start` and `end` (inclusive, `YYYY-MM-DD`),
    /// `adjust = "hfq"`; the source is explicit and never falls back to the other provider.
    fn get_history(
        &self,
        source: HistorySource,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> EpisodeResult<HistoryInput>;

    /// Clock used by the provider (production adapters return their injected clock so
    /// `create_episode` can default `_today()`/`created_at` to the same source when no
    /// explicit `options.clock` is supplied).
    fn clock(&self) -> Option<Arc<dyn Clock>> {
        None
    }
}

/// Production adapter over `qagent_data::DataClient`.
pub struct DataClientProvider {
    pub client: Arc<DataClient>,
    pub clock: Arc<dyn Clock>,
}

impl DataClientProvider {
    pub fn new(client: Arc<DataClient>, clock: Arc<dyn Clock>) -> Self {
        Self { client, clock }
    }
}

impl EpisodeDataProvider for DataClientProvider {
    fn clock(&self) -> Option<Arc<dyn Clock>> {
        Some(self.clock.clone())
    }

    fn get_calendar(&self) -> EpisodeResult<Vec<Date>> {
        let calendar = self.client.get_calendar()?;
        Ok(calendar.dates().to_vec())
    }

    fn get_history(
        &self,
        source: HistorySource,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> EpisodeResult<HistoryInput> {
        // Validate the date text exactly like `data._date` / `paper_data._date`.
        let start_date = parse_py_date(start)?;
        let end_date = parse_py_date(end)?;
        let start_iso = format_date(start_date);
        let end_iso = format_date(end_date);
        let frame = match source {
            HistorySource::Akshare => self
                .client
                .get_history(symbol, &start_iso, &end_iso, adjust)?,
            HistorySource::Tencent => self
                .client
                .get_tencent_history(symbol, &start_iso, &end_iso, adjust)?,
        };
        Ok(HistoryInput::from(&frame))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderCall {
    pub source: String,
    pub symbol: String,
    pub start: String,
    pub end: String,
    pub adjust: String,
}

/// Offline fixture provider: fixed frames/calendar, optional per-symbol history error and
/// call recording.
pub struct FixtureProvider {
    pub calendar: Vec<Date>,
    pub frames: BTreeMap<String, HistoryInput>,
    /// Per-symbol error message raised by `get_history` (the original catches everything in
    /// the per-symbol create loop and collapses it to the generic message).
    pub history_errors: BTreeMap<String, String>,
    pub calendar_error: Option<EpisodeError>,
    pub calls: Mutex<Vec<ProviderCall>>,
    pub calendar_calls: AtomicUsize,
}

impl FixtureProvider {
    pub fn new(calendar: Vec<Date>, frames: BTreeMap<String, HistoryInput>) -> Self {
        Self {
            calendar,
            frames,
            history_errors: BTreeMap::new(),
            calendar_error: None,
            calls: Mutex::new(Vec::new()),
            calendar_calls: AtomicUsize::new(0),
        }
    }

    pub fn take_calls(&self) -> Vec<ProviderCall> {
        std::mem::take(
            &mut *self
                .calls
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        )
    }

    pub fn calendar_calls(&self) -> usize {
        self.calendar_calls.load(Ordering::SeqCst)
    }
}

impl EpisodeDataProvider for FixtureProvider {
    fn get_calendar(&self) -> EpisodeResult<Vec<Date>> {
        self.calendar_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = &self.calendar_error {
            return Err(error.clone());
        }
        Ok(self.calendar.clone())
    }

    fn get_history(
        &self,
        source: HistorySource,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> EpisodeResult<HistoryInput> {
        self.calls
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(ProviderCall {
                source: source.as_str().to_string(),
                symbol: symbol.to_string(),
                start: start.to_string(),
                end: end.to_string(),
                adjust: adjust.to_string(),
            });
        if let Some(message) = self.history_errors.get(symbol) {
            return Err(EpisodeError::value(message.clone()));
        }
        let frame = self
            .frames
            .get(symbol)
            .cloned()
            .ok_or_else(|| EpisodeError::value("fixture history missing"))?;
        // Like the real adapters / the Python test mock, return only the requested range.
        let start_date = parse_py_date(start)?;
        let end_date = parse_py_date(end)?;
        let mut dates = Vec::new();
        let mut rows = Vec::new();
        for (index, date) in frame.dates.iter().enumerate() {
            if *date >= start_date && *date <= end_date {
                dates.push(*date);
                if let Some(row) = frame.rows.get(index) {
                    rows.push(*row);
                }
            }
        }
        Ok(HistoryInput {
            dates,
            rows,
            adjust: frame.adjust.clone(),
            source: frame.source.clone(),
            fetched_at: frame.fetched_at.clone(),
        })
    }
}
