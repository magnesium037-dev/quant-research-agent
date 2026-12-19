//! Momentum ranking: `rank_momentum`.
//!
//! Python sorts by `(-score, symbol)`, gives `INVESTED_WEIGHT / top_k` to positive scores
//! inside the top `top_k` and `0.0` to everything else, and inserts weights in sorted order.
//! The `top_k` type check is `type(top_k) is int and top_k >= 1`; `bool` and `float` fail.
//! Huge positive `top_k` values only raise `OverflowError: int too large to convert to
//! float` when the weight division is actually evaluated (i.e. some row is eligible).

use std::cmp::Ordering;
use std::collections::HashSet;

use crate::error::StrategyError;
use crate::pyjson::PyJson;
use crate::pyvalue::PyValue;
use crate::INVESTED_WEIGHT;

/// One symbol/score entry of a momentum series (`str(symbol)` is the key in Python).
#[derive(Debug, Clone, PartialEq)]
pub struct MomentumItem {
    /// Symbol text, already converted with Python `str(symbol)`.
    pub symbol: String,
    /// Momentum score (`float(value)` in Python); may be non-finite on input so the
    /// finite-value validation is observable.
    pub score: f64,
}

/// Momentum by symbol, in input order; duplicate symbols are allowed on input so
/// `rank_momentum` can raise `Momentum values must be finite with unique symbols`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MomentumSeries {
    items: Vec<MomentumItem>,
}

impl MomentumSeries {
    /// Build from explicit items.
    pub fn new(items: Vec<MomentumItem>) -> Self {
        Self { items }
    }

    /// Build from `(symbol, score)` pairs.
    pub fn from_pairs<I, S>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (S, f64)>,
        S: Into<String>,
    {
        Self {
            items: pairs
                .into_iter()
                .map(|(symbol, score)| MomentumItem {
                    symbol: symbol.into(),
                    score,
                })
                .collect(),
        }
    }

