//! Python exception class + exact `str(e)` text for the episode unit.
//!
//! `episode.py` raises `ValueError` for validation, `TimeoutError` for the bounded lock and
//! `ArithmeticError` for the account invariant. The bounded tools return `{"error": ...}`
//! rows at the agent boundary; the original exception classes are kept here so the
//! differential and CLI can render the same text.

use std::fmt;

use qagent_core::StrategyError;
use qagent_data::DataError;

/// Python exception class name plus message, rendered like `type(exc).__name__` / `str(exc)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EpisodeError {
    class: String,
    message: String,
}

impl EpisodeError {
    pub fn new(class: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            class: class.into(),
            message: message.into(),
        }
    }

    pub fn value(message: impl Into<String>) -> Self {
        Self::new("ValueError", message)
    }

    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new("TimeoutError", message)
    }

    pub fn arithmetic(message: impl Into<String>) -> Self {
        Self::new("ArithmeticError", message)
    }

    pub fn type_error(message: impl Into<String>) -> Self {
        Self::new("TypeError", message)
    }

    pub fn os_error(message: impl Into<String>) -> Self {
        Self::new("OSError", message)
    }

    /// `type(exc).__name__`.
    pub fn class_name(&self) -> &str {
        &self.class
    }

    /// `str(exc)`.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// `TypeName: message` (the differential text convention).
    pub fn text(&self) -> String {
        format!("{}: {}", self.class, self.message)
    }
}

impl fmt::Display for EpisodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

impl std::error::Error for EpisodeError {}

impl From<DataError> for EpisodeError {
    fn from(error: DataError) -> Self {
        Self::new(error.class_name().to_string(), error.message().to_string())
    }
}

impl From<StrategyError> for EpisodeError {
    fn from(error: StrategyError) -> Self {
        Self::new(error.class_name().to_string(), error.message().to_string())
    }
}

impl From<qagent_paper::PaperError> for EpisodeError {
    fn from(error: qagent_paper::PaperError) -> Self {
        Self::new(error.class_name().to_string(), error.message().to_string())
    }
}

pub type EpisodeResult<T> = Result<T, EpisodeError>;
