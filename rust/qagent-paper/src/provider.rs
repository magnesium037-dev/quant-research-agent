//! Injected market-data provider for `create_session` (the `data.get_history` /
//! `paper_data.get_tencent_history` / `data.get_calendar` boundary).
//!
//! `qagent_data::DataClient` implements the production path through [`DataClientProvider`];
//! tests and the differential driver use synthetic fake providers. No network code lives in
//! this crate.

use std::sync::Arc;

use jiff::civil::Date;
use qagent_data::client::{DataClient, HistoryFrame};
use qagent_data::time::{parse_py_date, Clock};

use crate::error::{PaperError, PaperResult};

/// `history_source` choices in `paper.create_session` / `paper create --source`.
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

/// Raw daily history injected into `create_session` (the restricted slice of the original
/// pandas DataFrame): rows are `[Open, High, Low, Close, Volume]` in the frame's own order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryInput {
    pub dates: Vec<Date>,
    pub rows: Vec<[f64; 5]>,
    /// `DataFrame.attrs["adjust"]`; `None` means absent (treated as `"hfq"` by the original).
    pub adjust: Option<String>,
    /// `DataFrame.attrs["source"]`; `None` means absent.
    pub source: Option<String>,
}

impl HistoryInput {
    /// Build from already-validated order: dates and rows must align.
    pub fn new(dates: Vec<Date>, rows: Vec<[f64; 5]>) -> Self {
        Self {
            dates,
            rows,
            adjust: Some("hfq".to_string()),
            source: None,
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
        }
    }
}

/// `get_calendar()` + `get_history`/`get_tencent_history` behind one injectable trait.
pub trait PaperDataProvider: Send + Sync {
    /// Raw trading calendar dates (the caller runs `validate_calendar` on them).
    fn get_calendar(&self) -> PaperResult<Vec<Date>>;
    /// Daily history for `symbol` between `start` and `end` (inclusive, `YYYY-MM-DD`),
    /// `adjust = "hfq"`; the source is explicit and never falls back to the other provider.
    fn get_history(
        &self,
        source: HistorySource,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> PaperResult<HistoryInput>;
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

impl PaperDataProvider for DataClientProvider {
    fn get_calendar(&self) -> PaperResult<Vec<Date>> {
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
    ) -> PaperResult<HistoryInput> {
        // Validate the date text exactly like `data._date` / `paper_data._date`.
        let start_date = parse_py_date(start)?;
        let end_date = parse_py_date(end)?;
        let start_iso = qagent_data::time::format_date(start_date);
        let end_iso = qagent_data::time::format_date(end_date);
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

/// Test/offline provider: reads a fixed fixture map and records the calls it received.
pub struct FixtureProvider {
    pub calendar: Vec<Date>,
    pub frames: std::collections::BTreeMap<String, HistoryInput>,
    pub calendar_error: Option<PaperError>,
    pub history_errors: std::collections::BTreeMap<String, PaperError>,
    pub calls: std::sync::Mutex<Vec<ProviderCall>>,
    pub calendar_calls: std::sync::atomic::AtomicUsize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderCall {
    pub source: String,
    pub symbol: String,
    pub start: String,
    pub end: String,
    pub adjust: String,
}

impl FixtureProvider {
    pub fn new(
        calendar: Vec<Date>,
        frames: std::collections::BTreeMap<String, HistoryInput>,
    ) -> Self {
        Self {
            calendar,
            frames,
            calendar_error: None,
            history_errors: std::collections::BTreeMap::new(),
            calls: std::sync::Mutex::new(Vec::new()),
            calendar_calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    pub fn take_calls(&self) -> Vec<ProviderCall> {
        std::mem::take(&mut *self.calls.lock().unwrap_or_else(|p| p.into_inner()))
    }

    pub fn calendar_calls(&self) -> usize {
        self.calendar_calls
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl PaperDataProvider for FixtureProvider {
    fn get_calendar(&self) -> PaperResult<Vec<Date>> {
        self.calendar_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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
    ) -> PaperResult<HistoryInput> {
        self.calls
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(ProviderCall {
                source: source.as_str().to_string(),
                symbol: symbol.to_string(),
                start: start.to_string(),
                end: end.to_string(),
                adjust: adjust.to_string(),
            });
        if let Some(error) = self.history_errors.get(symbol) {
            return Err(error.clone());
        }
        let frame = self
            .frames
            .get(symbol)
            .cloned()
            .ok_or_else(|| PaperError::value("fixture history missing"))?;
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
        })
    }
}

/// Parse a calendar date string the way `paper.create_session` does: `date.fromisoformat`
/// error text passes through, then `isoformat() != text` becomes the fixed range message.
pub fn parse_start_date(value: &str) -> PaperResult<Date> {
    match parse_py_date(value) {
        Ok(date) => Ok(date),
        Err(error) => Err(PaperError::value(error.message().to_string())),
    }
}
