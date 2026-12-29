//! Prove partial queue writes total from necessary positive guard terms.
use super::super::{MAX_DEPTH, OrderedOrbitPlan};
use super::check;
use crate::expression::Context;
use crate::search::execution::total::Analysis;
use crate::{CheckedTemplate, Diagnostic, Expr, Meter, Read, Sort};

enum Frame<'a> {
    Root,
    Call {
        arguments: &'a [Expr],
        caller: &'a Frame<'a>,
    },
}

pub(super) fn certify_write(
    output: &Expr,
    guard: &Expr,
    template: &CheckedTemplate,
    plan: &OrderedOrbitPlan<'_>,
    total: &mut Analysis<'_>,
    cx: &mut Context<'_, Sort>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    let item = match output {
        Expr::Append(queue, item, capacity) => {
            if let Expr::RemoveFirst(old, removed) = queue.as_ref() {
                // Removing an entry from the old bounded queue guarantees
                // there is space for one replacement of the same item type.
                require_present(guard, old, removed, template, meter)?;
                check(removed, plan, total, cx, meter)?;
            } else {
                check_queue(queue, template, meter)?;
                let room = |expr: &Expr, frame: &Frame<'_>| {
                    if let Expr::QueueHasRoom(arg, cap) = expr
                        && cap == capacity
                    {
                        return same_term(arg, frame, queue, &Frame::Root, meter, 0);
                    }
                    Ok(false)
                };
                necessary(guard, &room, meter)?;
            }
            item
        }
        Expr::RemoveFirst(queue, item) => {
            require_present(guard, queue, item, template, meter)?;
            item
        }
        _ => output,
    };
    check(item, plan, total, cx, meter)
}

fn check_queue(queue: &Expr, template: &CheckedTemplate, meter: &Meter) -> Result<(), Diagnostic> {
    meter.charge()?;
    let Expr::Read(Read::Current(slot)) = queue else {
        return Err(Diagnostic::InvalidRead);
    };
    template.variables[*slot]
        .maximum_value_nodes()
        .map(|_| ())
        .ok_or(Diagnostic::StateLimit)
}

fn require_present(
    guard: &Expr,
    queue: &Expr,
    item: &Expr,
    template: &CheckedTemplate,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    check_queue(queue, template, meter)?;
    let contains = |expr: &Expr, frame: &Frame<'_>| {
        let (collection, value) = match expr {
            Expr::Contains(collection, value) | Expr::QueueCanTake(collection, value, _) => {
                (collection, value)
            }
            _ => return Ok(false),
        };
        Ok(same_term(collection, frame, queue, &Frame::Root, meter, 0)?
            && same_term(value, frame, item, &Frame::Root, meter, 0)?)
    };
    necessary(guard, &contains, meter)
}

fn necessary(
    guard: &Expr,
    matching: &impl Fn(&Expr, &Frame<'_>) -> Result<bool, Diagnostic>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    if required_conjunct(guard, &Frame::Root, matching, meter, 0)? {
        Ok(())
    } else {
        Err(Diagnostic::InvalidRead)
    }
}

fn required_conjunct(
    guard: &Expr,
    frame: &Frame<'_>,
    matching: &impl Fn(&Expr, &Frame<'_>) -> Result<bool, Diagnostic>,
    meter: &Meter,
    depth: usize,
) -> Result<bool, Diagnostic> {
    meter.charge()?;
    if depth == MAX_DEPTH {
        return Ok(false);
    }
    if matching(guard, frame)? {
        return Ok(true);
    }
    match guard {
        Expr::And(parts) => {
            for part in parts {
                if required_conjunct(part, frame, matching, meter, depth + 1)? {
                    return Ok(true);
                }
            }
        }
        Expr::Call(arguments, body) => {
            let frame = Frame::Call {
                arguments,
                caller: frame,
            };
            return required_conjunct(body, &frame, matching, meter, depth + 1);
        }
        _ => {}
    }
    Ok(false)
}

/// Compare the limited total terms used in queue guards. Calls use fresh
/// frames and bound arguments are resolved in the caller. All arguments
/// and operations still undergo the original totality and symmetry check.
fn same_term(
    lhs: &Expr,
    left_frame: &Frame<'_>,
    rhs: &Expr,
    right_frame: &Frame<'_>,
    meter: &Meter,
    depth: usize,
) -> Result<bool, Diagnostic> {
    meter.charge()?;
    if depth == MAX_DEPTH {
        return Ok(false);
    }
    let next = depth + 1;
    match (lhs, left_frame, rhs, right_frame) {
        (Expr::Call(arguments, body), frame, rhs, right) => {
            let left = Frame::Call {
                arguments,
                caller: frame,
            };
            same_term(body, &left, rhs, right, meter, next)
        }
        (Expr::Read(Read::Binding(index)), Frame::Call { arguments, caller }, rhs, right) => {
            let argument = arguments.get(*index).ok_or(Diagnostic::InvalidRead)?;
            same_term(argument, caller, rhs, right, meter, next)
        }
        (lhs, left, Expr::Call(arguments, body), frame) => {
            let right = Frame::Call {
                arguments,
                caller: frame,
            };
            same_term(lhs, left, body, &right, meter, next)
        }
        (lhs, left, Expr::Read(Read::Binding(index)), Frame::Call { arguments, caller }) => {
            let argument = arguments.get(*index).ok_or(Diagnostic::InvalidRead)?;
            same_term(lhs, left, argument, caller, meter, next)
        }
        (Expr::Read(Read::Current(a)), _, Expr::Read(Read::Current(b)), _)
        | (Expr::Read(Read::Constant(a)), _, Expr::Read(Read::Constant(b)), _)
        | (Expr::Read(Read::Binding(a)), _, Expr::Read(Read::Binding(b)), _) => Ok(a == b),
        (Expr::Literal(a_type, a), _, Expr::Literal(b_type, b), _) => {
            a.account_nodes(&mut 0, Some(meter))?;
            b.account_nodes(&mut 0, Some(meter))?;
            Ok(a_type == b_type && a == b)
        }
        (Expr::Record(a), left, Expr::Record(b), right) if a.len() == b.len() => {
            for (a, b) in a.iter().zip(b) {
                if !same_term(a, left, b, right, meter, next)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Expr::Field(a, first), left, Expr::Field(b, second), right) if first == second => {
            same_term(a, left, b, right, meter, next)
        }
        _ => Ok(false),
    }
}
