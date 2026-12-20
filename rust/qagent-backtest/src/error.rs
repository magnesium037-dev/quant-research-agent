//! Python-style error values: the original exception class name plus the exact `str(exc)`
//! message. `Display` renders `"ClassName: message"` (the convention used by the Rust port
//! crates); `message()` is what `run_backtest` writes into a failed experiment record and
//! `class_name()` is what the CLI/agent boundary would report.

use std::fmt;

use qagent_core::StrategyError;
use qagent_data::DataError;

/// A Python exception as `(class_name, message)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacktestError {
    class: String,
    message: String,
}

impl BacktestError {
    /// Build an error with an explicit Python class name and message.
    pub fn new(class: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            class: class.into(),
            message: message.into(),
        }
    }

    /// `ValueError(message)`.
    pub fn value(message: impl Into<String>) -> Self {
        Self::new("ValueError", message)
    }

    /// `ArithmeticError(message)`.
    pub fn arithmetic(message: impl Into<String>) -> Self {
        Self::new("ArithmeticError", message)
    }

    /// `OverflowError(message)`.
    pub fn overflow(message: impl Into<String>) -> Self {
        Self::new("OverflowError", message)
    }

    /// `ZeroDivisionError(message)`.
    pub fn zero_division(message: impl Into<String>) -> Self {
        Self::new("ZeroDivisionError", message)
    }

    /// `IndexError(message)`.
    pub fn index(message: impl Into<String>) -> Self {
        Self::new("IndexError", message)
    }

    /// `TimeoutError(message)`.
    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new("TimeoutError", message)
    }

    /// Python exception class name (`ValueError`, `ArithmeticError`, `OverflowError`, ...).
    pub fn class_name(&self) -> &str {
        &self.class
    }

    /// Python `str(exc)`.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for BacktestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

impl std::error::Error for BacktestError {}

impl From<StrategyError> for BacktestError {
    fn from(error: StrategyError) -> Self {
        Self::new(error.class_name(), error.message())
    }
}

impl From<DataError> for BacktestError {
    fn from(error: DataError) -> Self {
        Self::new(error.class_name(), error.message())
    }
}
