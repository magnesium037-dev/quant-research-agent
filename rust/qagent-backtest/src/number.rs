//! Python `int | float` values preserved on the JSON boundary.
//!
//! `backtest.py` copies `initial_cash` into `parameters`, `summary[...]["initial_cash"]`,
//! `summary[...]["cash"]["initial_cash"]`/`["final_equity"]` and the experiment `params`
//! verbatim, and validates `type(initial_cash) in (int, float)` plus `math.isfinite` and
//! `<= 0`. `100000` (the CLI default) and `100000.0` therefore serialize differently
//! (`100000` vs `100000.0`) although they compare equal. [`PyNumber`] keeps the distinction
//! and the arbitrary-precision integer range (`math.isfinite(10**400)` raises
//! `OverflowError: int too large to convert to float`).

use std::fmt;

use qagent_core::{PyInt, PyValue};

use crate::json::Json;

/// A Python `int` (arbitrary precision) or `float`.
#[derive(Debug, Clone, PartialEq)]
pub enum PyNumber {
    /// Python `int`.
    Int(PyInt),
    /// Python `float` (may be non-finite at the boundary; validation handles it).
    Float(f64),
}

impl PyNumber {
    /// `PyNumber::Int` from any integer type.
    pub fn int(value: impl Into<PyInt>) -> Self {
        Self::Int(value.into())
    }

    /// `PyNumber::Float`.
    pub fn float(value: f64) -> Self {
        Self::Float(value)
    }

    /// Decode a Python-typed [`PyValue`] (`bool`/`str`/`None` are not numbers).
    pub fn from_pyvalue(value: &PyValue) -> Option<Self> {
        match value {
            PyValue::Int(int) => Some(Self::Int(int.clone())),
            PyValue::Float(float) => Some(Self::Float(*float)),
            _ => None,
        }
    }

    /// Python `float(value)` conversion, or `None` when it raises
    /// `OverflowError: int too large to convert to float`.
    pub fn to_f64(&self) -> Option<f64> {
        match self {
            Self::Int(int) => int.to_f64(),
            Self::Float(float) => Some(*float),
        }
    }

    /// `true` when `math.isfinite(value)` would not raise and would be true; huge integers
    /// return `false` and are reported as overflow by [`PyNumber::to_f64`] callers.
    pub fn is_finite(&self) -> bool {
        match self {
            Self::Int(_) => self.to_f64().is_some_and(f64::is_finite),
            Self::Float(float) => float.is_finite(),
        }
    }

    /// Python `value > 0` for the validated numeric types.
    pub fn is_positive(&self) -> bool {
        match self {
            Self::Int(int) => int.is_positive(),
            Self::Float(float) => *float > 0.0,
        }
    }

    /// JSON value preserving int/float identity and exact integer digits.
    pub fn to_json(&self) -> Json {
        match self {
            Self::Int(int) => Json::Int(int.to_string()),
            Self::Float(float) => Json::Float(*float),
        }
    }
}

impl fmt::Display for PyNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(int) => write!(f, "{int}"),
            Self::Float(float) => write!(f, "{}", qagent_core::format_python_float(*float)),
        }
    }
}

impl From<i64> for PyNumber {
    fn from(value: i64) -> Self {
        Self::Int(PyInt::from(value))
    }
}

impl From<f64> for PyNumber {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}
