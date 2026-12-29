//! Evaluate a small Boolean abstract domain in evaluator order.
use super::Analysis;
use crate::expression::Context;
use crate::{Expr, Meter, Read, Sort, Value, ValueRef};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Truth {
    Constant(bool),
    Either,
}

/// None leaves totality unproven. Either is a proved total Boolean with
/// an unknown value. The distinction matters before a decisive operand.
pub(super) fn truth(
    expr: &Expr,
    fixed: &[Value],
    types: &mut Context<'_, Sort>,
    total: &mut Analysis<'_>,
    meter: &Meter,
) -> Option<Truth> {
    meter.charge().ok()?;
    let evaluate = |expr: &Expr, types: &mut Context<'_, Sort>, total: &mut Analysis<'_>| {
        truth(expr, fixed, types, total, meter)
    };
    match expr {
        Expr::Literal(Sort::Bool, value) => literal(value),
        Expr::Read(Read::Constant(index)) => literal(fixed.get(*index)?),
        Expr::Not(operand) => Some(match evaluate(operand, types, total)? {
            Truth::Constant(value) => Truth::Constant(!value),
            Truth::Either => Truth::Either,
        }),
        Expr::And(parts) | Expr::Or(parts) => {
            let stop = matches!(expr, Expr::Or(_));
            let mut result = Truth::Constant(!stop);
            for part in parts {
                match evaluate(part, types, total)? {
                    Truth::Constant(value) if value == stop => return Some(Truth::Constant(stop)),
                    Truth::Constant(_) => {}
                    Truth::Either => result = Truth::Either,
                }
            }
            Some(result)
        }
        Expr::If(condition, yes, no) => match evaluate(condition, types, total)? {
            Truth::Constant(true) => evaluate(yes, types, total),
            Truth::Constant(false) => evaluate(no, types, total),
            Truth::Either => {
                let yes = evaluate(yes, types, total)?;
                let no = evaluate(no, types, total)?;
                Some(if yes == no { yes } else { Truth::Either })
            }
        },
        // Typed guard nodes can read unknown state and arguments. Reuse
        // the existing bounded proof before treating their value as opaque.
        _ => total.prove(expr, types).map(|_| Truth::Either),
    }
}

fn literal(value: &Value) -> Option<Truth> {
    match value.kind() {
        ValueRef::Bool(value) => Some(Truth::Constant(value)),
        _ => None,
    }
}
