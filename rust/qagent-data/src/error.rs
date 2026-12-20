//! Python-shaped errors for the data layer.
//!
//! Each error carries the Python exception class name and the exact `str(e)` text, so
//! callers can reproduce the original `ValueError: ...` boundaries and the warning texts
//! (`str(exc)` for `ValueError`/`TimeoutError`, otherwise the class name).

use std::fmt;

use qagent_core::StrategyError;

/// Exception class + `str(e)` raised by the ported data adapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataError {
    class: String,
    message: String,
}

impl DataError {
    /// `ValueError(message)`.
    pub fn value(message: impl Into<String>) -> Self {
        Self {
            class: "ValueError".to_string(),
            message: message.into(),
        }
    }

    /// `TimeoutError(message)`.
    pub fn timeout(message: impl Into<String>) -> Self {
        Self {
            class: "TimeoutError".to_string(),
            message: message.into(),
        }
    }

    /// Any named Python exception (`KeyError`, `JSONDecodeError`, `DateParseError`, ...).
    pub fn other(class: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            class: class.into(),
            message: message.into(),
        }
    }

    /// Python exception class name, e.g. `ValueError`.
    pub fn class_name(&self) -> &str {
        &self.class
    }

    /// `str(e)` of the original exception, without the class prefix.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// `true` for classes that are `ValueError` subclasses in Python (`ValueError`,
    /// pandas `DateParseError`, `json.JSONDecodeError`, `UnicodeDecodeError`).
    pub fn is_value_error(&self) -> bool {
        matches!(
            self.class.as_str(),
            "ValueError"
                | "DateParseError"
                | "JSONDecodeError"
                | "UnicodeDecodeError"
                | "UnicodeError"
        )
    }

    /// `true` when the original `isinstance(exc, (ValueError, TimeoutError))` holds.
    pub fn is_value_or_timeout(&self) -> bool {
        self.is_value_error() || self.class == "TimeoutError"
    }

    /// Text appended to `warnings` / `missing` error lists: `str(exc)` for
    /// `ValueError`/`TimeoutError`, otherwise `type(exc).__name__`.
    pub fn warn_text(&self) -> &str {
        if self.is_value_or_timeout() {
            &self.message
        } else {
            &self.class
        }
    }
}

impl From<StrategyError> for DataError {
    fn from(error: StrategyError) -> Self {
        Self {
            class: error.class_name().to_string(),
            message: error.message().to_string(),
        }
    }
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

impl std::error::Error for DataError {}

/// Provider-layer failure: the Python exception type name that the original would have
/// surfaced through `_call`'s `type(exc).__name__` (e.g. `ConnectionError`, `KeyError`,
/// `JSONDecodeError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderError {
    pub detail: String,
}

impl ProviderError {
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}
