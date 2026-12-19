//! `render_plan(plan)`: the Markdown report text, byte-for-byte like the original.
//!
//! Formatting mirrors Python's f-strings: `{x:.1%}` (multiply by 100 as a float, then one
//! decimal, half-even), `{x:.3f}`, `{x:.2f}`, `{x:+d}`, `{x:g}` (6 significant digits), and
//! `str(value)` for pass-through metadata.

use crate::error::PlanningError;
use crate::model::{Plan, PlanAction};
use crate::number::py_type_name;
use crate::number::{py_g_f64, py_str_value, py_truthy};
use serde_json::Value;

fn format_percent_1(x: f64) -> String {
    // Python `f"{x:.1%}"` == `format(x * 100, ".1f") + "%"` (probed against CPython 3.12).
    format!("{:.1}", x * 100.0)
}

fn format_fixed(x: f64, decimals: usize) -> String {
    match decimals {
        2 => format!("{:.2}", x),
        3 => format!("{:.3}", x),
        _ => format!("{:.1}", x),
    }
}

fn format_g(x: f64) -> String {
    py_g_f64(x)
}

/// Coerce the `cash_weight` pass-through value for `{value:.1%}` exactly as Python does, mapping
/// unsupported types to Python's `TypeError`/`ValueError` texts.
fn percent_operand(value: &Value) -> Result<f64, PlanningError> {
    match value {
        Value::Number(n) => n.as_f64().ok_or_else(|| {
            PlanningError::type_error("unsupported format string passed to int.__format__")
        }),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::String(_) => Err(PlanningError::value(
            "Unknown format code '%' for object of type 'str'",
        )),
        Value::Object(o) if o.len() == 1 => {
            if let Some(tag) = o.get("$num").and_then(Value::as_str) {
                return Ok(match tag {
                    "NaN" => f64::NAN,
                    "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    "-0" => -0.0,
                    _ => f64::NAN,
                });
            }
            if let Some(text) = o.get("$int").and_then(Value::as_str) {
                return text.parse::<f64>().map_err(|_| {
                    PlanningError::value("Unknown format code '%' for object of type 'int'")
                });
            }
            Err(PlanningError::type_error(format!(
                "unsupported format string passed to {}.__format__",
                py_type_name(value)
            )))
        }
        other => Err(PlanningError::type_error(format!(
            "unsupported format string passed to {}.__format__",
            py_type_name(other)
        ))),
    }
}

fn or_unknown(value: &Value) -> String {
    if py_truthy(value) {
        py_str_value(value)
    } else {
        "未知".into()
    }
}

/// `render_plan(plan)`: `## 建议：...` Markdown for the terminal/`plan` command.
///
/// A typed plan produced by [`crate::build_plan`] renders without error; the only fallible paths
/// are fields a hand-built plan leaves inconsistent (`cash_weight` not formattable, missing
/// `estimated_fees`/`fee_assumptions`/`valid_until`), which raise the original's exception texts.
pub fn render_plan(plan: &Plan) -> Result<String, PlanningError> {
    let label = match plan.action {
        PlanAction::Rebalance => "按策略调仓",
        PlanAction::Wait => "等待下次调仓",
        PlanAction::Hold => "维持持仓",
        PlanAction::DataBlocked => "数据受阻",
    };
    let mut text = format!("## 建议：{label}\n\n{}\n\n", plan.reason);
    text.push_str(&format!(
        "信号日：{} · 本次执行日：{} · 下次检查：{}\n\n",
        or_unknown(&plan.signal_date),
        or_unknown(&plan.execution_date),
        or_unknown(&plan.next_execution_date)
    ));
    text.push_str(&format!(
        "状态：{} · 策略：{} v{} · 未执行\n\n",
        plan.status.as_str(),
        py_str_value(&plan.strategy_id),
        py_str_value(&plan.strategy_version)
    ));
    if !plan.target_weights.is_empty() {
        text.push_str("| 标的 | 目标比例 |\n| --- | ---: |\n");
        for (symbol, weight) in plan.target_weights.entries() {
            if weight.as_f64() > 0.0 {
                text.push_str(&format!(
                    "| {} | {}% |\n",
                    symbol,
                    format_percent_1(weight.as_f64())
                ));
            }
        }
        let cash_weight = percent_operand(&plan.cash_weight)?;
        text.push_str(&format!(
            "| 现金 | {}% |\n\n",
            format_percent_1(cash_weight)
        ));
    }
    if !plan.rows.is_empty() {
        text.push_str("| 标的 | 当前份额 | 理论目标 | 计划后份额 | 调整份额 | 参考价 |\n| --- | ---: | ---: | ---: | ---: | ---: |\n");
        for row in &plan.rows {
            text.push_str(&format!(
                "| {} | {} | {} | {} | {:+} | {} |\n",
                row.symbol,
                row.current_quantity,
                row.target_quantity,
                row.planned_quantity,
                row.difference,
                format_fixed(row.reference_price, 3)
            ));
        }
        text.push('\n');
    }
    for order in &plan.orders {
        let dependency = if order.depends_on_sales.is_empty() {
            ""
        } else {
            "；以卖出完成后的资金为条件，更新后重算"
        };
        text.push_str(&format!(
            "- {} {}：{} 份，参考价 {}，估算费用 {} 元{}。\n",
            match order.side {
                crate::model::Side::Sell => "卖出",
                crate::model::Side::Buy => "买入",
            },
            order.symbol,
            order.quantity,
            format_fixed(order.reference_price, 3),
            format_fixed(order.estimated_fee, 2),
            dependency
        ));
    }
    if plan.estimated_cash_after.is_some() {
        let cash_after = plan.estimated_cash_after.unwrap_or(0.0);
        let fees = plan
            .estimated_fees
            .ok_or_else(|| PlanningError::key_error("estimated_fees"))?;
        let assumptions = plan
            .fee_assumptions
            .as_ref()
            .ok_or_else(|| PlanningError::key_error("fee_assumptions"))?;
        let valid_until = plan
            .valid_until
            .as_deref()
            .ok_or_else(|| PlanningError::key_error("valid_until"))?;
        text.push_str(&format!(
            "\n条件全部成立时预计余款：{} 元；合计估算费用：{} 元。\n",
            format_fixed(cash_after, 2),
            format_fixed(fees.as_f64(), 2)
        ));
        text.push_str(&format!(
            "费用假设：单边 {}bp，每笔最低 {} 元；请按券商费用核对。\n\n价格参考有效至：{}；持仓或价格变化即重算。\n",
            format_g(assumptions.fee_bps),
            format_g(assumptions.min_fee),
            valid_until
        ));
        let source = match &plan.quote_source {
            Some(s) if !s.is_empty() => s.clone(),
            _ => "未提供".into(),
        };
        text.push_str(&format!(
            "\n实价来源：{}；各参考时间保存在本次方案记录。\n",
            source
        ));
    }
    if py_truthy(&plan.snapshot_id) {
        text.push_str(&format!(
            "\n信号来源：{}；快照：`{}`。\n",
            py_str_value(&plan.source),
            py_str_value(&plan.snapshot_id)
        ));
    }
    if !plan.warnings.is_empty() {
        text.push('\n');
        let lines: Vec<String> = plan.warnings.iter().map(|w| format!("- {w}")).collect();
        text.push_str(&lines.join("\n"));
        text.push('\n');
    }
    Ok(text)
}
