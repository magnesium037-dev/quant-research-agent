//! Python-shaped errors for the direct port of `agent.py`.
//!
//! The original projects exceptions as `str(exc)` when `isinstance(exc, ValueError)` and as
//! `type(exc).__name__` otherwise. [`AgentError`] keeps the class, message, and the
//! ValueError-family flag so both projections are exact at the boundary.

use std::fmt;

use qagent_backtest::BacktestError;
use qagent_data::DataError;
use qagent_llm::ModelError;
use qagent_materials::MaterialError;
use qagent_memory::MemoryError;
use qagent_paper::PaperError;
use qagent_planning::PlanningError;
use store::StoreError;

/// Python exception class family: `ValueError` and its common subclasses are shown by
/// message, everything else by class name.
pub fn is_value_error_class(class: &str) -> bool {
    matches!(
        class,
        "ValueError" | "JSONDecodeError" | "UnicodeDecodeError" | "UnicodeEncodeError"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentError {
    /// Python exception class name (`ValueError`, `KeyError`, `OSError`, ...).
    pub class: String,
    /// `str(exc)` of the original exception.
    pub message: String,
    /// `isinstance(exc, ValueError)` in the original.
    pub value_error: bool,
    /// `KeyboardInterrupt` / cancellation.
    pub cancelled: bool,
}

impl AgentError {
    pub fn new(class: impl Into<String>, message: impl Into<String>) -> Self {
        let class = class.into();
        let value_error = is_value_error_class(&class);
        Self {
            class,
            message: message.into(),
            value_error,
            cancelled: false,
        }
    }

    pub fn value(message: impl Into<String>) -> Self {
        Self::new("ValueError", message)
    }

    pub fn exception(class: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(class, message)
    }

    pub fn cancelled() -> Self {
        Self {
            class: "KeyboardInterrupt".to_string(),
            message: String::new(),
            value_error: false,
            cancelled: true,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn is_value_error(&self) -> bool {
        self.value_error && !self.cancelled
    }

    /// The exact `detail` text the original records: `str(exc)` for ValueError-family
    /// exceptions, otherwise the class name.
    pub fn detail(&self) -> String {
        if self.is_value_error() {
            self.message.clone()
        } else {
            self.class.clone()
        }
    }

    /// `Class: message`, for diagnostics and tests.
    pub fn text(&self) -> String {
        format!("{}: {}", self.class, self.message)
    }

    pub fn from_model(error: &ModelError) -> Self {
        if error.is_cancelled() {
            return Self::cancelled();
        }
        Self {
            class: error.class().to_string(),
            message: error.message().to_string(),
            value_error: error.is_value_error(),
            cancelled: false,
        }
    }

    pub fn from_memory(error: &MemoryError) -> Self {
        Self::new(error.class.clone(), error.message.clone())
    }

    pub fn from_store(error: &StoreError) -> Self {
        Self::new(error.class.clone(), error.message.clone())
    }

    pub fn from_planning(error: &PlanningError) -> Self {
        Self::new(error.kind().as_str(), error.message().to_string())
    }

    pub fn from_data(error: &DataError) -> Self {
        Self {
            class: error.class_name().to_string(),
            message: error.message().to_string(),
            value_error: error.is_value_error(),
            cancelled: false,
        }
    }

    pub fn from_backtest(error: &BacktestError) -> Self {
        Self::new(error.class_name().to_string(), error.message().to_string())
    }

    pub fn from_material(error: &MaterialError) -> Self {
        let value_error = error.kind() == qagent_materials::ErrorKind::Value;
        let class = error.type_name().to_string();
        Self {
            class,
            message: error.message().to_string(),
            value_error,
            cancelled: false,
        }
    }

    pub fn from_paper(error: &PaperError) -> Self {
        Self::new(error.class_name().to_string(), error.message().to_string())
    }
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

impl std::error::Error for AgentError {}
