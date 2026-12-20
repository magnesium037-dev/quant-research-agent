//! Python exception class + exact `str(e)` text for the paper unit.
//!
//! The original raises `ValueError`, `TimeoutError`, `ArithmeticError` and (through the
//! filesystem/store) `OSError`/`PermissionError`/`FileExistsError`; the CLI prints
//! `str(exc)` only for `ValueError`/`FileNotFoundError` and the class name otherwise.

use std::fmt;

use qagent_core::StrategyError;
use qagent_data::DataError;
use store::StoreError;

/// Python exception class name plus message, rendered like `type(exc).__name__` / `str(exc)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaperError {
    class: String,
    message: String,
}

impl PaperError {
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

    /// What `cli.main`'s `except Exception` prints: `str(exc)` for `ValueError` /
    /// `FileNotFoundError`, otherwise `type(exc).__name__`.
    pub fn cli_detail(&self) -> String {
        if self.class == "ValueError"
            || self.class == "FileNotFoundError"
            || self.class == "JSONDecodeError"
            || self.class == "UnicodeDecodeError"
        {
            self.message.clone()
        } else {
            self.class.clone()
        }
    }
}

impl fmt::Display for PaperError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

impl std::error::Error for PaperError {}

impl From<DataError> for PaperError {
    fn from(error: DataError) -> Self {
        Self::new(error.class_name().to_string(), error.message().to_string())
    }
}

impl From<StrategyError> for PaperError {
    fn from(error: StrategyError) -> Self {
        Self::new(error.class_name().to_string(), error.message().to_string())
    }
}

impl From<StoreError> for PaperError {
    fn from(error: StoreError) -> Self {
        // Store errors render `TypeName: message`; keep the original class/message.
        let text = error.to_string();
        match text.split_once(": ") {
            Some((class, message)) => Self::new(class.to_string(), message.to_string()),
            None => Self::new(text.clone(), text),
        }
    }
}

pub type PaperResult<T> = Result<T, PaperError>;