    /// Entries in input order.
    pub fn items(&self) -> &[MomentumItem] {
        &self.items
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether there are no entries.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl FromIterator<(String, f64)> for MomentumSeries {
    fn from_iter<T: IntoIterator<Item = (String, f64)>>(iter: T) -> Self {
        Self::new(
            iter.into_iter()
                .map(|(symbol, score)| MomentumItem { symbol, score })
                .collect(),
        )
    }
}

/// One ranked row, in the original dict's field order:
/// `symbol`, `rank`, `score`, `eligible`, `target_weight`.
#[derive(Debug, Clone, PartialEq)]
pub struct RankRow {
    pub symbol: String,
    /// 1-based rank.
    pub rank: usize,
    /// `float(value)`; `-0.0` is preserved.
    pub score: f64,
    /// `score > 0` (so `-0.0` and `0.0` are ineligible).
    pub eligible: bool,
    /// `0.99 / top_k` when `eligible && rank <= top_k`, otherwise `0.0`.
    pub target_weight: f64,
}

impl RankRow {
    /// Original dict field order.
    pub fn to_pyjson(&self) -> PyJson {
        PyJson::Object(vec![
            ("symbol".to_string(), PyJson::Str(self.symbol.clone())),
            ("rank".to_string(), PyJson::Int(self.rank as i128)),
            ("score".to_string(), PyJson::Float(self.score)),
            ("eligible".to_string(), PyJson::Bool(self.eligible)),
            (
                "target_weight".to_string(),
                PyJson::Float(self.target_weight),
            ),
        ])
    }

    /// Compact JSON text for [`RankRow::to_pyjson`].
    pub fn to_json(&self) -> String {
        self.to_pyjson().dumps()
    }
}

/// `(weights, ranks)` returned by `rank_momentum`.
///
/// `weights` is in rank order (the Python dict's insertion order, which is *not* symbol
/// order when scores differ); `ranks` is the list of all rows, best first.
#[derive(Debug, Clone, PartialEq)]
pub struct RankOutput {
    /// `(symbol, weight)` in the original dict's insertion order.
    pub weights: Vec<(String, f64)>,
    /// Every ranked row, best first.
    pub ranks: Vec<RankRow>,
}

impl RankOutput {
    /// Weight for `symbol`, if present (`weights[str(symbol)]` in the original).
    pub fn weight(&self, symbol: &str) -> Option<f64> {
        self.weights
            .iter()
            .find(|(key, _)| key == symbol)
            .map(|(_, weight)| *weight)
    }

    /// Python tuple shape: `{"weights": {...}, "ranks": [...]}` with weights in insertion
    /// order and rows in the original field order.
    pub fn to_pyjson(&self) -> PyJson {
        PyJson::Object(vec![
            (
                "weights".to_string(),
                PyJson::Object(
                    self.weights
                        .iter()
                        .map(|(symbol, weight)| (symbol.clone(), PyJson::Float(*weight)))
                        .collect(),
                ),
            ),
            (
                "ranks".to_string(),
                PyJson::Array(self.ranks.iter().map(RankRow::to_pyjson).collect()),
            ),
        ])
    }

    /// Compact JSON text for [`RankOutput::to_pyjson`].
    pub fn to_json(&self) -> String {
        self.to_pyjson().dumps()
    }
}

/// Rank all momentum entries and size the investment.
///
/// * `top_k` must be a Python `int >= 1`; `true`, `2.0`, `"2"`, `None`, lists and dicts
///   raise `ValueError("top_k must be a positive integer")`.
/// * Non-finite scores or duplicate (post-`str`) symbols raise
///   `ValueError("Momentum values must be finite with unique symbols")`.
/// * Sorting is descending score, ties broken by symbol in Unicode code-point order
///   (Rust `str` ordering is UTF-8 byte order, which equals code-point order).
/// * `INVESTED_WEIGHT / top_k` is only evaluated when some eligible row is inside the top
///   `top_k`, so a huge `top_k` with all-nonpositive or empty momentum succeeds, while a
///   positive eligible row raises `OverflowError("int too large to convert to float")`.
pub fn rank_momentum(
    momentum: &MomentumSeries,
    top_k: &PyValue,
) -> Result<RankOutput, StrategyError> {
    let top_k = match top_k {
        PyValue::Int(value) if value.is_positive() => value,
        _ => return Err(StrategyError::value("top_k must be a positive integer")),
    };

    let mut values: Vec<(String, f64)> = momentum
        .items()
        .iter()
        .map(|item| (item.symbol.clone(), item.score))
        .collect();
    let mut seen = HashSet::with_capacity(values.len());
    let unique_and_finite = values
        .iter()
        .all(|(symbol, score)| seen.insert(symbol.as_str()) && score.is_finite());
    if !unique_and_finite {
        return Err(StrategyError::value(
            "Momentum values must be finite with unique symbols",
        ));
    }

    // Python: `values.sort(key=lambda item: (-item[1], item[0]))`. Scores are finite, and
    // `-0.0 == 0.0` in the key comparison, so symbol breaks those ties.
    values.sort_by(|left, right| {
        let score_order = (-left.1).partial_cmp(&-right.1).unwrap_or(Ordering::Equal);
        score_order.then_with(|| left.0.cmp(&right.0))
    });

    let mut weights = Vec::with_capacity(values.len());
    let mut ranks = Vec::with_capacity(values.len());
    let mut top_k_as_float: Option<f64> = None;
    for (index, (symbol, score)) in values.iter().enumerate() {
        let rank = index + 1;
        let eligible = *score > 0.0;
        let in_top_k = top_k.ge_usize(rank);
        let target_weight = if in_top_k && eligible {
            let divisor = match top_k_as_float {
                Some(value) => value,
                None => {
                    let value = top_k.to_f64().ok_or_else(|| {
                        StrategyError::overflow("int too large to convert to float")
                    })?;
                    top_k_as_float = Some(value);
                    value
                }
            };
            INVESTED_WEIGHT / divisor
        } else {
            0.0
        };
        weights.push((symbol.clone(), target_weight));
        ranks.push(RankRow {
            symbol: symbol.clone(),
            rank,
            score: *score,
            eligible,
            target_weight,
        });
    }
    Ok(RankOutput { weights, ranks })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pyvalue::PyInt;

    fn series(pairs: &[(&str, f64)]) -> MomentumSeries {
        MomentumSeries::from_pairs(pairs.iter().copied())
    }

    #[test]
    fn original_tie_break_and_cash_slots() {
        let momentum = series(&[("510500", 0.1), ("510300", 0.1), ("159915", -0.1)]);
        let output = rank_momentum(&momentum, &PyValue::int(1)).unwrap();
        assert_eq!(
            output
                .ranks
                .iter()
                .map(|row| row.symbol.as_str())
                .collect::<Vec<_>>(),
            ["510300", "510500", "159915"]
        );
        assert_eq!(
            output.weights,
            vec![
                ("510300".to_string(), 0.99),
                ("510500".to_string(), 0.0),
                ("159915".to_string(), 0.0),
            ]
        );

        let momentum = series(&[("510300", 0.1), ("510500", 0.0), ("159915", -0.1)]);
        let output = rank_momentum(&momentum, &PyValue::int(2)).unwrap();
        let total: f64 = output.weights.iter().map(|(_, weight)| weight).sum();
        assert_eq!(total, 0.495);
        assert_eq!(output.weight("510300"), Some(0.495));
        assert_eq!(output.weight("510500"), Some(0.0));
    }

    #[test]
    fn all_nonpositive_stay_in_cash_and_nonfinite_fail() {
        let momentum = series(&[("510300", -0.1), ("510500", 0.0)]);
        let output = rank_momentum(&momentum, &PyValue::int(2)).unwrap();
        let total: f64 = output.weights.iter().map(|(_, weight)| weight).sum();
        assert_eq!(total, 0.0);
        for (symbol, weight) in &output.weights {
            assert_eq!(*weight, 0.0, "{symbol}");
        }
        let error = rank_momentum(&series(&[("510300", f64::NAN)]), &PyValue::int(2)).unwrap_err();
        assert_eq!(error.class_name(), "ValueError");
        assert_eq!(
            error.message(),
            "Momentum values must be finite with unique symbols"
        );
    }

    #[test]
    fn top_k_type_rules() {
        let momentum = series(&[("a", 0.1)]);
        for top_k in [
            PyValue::Bool(true),
            PyValue::Bool(false),
            PyValue::Int(PyInt::from(0)),
            PyValue::Int(PyInt::from(-1)),
            PyValue::Float(2.0),
            PyValue::Str("2".to_string()),
            PyValue::None,
            PyValue::List(vec![PyValue::Int(PyInt::from(2))]),
            PyValue::Dict(vec![("k".to_string(), PyValue::Int(PyInt::from(2)))]),
        ] {
            let error = rank_momentum(&momentum, &top_k).unwrap_err();
            assert_eq!(error.class_name(), "ValueError", "{top_k:?}");
            assert_eq!(error.message(), "top_k must be a positive integer");
        }
        // `2**63 - 1`, `10**20` and `10**308` are valid ints; the division decides.
        for big in [
            "9223372036854775807".to_string(),
            "100000000000000000000".to_string(),
            format!("1{}", "0".repeat(308)),
        ] {
            let top_k = PyValue::Int(PyInt::parse(&big).unwrap());
            assert!(rank_momentum(&momentum, &top_k).is_ok());
        }
    }

    #[test]
    fn huge_top_k_is_lazily_evaluated() {
        let positive = series(&[("a", 1.0)]);
        let nonpositive = series(&[("a", 0.0), ("b", -1.0)]);
        let empty = MomentumSeries::default();
        let huge = PyValue::Int(PyInt::parse(&format!("1{}", "0".repeat(400))).unwrap());
        let overflow = rank_momentum(&positive, &huge).unwrap_err();
        assert_eq!(overflow.class_name(), "OverflowError");
        assert_eq!(overflow.message(), "int too large to convert to float");
        assert!(rank_momentum(&nonpositive, &huge).is_ok());
        assert!(rank_momentum(&empty, &huge).is_ok());
    }

    #[test]
    fn duplicate_symbols_fail() {
        let momentum = MomentumSeries::new(vec![
            MomentumItem {
                symbol: "a".to_string(),
                score: 0.1,
            },
            MomentumItem {
                symbol: "a".to_string(),
                score: 0.2,
            },
        ]);
        let error = rank_momentum(&momentum, &PyValue::int(1)).unwrap_err();
        assert_eq!(
            error.message(),
            "Momentum values must be finite with unique symbols"
        );
    }

    #[test]
    fn unicode_order_and_negative_zero() {
        let momentum = series(&[
            ("b", 1.0),
            ("A", 1.0),
            ("a", 1.0),
            ("10", 1.0),
            ("2", 1.0),
            ("中", 1.0),
            ("😀", 1.0),
        ]);
        let output = rank_momentum(&momentum, &PyValue::int(10)).unwrap();
        assert_eq!(
            output
                .ranks
                .iter()
                .map(|row| row.symbol.as_str())
                .collect::<Vec<_>>(),
            ["10", "2", "A", "a", "b", "中", "😀"]
        );
        let output =
            rank_momentum(&series(&[("a", -0.0), ("b", 5e-324)]), &PyValue::int(2)).unwrap();
        assert_eq!(output.ranks[0].symbol, "b");
        assert_eq!(output.ranks[0].target_weight, 0.495);
        assert_eq!(output.ranks[1].symbol, "a");
        assert!(output.ranks[1].score.is_sign_negative());
        assert!(!output.ranks[1].eligible);
        assert_eq!(output.ranks[1].target_weight, 0.0);
    }

    #[test]
    fn json_keeps_original_field_order() {
        let output = rank_momentum(
            &series(&[("510500", 0.1), ("510300", 0.1), ("159915", -0.1)]),
            &PyValue::int(1),
        )
        .unwrap();
        assert_eq!(
            output.to_json(),
            concat!(
                r#"{"weights":{"510300":0.99,"510500":0.0,"159915":0.0},"ranks":["#,
                r#"{"symbol":"510300","rank":1,"score":0.1,"eligible":true,"target_weight":0.99},"#,
                r#"{"symbol":"510500","rank":2,"score":0.1,"eligible":true,"target_weight":0.0},"#,
                r#"{"symbol":"159915","rank":3,"score":-0.1,"eligible":false,"target_weight":0.0}]}"#
            )
        );
    }
}
