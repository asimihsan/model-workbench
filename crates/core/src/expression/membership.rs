//! Collection membership with the evaluator's member-first order and work.

use super::{Context, Diagnostic, Expr, Read, Value};
use crate::{ValueKind, ValueRef};

pub(super) fn contains(
    collection: &Expr,
    member: &Expr,
    cx: &mut Context<'_, Value>,
) -> Result<bool, Diagnostic> {
    let member = member.eval(cx)?;
    #[cfg(feature = "branch-observation-study")]
    let collection = collection.enter_observed_branches(cx);
    // Only peek at immutable slots. A failed peek follows ordinary evaluation
    // so the read still charges work before reporting an error.
    if let Expr::Read(read @ (Read::Constant(_) | Read::Current(_) | Read::Next(_))) = collection
        && let Ok(slot) = cx.read(*read)
    {
        match slot.kind() {
            ValueRef::Set(items) => {
                account_read(slot, cx)?;
                return Ok(items.contains(&member));
            }
            ValueRef::Seq(items) => {
                account_read(slot, cx)?;
                return sequence_contains(items, &member, cx);
            }
            _ => {}
        }
    }

    match collection.eval(cx)?.into_kind() {
        ValueKind::Set(items) => Ok(items.contains(&member)),
        ValueKind::Seq(items) => sequence_contains(&items, &member, cx),
        _ => Err(Diagnostic::TypeMismatch),
    }
}

fn account_read(slot: &Value, cx: &Context<'_, Value>) -> Result<(), Diagnostic> {
    cx.charge()?;
    slot.account_nodes(&mut 0, cx.meter)
}

fn sequence_contains(
    items: &[Value],
    member: &Value,
    cx: &Context<'_, Value>,
) -> Result<bool, Diagnostic> {
    for item in items {
        cx.charge()?;
        if item == member {
            return Ok(true);
        }
    }
    Ok(false)
}
