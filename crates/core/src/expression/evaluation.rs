use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::ControlFlow,
};

use super::{Context, Diagnostic, Expr, Value};
use crate::value::SetValue;
use crate::{ValueKind, ValueRef};

#[cfg(test)]
#[path = "contains_tests.rs"]
mod contains_tests;
#[cfg(test)]
#[path = "lookup_tests.rs"]
mod lookup_tests;
#[cfg(test)]
#[path = "set_loop_tests.rs"]
mod set_loop_tests;

fn set(value: Value) -> Result<SetValue, Diagnostic> {
    if let ValueKind::Set(items) = value.into_kind() {
        Ok(items)
    } else {
        Err(Diagnostic::TypeMismatch)
    }
}

pub(super) fn insert(
    set: &mut BTreeSet<Value>,
    value: Value,
    nodes: &mut usize,
) -> Result<(), Diagnostic> {
    if !set.contains(&value) {
        value.account_nodes(nodes, None)?;
        set.insert(value);
    }
    Ok(())
}

fn reachable(edges: SetValue, start: Value, cx: &Context<'_, Value>) -> Result<Value, Diagnostic> {
    if cx
        .storage
        .is_some_and(|storage| storage.compact_relations_enabled())
        && let Some(result) = super::relations::reachable(&edges, &start, cx)
    {
        return result;
    }
    let mut adjacency = BTreeMap::<Value, Vec<Value>>::new();
    for edge in edges {
        cx.charge()?;
        let ValueKind::Record(pair) = edge.into_kind() else {
            return Err(Diagnostic::TypeMismatch);
        };
        let [from, to] = <[Value; 2]>::try_from(pair).map_err(|_| Diagnostic::TypeMismatch)?;
        adjacency.entry(from).or_default().push(to);
    }
    let mut queue = VecDeque::from([start]);
    let mut seen = BTreeSet::new();
    let mut nodes = 1;
    while let Some(node) = queue.pop_front() {
        cx.charge()?;
        if let Some(targets) = adjacency.remove(&node) {
            for target in targets {
                cx.charge()?;
                if !seen.contains(&target) {
                    target.account_nodes(&mut nodes, None)?;
                    seen.insert(target.clone());
                    queue.push_back(target);
                }
            }
        }
    }
    Ok(Value::Set(seen))
}

fn values<'a>(
    entries: impl IntoIterator<Item = &'a Expr>,
    cx: &mut Context<'_, Value>,
) -> Result<Vec<Value>, Diagnostic> {
    let mut result = Vec::new();
    let mut nodes = 1;
    for entry in entries {
        let value = entry.eval(cx)?;
        value.account_nodes(&mut nodes, None)?;
        result.push(value);
    }
    Ok(result)
}

