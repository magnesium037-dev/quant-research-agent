//! Errors shaped like the Python exceptions the original raises.
//!
//! `Display` gives `TypeName: message` (`ValueError: 摘要须为1–4000字符`,
//! `OSError: ...`, ...), the same text the original's callers see through `str(e)`.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryError {
    /// Exception class: `ValueError`, `KeyError`, `OSError`, `TypeError`, ...
    pub class: String,
    /// `str(e)` of the original exception.
    pub message: String,
}

impl MemoryError {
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

    /// `KeyError(key)`: `str(e)` is `repr(key)`; callers pass the already-rendered text.
    pub fn key(message: impl Into<String>) -> Self {
        Self::new("KeyError", message)
    }

    /// `OSError(message)`.
    pub fn os(message: impl Into<String>) -> Self {
        Self::new("OSError", message)
    }

    pub fn class_name(&self) -> &str {
        &self.class
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// `python_class: message` read back into a `MemoryError` (used by the fixture driver).
    pub fn parse(text: &str) -> Self {
        match text.split_once(": ") {
            Some((class, message)) => Self::new(class, message),
            None => Self::new("Error", text),
        }
    }

    /// True for the exception classes the original catches around `store.get_run` in
    /// `prepare_memory` (`ValueError`, `KeyError`, `AttributeError`).
    pub fn is_missing_record(&self) -> bool {
        matches!(
            self.class.as_str(),
            "ValueError" | "KeyError" | "AttributeError"
        )
    }
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

impl std::error::Error for MemoryError {}
