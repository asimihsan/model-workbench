//! Structural predicates over checked values, without packed ordinal bounds.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{Context, Diagnostic, Value};
use crate::{ValueKind, value::SetValue};

pub(super) fn acyclic(edges: SetValue, cx: &Context<'_, Value>) -> Result<bool, Diagnostic> {
    if cx
        .storage
        .is_some_and(|storage| storage.compact_relations_enabled())
        && let Some(result) = super::relations::acyclic(&edges, cx)
    {
        return result;
    }
    let mut outgoing = BTreeMap::<Value, Vec<Value>>::new();
    let mut incoming = BTreeMap::<Value, usize>::new();
    for edge in edges {
        cx.charge()?;
        let ValueKind::Record(pair) = edge.into_kind() else {
            return Err(Diagnostic::TypeMismatch);
        };
        let [from, to] = <[Value; 2]>::try_from(pair).map_err(|_| Diagnostic::TypeMismatch)?;
        incoming.entry(from.clone()).or_default();
        *incoming.entry(to.clone()).or_default() += 1;
        outgoing.entry(from).or_default().push(to);
    }
    let mut ready = VecDeque::new();
    for (vertex, degree) in &incoming {
        cx.charge()?;
        if *degree == 0 {
            ready.push_back(vertex.clone());
        }
    }
    let mut removed = 0;
    while let Some(vertex) = ready.pop_front() {
        cx.charge()?;
        removed += 1;
        if let Some(targets) = outgoing.remove(&vertex) {
            for target in targets {
                cx.charge()?;
                let degree = incoming.get_mut(&target).ok_or(Diagnostic::TypeMismatch)?;
                *degree -= 1;
                if *degree == 0 {
                    ready.push_back(target);
                }
            }
        }
    }
    Ok(removed == incoming.len())
}

pub(super) fn all_distinct(maps: Vec<Value>, cx: &Context<'_, Value>) -> Result<bool, Diagnostic> {
    let maps = maps
        .into_iter()
        .map(|value| match value.into_kind() {
            ValueKind::Map(entries) => Ok(entries),
            _ => Err(Diagnostic::TypeMismatch),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let first = maps.first().ok_or(Diagnostic::TypeMismatch)?;
    let mut rows = BTreeSet::new();
    for key in first.keys() {
        cx.charge()?;
        let mut row = Vec::with_capacity(maps.len());
        for map in &maps {
            cx.charge()?;
            row.push(map.get(key).ok_or(Diagnostic::TypeMismatch)?.clone());
        }
        if !rows.insert(row) {
            return Ok(false);
        }
    }
    Ok(true)
}
