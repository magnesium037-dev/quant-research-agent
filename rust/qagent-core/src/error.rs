//! Errors shaped like the Python exceptions the original raises.
//!
//! `Display` gives `TypeName: message`, the same text the original's callers see through
//! the recorded error text (`ValueError: Invalid trading calendar`,
//! `KeyError: Timestamp('2024-01-06 00:00:00')`, ...). `class_name` and `message` expose
//! the two halves separately for structured JSON and for CLI error boundaries.

use std::fmt;

/// Exception class + `str(e)` of a failure raised by the ported strategy rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrategyError {
    /// Python `ValueError` (strategy-domain validation failure).
    ValueError(String),
    /// Python `TypeError` (kept for future ports; the strategy rules raise no TypeError
    /// on their typed Rust inputs).
    TypeError(String),
    /// Python `KeyError` (`calendar.get_loc(day)` in `rotation_targets`).
    KeyError(String),
    /// Python `IndexError` (`calendar[get_loc(day) + 1]` past the calendar end).
    IndexError(String),
    /// Python `OverflowError` (huge `top_k` / `lookback` integers).
    OverflowError(String),
}

impl StrategyError {
    /// Python exception class name, e.g. `ValueError`.
    pub fn class_name(&self) -> &'static str {
        match self {
            Self::ValueError(_) => "ValueError",
            Self::TypeError(_) => "TypeError",
            Self::KeyError(_) => "KeyError",
            Self::IndexError(_) => "IndexError",
            Self::OverflowError(_) => "OverflowError",
        }
    }

    /// `str(e)` of the original exception, without the class prefix.
    pub fn message(&self) -> &str {
        match self {
            Self::ValueError(message)
            | Self::TypeError(message)
            | Self::KeyError(message)
            | Self::IndexError(message)
            | Self::OverflowError(message) => message,
        }
    }

    /// `ValueError(message)`.
    pub fn value(message: impl Into<String>) -> Self {
        Self::ValueError(message.into())
    }

    /// `OverflowError(message)`.
    pub fn overflow(message: impl Into<String>) -> Self {
        Self::OverflowError(message.into())
    }
}

impl fmt::Display for StrategyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.class_name(), self.message())
    }
}

impl std::error::Error for StrategyError {}
