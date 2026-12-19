//! Errors shaped like the Python exceptions the original raises.
//!
//! `Display` gives `TypeName: message` (`ValueError: 记忆不存在`,
//! `sqlite3.IntegrityError: FOREIGN KEY constraint failed`, ...), the same text the
//! original's callers see through `str(e)` and the recorded error text.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    /// Exception class: `ValueError`, `sqlite3.IntegrityError`, ...
    pub class: String,
    /// `str(e)` of the original exception.
    pub message: String,
}

impl StoreError {
    pub fn new(class: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            class: class.into(),
            message: message.into(),
        }
    }

    pub fn value(message: impl Into<String>) -> Self {
        Self::new("ValueError", message)
    }

    pub fn programming(message: impl Into<String>) -> Self {
        Self::new("sqlite3.ProgrammingError", message)
    }

    pub fn integrity(message: impl Into<String>) -> Self {
        Self::new("sqlite3.IntegrityError", message)
    }

    pub fn database(message: impl Into<String>) -> Self {
        Self::new("sqlite3.DatabaseError", message)
    }

    /// `python_class: message` read back into a `StoreError` (used by the JSON driver).
    pub fn parse(text: &str) -> Self {
        match text.split_once(": ") {
            Some((class, message)) => Self::new(class, message),
            None => Self::new("Error", text),
        }
    }

    /// Map a `rusqlite` error to the exception class Python's `sqlite3` raises.
    pub fn from_rusqlite(error: rusqlite::Error) -> Self {
        match error {
            rusqlite::Error::SqliteFailure(err, message) => {
                let class = match err.code {
                    rusqlite::ErrorCode::ConstraintViolation => "sqlite3.IntegrityError",
                    rusqlite::ErrorCode::DatabaseBusy
                    | rusqlite::ErrorCode::DatabaseLocked
                    | rusqlite::ErrorCode::ReadOnly
                    | rusqlite::ErrorCode::DiskFull
                    | rusqlite::ErrorCode::SystemIoFailure => "sqlite3.OperationalError",
                    _ => "sqlite3.DatabaseError",
                };
                let text = message.unwrap_or_else(|| err.to_string());
                Self::new(class, text)
            }
            rusqlite::Error::Utf8Error(_, _) => {
                Self::new("sqlite3.OperationalError", "Could not decode to UTF-8")
            }
            other => Self::new("sqlite3.DatabaseError", other.to_string()),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

impl std::error::Error for StoreError {}
