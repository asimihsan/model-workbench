use std::{
    collections::{BTreeMap, BTreeSet},
    slice::from_ref,
};

use super::{Context, Diagnostic, Value, evaluation::insert};
use crate::{Sort, ValueRef, value::SetValue};

pub(super) fn sort(
    left: Sort,
    right: Sort,
    left_columns: usize,
    right_columns: usize,
) -> Result<Sort, Diagnostic> {
    let mismatch = Diagnostic::TypeMismatch;
    let (Sort::Set(left), Sort::Set(right)) = (left, right) else {
        return Err(mismatch);
    };
    let mut left = field_sorts(*left, left_columns)?;
    let mut right = field_sorts(*right, right_columns)?.into_iter();
    if left.pop() != right.next() {
        return Err(mismatch);
    }
    left.extend(right);
    let item = match left.len() {
        0 => return Err(mismatch),
        1 => left.pop().expect("one output column"),
        _ => Sort::Record(left),
    };
    Ok(Sort::Set(Box::new(item)))
}

fn field_sorts(item: Sort, columns: usize) -> Result<Vec<Sort>, Diagnostic> {
    match (item, columns) {
        (item, 1) => Ok(vec![item]),
        (Sort::Record(fields), count) if count > 1 && fields.len() == count => Ok(fields),
        _ => Err(Diagnostic::TypeMismatch),
    }
}

fn fields(value: &Value, columns: usize) -> Result<&[Value], Diagnostic> {
    match (value.kind(), columns) {
        (_, 1) => Ok(from_ref(value)),
        (ValueRef::Record(fields), count) if count > 1 && fields.len() == count => Ok(fields),
        _ => Err(Diagnostic::TypeMismatch),
    }
}

pub(super) fn evaluate(
    left: &SetValue,
    right: &SetValue,
    left_columns: usize,
    right_columns: usize,
    cx: &Context<'_, Value>,
) -> Result<Value, Diagnostic> {
    let mut by_key: BTreeMap<&Value, Vec<&[Value]>> = BTreeMap::new();
    for row in right.iter() {
        cx.charge()?;
        let (key, suffix) = fields(row, right_columns)?
            .split_first()
            .ok_or(Diagnostic::TypeMismatch)?;
        by_key.entry(key).or_default().push(suffix);
    }

    let mut joined = BTreeSet::new();
    let mut nodes = 1;
    for row in left.iter() {
        cx.charge()?;
        let (key, prefix) = fields(row, left_columns)?
            .split_last()
            .ok_or(Diagnostic::TypeMismatch)?;
        for suffix in by_key.get(key).into_iter().flatten() {
            cx.charge()?;
            let mut parts = prefix.iter().chain(suffix.iter()).cloned();
            let first = parts.next().ok_or(Diagnostic::TypeMismatch)?;
            let row = if prefix.len() + suffix.len() == 1 {
                first
            } else {
                Value::Record(std::iter::once(first).chain(parts).collect())
            };
            insert(&mut joined, row, &mut nodes)?;
        }
    }
    Ok(Value::Set(joined))
}
