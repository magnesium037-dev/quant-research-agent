//! Errors shaped like the Python exceptions the original raises.
//!
//! [`PlanningError::text`] renders `TypeName: message` — the same text the recorded cases use
//! (`ValueError: 持仓字段仅支持 ...`, `ArithmeticError: 计划违反现金或只做多约束`).

use std::fmt;

/// Python exception class of a [`PlanningError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    ValueError,
    TypeError,
    KeyError,
    AttributeError,
    ArithmeticError,
    OverflowError,
    TimeoutError,
    RuntimeError,
}

impl ErrorKind {
    /// The Python class name, as it appears in `str(type(exc).__name__)`.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::ValueError => "ValueError",
            ErrorKind::TypeError => "TypeError",
            ErrorKind::KeyError => "KeyError",
            ErrorKind::AttributeError => "AttributeError",
            ErrorKind::ArithmeticError => "ArithmeticError",
            ErrorKind::OverflowError => "OverflowError",
            ErrorKind::TimeoutError => "TimeoutError",
            ErrorKind::RuntimeError => "RuntimeError",
        }
    }

    /// Read a `Class: message` prefix back (used by the JSON driver and by injected stores).
    pub fn parse(name: &str) -> Option<ErrorKind> {
        Some(match name {
            "ValueError" => ErrorKind::ValueError,
            "TypeError" => ErrorKind::TypeError,
            "KeyError" => ErrorKind::KeyError,
            "AttributeError" => ErrorKind::AttributeError,
            "ArithmeticError" => ErrorKind::ArithmeticError,
            "OverflowError" => ErrorKind::OverflowError,
            "TimeoutError" => ErrorKind::TimeoutError,
            "RuntimeError" => ErrorKind::RuntimeError,
            _ => return None,
        })
    }
}

/// An exception from the original's domain: class + `str(exc)` message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanningError {
    kind: ErrorKind,
    message: String,
}

impl PlanningError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        PlanningError {
            kind,
            message: message.into(),
        }
    }

    pub fn value(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::ValueError, message)
    }

    pub fn type_error(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::TypeError, message)
    }

    pub fn attribute(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::AttributeError, message)
    }

    pub fn arithmetic(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::ArithmeticError, message)
    }

    pub fn overflow(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::OverflowError, message)
    }

    /// `KeyError(key)`: `str(exc)` is the key's `repr`, so `'action'` (with quotes).
    pub fn key_error(key: &str) -> Self {
        let mut message = String::from("'");
        for c in key.chars() {
            match c {
                '\'' => message.push_str("\\'"),
                '\\' => message.push_str("\\\\"),
                '\n' => message.push_str("\\n"),
                '\r' => message.push_str("\\r"),
                '\t' => message.push_str("\\t"),
                _ => message.push(c),
            }
        }
        message.push('\'');
        Self::new(ErrorKind::KeyError, message)
    }

    /// `AttributeError: '<type>' object has no attribute '<name>'`.
    pub fn missing_attr(type_name: &str, name: &str) -> Self {
        Self::attribute(format!("'{type_name}' object has no attribute '{name}'"))
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// `str(exc)` of the original exception (for `KeyError`, the quoted key).
    pub fn message(&self) -> &str {
        &self.message
    }

    /// `TypeName: message`, matching the recorded error text.
    pub fn text(&self) -> String {
        format!("{}: {}", self.kind.as_str(), self.message)
    }

    /// Read `TypeName: message` back into an error (unknown classes become `ValueError`).
    pub fn parse(text: &str) -> Self {
        match text.split_once(": ") {
            Some((kind, message)) => match ErrorKind::parse(kind) {
                Some(kind) => Self::new(kind, message),
                None => Self::new(ErrorKind::ValueError, text),
            },
            None => Self::new(ErrorKind::ValueError, text),
        }
    }
}

impl fmt::Display for PlanningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.as_str(), self.message)
    }
}

impl std::error::Error for PlanningError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_texts_match_python_shape() {
        assert_eq!(
            PlanningError::value("非法目标权重").text(),
            "ValueError: 非法目标权重"
        );
        assert_eq!(
            PlanningError::key_error("action").text(),
            "KeyError: 'action'"
        );
        assert_eq!(
            PlanningError::arithmetic("计划违反现金或只做多约束").text(),
            "ArithmeticError: 计划违反现金或只做多约束"
        );
        assert_eq!(
            PlanningError::missing_attr("NoneType", "get").text(),
            "AttributeError: 'NoneType' object has no attribute 'get'"
        );
        assert_eq!(
            PlanningError::parse("TypeError: x").kind(),
            ErrorKind::TypeError
        );
    }
}