impl Expr {
    pub(crate) fn eval(&self, cx: &mut Context<'_, Value>) -> Result<Value, Diagnostic> {
        use Expr::*;
        #[cfg(feature = "branch-observation-study")]
        if let ObserveBranch(..) = self {
            return self.enter_observed_branches(cx).eval(cx);
        }
        #[cfg(feature = "branch-observation-study")]
        if let ObserveCondition(condition) = self {
            return condition.observe_condition(cx);
        }
        cx.charge()?;
        let mismatch = Diagnostic::TypeMismatch;
        let result = match self {
            #[cfg(feature = "branch-observation-study")]
            ObserveBranch(..) | ObserveCondition(..) => {
                unreachable!("observation does not add an expression charge")
            }
            Literal(sort, value) => {
                if let Some(result) = value.cloned_scalar() {
                    result
                } else {
                    let result = value.clone();
                    result.account_nodes(&mut 0, cx.meter)?;
                    return Ok(cx.literal_value(result, sort));
                }
            }
            Read(read) => {
                let value = cx.read(*read)?;
                if let Some(result) = value.cloned_scalar() {
                    result
                } else {
                    let result = value.clone();
                    result.account_nodes(&mut 0, cx.meter)?;
                    let result = cx.generic_ingress(result);
                    return Ok(if cx.runtime_active() {
                        cx.normalize(result, self)
                    } else {
                        result
                    });
                }
            }
            Join(left, right, left_columns, right_columns) => {
                let left = set(left.eval(cx)?)?;
                let right = set(right.eval(cx)?)?;
                super::join::evaluate(&left, &right, *left_columns, *right_columns, cx)?
            }
            Eq(a, b) => Value::Bool(a.eval(cx)? == b.eval(cx)?),
            Not(a) => Value::Bool(!a.predicate(cx)?),
            And(parts) => {
                for part in parts {
                    if !part.predicate(cx)? {
                        return Ok(Value::Bool(false));
                    }
                }
                Value::Bool(true)
            }
            Or(parts) => {
                for part in parts {
                    if part.predicate(cx)? {
                        return Ok(Value::Bool(true));
                    }
                }
                Value::Bool(false)
            }
            If(condition, yes, no) => {
                if condition.predicate(cx)? {
                    yes.eval(cx)?
                } else {
                    no.eval(cx)?
                }
            }
            All(sort, body) | Any(sort, body) => {
                let any = matches!(self, Any(..));
                for i in 0..sort.axis_width()? {
                    cx.charge()?;
                    if cx.with_typed_binding(cx.decode(sort, i)?, Some(sort), |cx| {
                        body.predicate(cx)
                    })? == any
                    {
                        return Ok(Value::Bool(any));
                    }
                }
                Value::Bool(!any)
            }
            AllIn(items, body) | AnyIn(items, body) => {
                let any = matches!(self, AnyIn(..));
                let collection_sort = cx.result_sort(items);
                let item_sort = collection_sort.as_deref().and_then(|sort| match sort {
                    crate::Sort::Set(item) => Some(item.as_ref()),
                    _ => None,
                });
                let outcome = set(items.eval(cx)?)?.try_visit(
                    |item| -> Result<ControlFlow<bool>, Diagnostic> {
                        cx.charge()?;
                        if cx.with_typed_binding(item, item_sort, |cx| body.predicate(cx))? == any {
                            Ok(ControlFlow::Break(any))
                        } else {
                            Ok(ControlFlow::Continue(()))
                        }
                    },
                )?;
                Value::Bool(match outcome {
                    // Historical early exits bypass final result accounting.
                    ControlFlow::Break(result) => return Ok(Value::Bool(result)),
                    ControlFlow::Continue(()) => !any,
                })
            }
            FilterDomain(sort, body) => {
                let mut output = BTreeSet::new();
                let mut nodes = 1;
                for ordinal in 0..sort.axis_width()? {
                    cx.charge()?;
                    let item = cx.decode(sort, ordinal)?;
                    if cx.with_typed_binding(item.clone(), Some(sort), |cx| body.predicate(cx))? {
                        insert(&mut output, item, &mut nodes)?;
                    }
                }
                Value::Set(output)
            }
            Filter(items, body) | MapEach(items, body) => {
                let mut output = BTreeSet::new();
                let mut nodes = 1;
                let collection_sort = cx.result_sort(items);
                let item_sort = collection_sort.as_deref().and_then(|sort| match sort {
                    crate::Sort::Set(item) => Some(item.as_ref()),
                    _ => None,
                });
                let _ = set(items.eval(cx)?)?.try_visit(
                    |item| -> Result<ControlFlow<()>, Diagnostic> {
                        cx.charge()?;
                        if matches!(self, Filter(..)) {
                            if cx.with_typed_binding(item.clone(), item_sort, |cx| {
                                body.predicate(cx)
                            })? {
                                insert(&mut output, item, &mut nodes)?;
                            }
                        } else {
                            let value =
                                cx.with_typed_binding(item, item_sort, |cx| body.eval(cx))?;
                            insert(&mut output, value, &mut nodes)?;
                        }
                        Ok(ControlFlow::Continue(()))
                    },
                )?;
                Value::Set(output)
            }
            Tabulate(keys, body) => {
                let mut output = cx.map_builder(keys);
                let mut nodes = 1;
                for ordinal in 0..keys.axis_width()? {
                    cx.charge()?;
                    let key = cx.decode(keys, ordinal)?;
                    let value =
                        cx.with_typed_binding(key.clone(), Some(keys), |cx| body.eval(cx))?;
                    key.account_nodes(&mut nodes, None)?;
                    value.account_nodes(&mut nodes, None)?;
                    output.insert(key, value);
                }
                Value::from_map(output.finish())
            }
            Union(left, right) => {
                let mut output = set(left.eval(cx)?)?.into_tree();
                let mut nodes = 1;
                for value in &output {
                    value.account_nodes(&mut nodes, cx.meter)?;
                }
                let _ = set(right.eval(cx)?)?.try_visit(
                    |value| -> Result<ControlFlow<()>, Diagnostic> {
                        cx.charge()?;
                        insert(&mut output, value, &mut nodes)?;
                        Ok(ControlFlow::Continue(()))
                    },
                )?;
                Value::Set(output)
            }
            Subset(left, right) => {
                let left = set(left.eval(cx)?)?;
                let right = set(right.eval(cx)?)?;
                let outcome = left.try_visit(|value| -> Result<ControlFlow<bool>, Diagnostic> {
                    cx.charge()?;
                    if !right.contains(&value) {
                        Ok(ControlFlow::Break(false))
                    } else {
                        Ok(ControlFlow::Continue(()))
                    }
                })?;
                Value::Bool(match outcome {
                    // Historical early exits bypass final result accounting.
                    ControlFlow::Break(result) => return Ok(Value::Bool(result)),
                    ControlFlow::Continue(()) => true,
                })
            }
            MakeSet(_, entries) => {
                let mut output = BTreeSet::new();
                let mut nodes = 1;
                for entry in entries {
                    insert(&mut output, entry.eval(cx)?, &mut nodes)?;
                }
                Value::Set(output)
            }
            MakeMap(keys, _, entries) => {
                let mut output = cx.map_builder(keys);
                let mut nodes = 1;
                for (key, value) in entries {
                    let key = key.eval(cx)?;
                    let value = value.eval(cx)?;
                    key.account_nodes(&mut nodes, None)?;
                    value.account_nodes(&mut nodes, None)?;
                    if output.insert(key, value).is_some() {
                        return Err(Diagnostic::DuplicateKey);
                    }
                }
                Value::from_map(output.finish())
            }
            MakeSeq(_, _, entries) => Value::Seq(values(entries, cx)?),
            Reachable(edges, start) => reachable(set(edges.eval(cx)?)?, start.eval(cx)?, cx)?,
            Acyclic(edges) => Value::Bool(super::structural::acyclic(set(edges.eval(cx)?)?, cx)?),
            AllDistinct(maps) => {
                // All operands are eager, including when the first map alone
                // already has duplicate rows.
                let maps = maps
                    .iter()
                    .map(|map| map.eval(cx))
                    .collect::<Result<Vec<_>, _>>()?;
                Value::Bool(super::structural::all_distinct(maps, cx)?)
            }
            Call(arguments, body) => {
                let sorts = cx
                    .runtime_active()
                    .then(|| {
                        arguments
                            .iter()
                            .map(|argument| {
                                cx.result_sort(argument).map(|sort| sort.as_ref().clone())
                            })
                            .collect::<Option<Vec<_>>>()
                    })
                    .flatten();
                let frame = arguments
                    .iter()
                    .map(|argument| argument.eval(cx))
                    .collect::<Result<_, _>>()?;
                cx.with_typed_frame(frame, sorts, |cx| body.eval(cx))?
            }
            Record(fields) => Value::Record(values(fields, cx)?),
            Field(record, index) => {
                let record = record.as_ref();
                #[cfg(feature = "branch-observation-study")]
                let record = record.enter_observed_branches(cx);
                if let Read(read) = record {
                    cx.charge()?;
                    let value = cx.read(*read)?;
                    value.account_nodes(&mut 0, cx.meter)?;
                    let ValueRef::Record(fields) = value.kind() else {
                        return Err(mismatch);
                    };
                    return cx.selected_value(fields.get(*index).ok_or(mismatch)?, self);
                }
                let ValueKind::Record(fields) = record.eval(cx)?.into_kind() else {
                    return Err(mismatch);
                };
                fields.get(*index).cloned().ok_or(mismatch)?
            }
            Get(map, key) => {
                // State/constant/binding slots already have stable array indices.
                // Borrow a map read rather than cloning every key/value before lookup.
                // Retain the Read's charge, full materialization accounting and error
                // order even though no intermediate owned map is now constructed.
                let map = map.as_ref();
                #[cfg(feature = "branch-observation-study")]
                let map = map.enter_observed_branches(cx);
                if let Read(read) = map {
                    cx.charge()?;
                    let value = cx.read(*read)?;
                    value.account_nodes(&mut 0, cx.meter)?;
                    if !matches!(value.kind(), ValueRef::Map(_)) {
                        return Err(mismatch);
                    }
                    let key = key.eval(cx)?;
                    let ValueRef::Map(values) = cx.read(*read)?.kind() else {
                        return Err(mismatch);
                    };
                    let value = values.get(&key).ok_or(mismatch)?;
                    return cx.selected_value(value, self);
                }
                let ValueKind::Map(values) = map.eval(cx)?.into_kind() else {
                    return Err(mismatch);
                };
                values.get(&key.eval(cx)?).cloned().ok_or(mismatch)?
            }
            Put(map, key, value) => {
                let ValueKind::Map(mut values) = map.eval(cx)?.into_kind() else {
                    return Err(mismatch);
                };
                values.insert(key.eval(cx)?, value.eval(cx)?);
                Value::from_map(values)
            }
            Contains(collection, value) => {
                let value = value.eval(cx)?;
                let collection = collection.as_ref();
                #[cfg(feature = "branch-observation-study")]
                let collection = collection.enter_observed_branches(cx);
                // Peek only at immutable set slots. Failed peeks retain the eager
                // path; member evaluation still precedes every collection error.
                if let Read(
                    read @ (crate::Read::Constant(_)
                    | crate::Read::Current(_)
                    | crate::Read::Next(_)),
                ) = collection
                    && let Ok(slot) = cx.read(*read)
                    && let ValueRef::Set(items) = slot.kind()
                {
                    cx.charge()?;
                    slot.account_nodes(&mut 0, cx.meter)?;
                    Value::Bool(items.contains(&value))
                } else {
                    Value::Bool(match collection.eval(cx)?.into_kind() {
                        ValueKind::Set(items) => items.contains(&value),
                        ValueKind::Seq(items) => {
                            let mut found = false;
                            for item in items {
                                cx.charge()?;
                                if item == value {
                                    found = true;
                                    break;
                                }
                            }
                            found
                        }
                        _ => return Err(mismatch),
                    })
                }
            }
            Insert(set, value) => {
                let ValueKind::Set(mut values) = set.eval(cx)?.into_kind() else {
                    return Err(mismatch);
                };
                values.insert(value.eval(cx)?);
                Value::from_set(values)
            }
            Head(seq) => {
                let ValueKind::Seq(values) = seq.eval(cx)?.into_kind() else {
                    return Err(mismatch);
                };
                values.into_iter().next().ok_or(Diagnostic::EmptyHead)?
            }
            Length(collection) => {
                let value = collection.eval(cx)?;
                let length = match value.kind() {
                    ValueRef::Seq(values) => values.len(),
                    ValueRef::Set(values) => values.len(),
                    _ => return Err(mismatch),
                };
                Value::Nat(length)
            }
            Less(a, b) => {
                let (ValueKind::Nat(a), ValueKind::Nat(b)) =
                    (a.eval(cx)?.into_kind(), b.eval(cx)?.into_kind())
                else {
                    return Err(mismatch);
                };
                Value::Bool(a < b)
            }
            Append(seq, value, cap) => {
                let ValueKind::Seq(mut values) = seq.eval(cx)?.into_kind() else {
                    return Err(mismatch);
                };
                if !super::queue::queue_has_room!(values.len(), *cap) {
                    return Err(Diagnostic::SequenceFull);
                }
                values.push(value.eval(cx)?);
                Value::Seq(values)
            }
            QueueHasRoom(seq, cap) => {
                let ValueKind::Seq(values) = seq.eval(cx)?.into_kind() else {
                    return Err(mismatch);
                };
                Value::Bool(super::queue::queue_has_room!(values.len(), *cap))
            }
            QueueCanTake(seq, value, fifo) => {
                let ValueKind::Seq(values) = seq.eval(cx)?.into_kind() else {
                    return Err(mismatch);
                };
                let value = value.eval(cx)?;
                let fifo = fifo.predicate(cx)?;
                let count = super::queue::queue_scan_bound!(values.len(), fifo);
                let mut found = false;
                for item in values.into_iter().take(count) {
                    cx.charge()?;
                    if item == value {
                        found = true;
                        break;
                    }
                }
                Value::Bool(found)
            }
            RemoveFirst(seq, value) => {
                let ValueKind::Seq(mut values) = seq.eval(cx)?.into_kind() else {
                    return Err(mismatch);
                };
                let value = value.eval(cx)?;
                let mut found = None;
                for (index, item) in values.iter().enumerate() {
                    cx.charge()?;
                    if *item == value {
                        found = Some(index);
                        break;
                    }
                }
                values.remove(found.ok_or(Diagnostic::MissingElement)?);
                Value::Seq(values)
            }
        };
        result.account_nodes(&mut 0, cx.meter)?;
        // Ordinary values are closed under Generic constructors after ingress.
        // Only an explicit candidate runtime frame needs result promotion.
        if cx.runtime_active() {
            Ok(cx.normalize(result, self))
        } else {
            Ok(result)
        }
    }

    pub(crate) fn predicate(&self, cx: &mut Context<'_, Value>) -> Result<bool, Diagnostic> {
        match self.eval(cx)?.into_kind() {
            ValueKind::Bool(value) => Ok(value),
            _ => Err(Diagnostic::TypeMismatch),
        }
    }
}
