//! Wiring between `qagent-data`'s injectable market provider and [`BacktestProvider`].
//!
//! `MarketDataProvider<M>` adapts any `qagent_data::MarketData` (production: `DataClient`
//! with `HttpAkSource`/`ReqwestTransport`/`SystemClock`; tests: synthetic `MarketData` with
//! fixed calendar/history and a `FixedClock`). It is a thin adapter only: it adds no data of
//! its own and never touches the network.
//!
//! * `market_today` = `now_utc().to_offset(+08:00).date()`, matching
//!   `datetime.now(timezone(timedelta(hours=8))).date()`; `run_backtest` subtracts one day.
//! * `get_calendar` = `DataClient::get_calendar()` -> the validated `TradingCalendar`,
//!   converted back to a normalized `CalendarInput` for `backtest.py`'s inline checks.
//! * `get_history` = `DataClient::get_history(symbol, start, end, adjust)`; the returned
//!   `DailyFrame` is converted back to raw input so `run_backtest` still calls
//!   `validate_frame` against the exact `expected` sessions (the data layer already
//!   validates values/OHLC/range first, as `data.get_history` does in Python). `attrs` are
//!   built in the original `get_history` order (`source`, `fetched_at`, `adjust`, `symbol`,
//!   plus `limitation` when the Tencent history source sets it).

use jiff::civil::Date;
use qagent_core::{CalendarInput, FrameInput};
use qagent_data::{MarketData, MARKET_OFFSET};

use crate::error::BacktestError;
use crate::json::Json;
use crate::run::{BacktestProvider, History};

/// Adapter from `qagent_data::MarketData` to [`BacktestProvider`].
#[derive(Debug, Clone, Copy)]
pub struct MarketDataProvider<M: MarketData> {
    inner: M,
}

impl<M: MarketData> MarketDataProvider<M> {
    /// Wrap an injected market provider.
    pub fn new(inner: M) -> Self {
        Self { inner }
    }

    /// Borrow the wrapped provider.
    pub fn inner(&self) -> &M {
        &self.inner
    }

    /// Consume the adapter and return the wrapped provider.
    pub fn into_inner(self) -> M {
        self.inner
    }
}

impl<M: MarketData> BacktestProvider for MarketDataProvider<M> {
    fn market_today(&self) -> Date {
        self.inner.now_utc().to_offset(MARKET_OFFSET).date()
    }

    fn get_calendar(&self) -> Result<CalendarInput, BacktestError> {
        let calendar = self.inner.get_calendar().map_err(BacktestError::from)?;
        Ok(CalendarInput::from(&calendar))
    }

    fn get_history(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        adjust: &str,
    ) -> Result<History, BacktestError> {
        let history = self
            .inner
            .get_history(symbol, start, end, adjust)
            .map_err(BacktestError::from)?;
        let attrs = history.attrs;
        let mut entries: Vec<(String, Json)> = vec![
            ("source".to_string(), Json::str(attrs.source.clone())),
            (
                "fetched_at".to_string(),
                Json::str(attrs.fetched_at.clone()),
            ),
            ("adjust".to_string(), Json::str(attrs.adjust.clone())),
            ("symbol".to_string(), Json::str(attrs.symbol.clone())),
        ];
        if let Some(limitation) = &attrs.limitation {
            entries.push(("limitation".to_string(), Json::str(limitation.clone())));
        }
        Ok(History {
            frame: FrameInput::from(&history.frame),
            attrs: entries,
        })
    }
}
