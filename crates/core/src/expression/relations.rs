//! Compact scratch graphs over observed atoms, independent of declared scope.
use super::{Context, Diagnostic, Value};
use crate::{ValueRef, value::SetValue};
use std::collections::{BTreeSet, VecDeque};

fn pair(edge: &Value) -> Option<&[Value; 2]> {
    let ValueRef::Record(fields) = edge.kind() else {
        return None;
    };
    fields.as_slice().try_into().ok()
}

/// Eligibility is speculative physical preparation, so malformed public values
/// select the reference algorithm, which retains its original error/charge order.
/// Names remain part of each key: equal ordinals from foreign sorts stay distinct.
fn vertices(edges: &SetValue, start: Option<&Value>) -> Option<Vec<Value>> {
    let mut vertices =
        Vec::with_capacity(edges.len().saturating_mul(2) + usize::from(start.is_some()));
    for edge in edges.iter() {
        for vertex in pair(edge)? {
            if !matches!(vertex.kind(), ValueRef::Atom(..)) {
                return None;
            }
            vertices.push(vertex.clone());
        }
    }
    if let Some(start) = start {
        if !matches!(start.kind(), ValueRef::Atom(..)) {
            return None;
        }
        vertices.push(start.clone());
    }
    vertices.sort();
    vertices.dedup();
    Some(vertices)
}
fn id(vertices: &[Value], vertex: &Value) -> usize {
    vertices
        .binary_search(vertex)
        .expect("observed atom was indexed")
}

pub(super) fn acyclic(
    edges: &SetValue,
    cx: &Context<'_, Value>,
) -> Option<Result<bool, Diagnostic>> {
    let vertices = vertices(edges, None)?;
    Some((|| {
        let mut outgoing = vec![Vec::new(); vertices.len()];
        let mut incoming = vec![0usize; vertices.len()];
        for edge in edges.iter() {
            cx.charge()?;
            let [from, to] = pair(edge).expect("eligibility checked");
            let from = id(&vertices, from);
            let to = id(&vertices, to);
            incoming[to] += 1;
            outgoing[from].push(to);
        }
        let mut ready = VecDeque::new();
        // IDs follow Value ordering, retaining the reference ready-queue order.
        for (vertex, degree) in incoming.iter().enumerate() {
            cx.charge()?;
            if *degree == 0 {
                ready.push_back(vertex);
            }
        }
        let mut removed = 0;
        while let Some(vertex) = ready.pop_front() {
            cx.charge()?;
            removed += 1;
            for target in std::mem::take(&mut outgoing[vertex]) {
                cx.charge()?;
                incoming[target] -= 1;
                if incoming[target] == 0 {
                    ready.push_back(target);
                }
            }
        }
        Ok(removed == vertices.len())
    })())
}

pub(super) fn reachable(
    edges: &SetValue,
    start: &Value,
    cx: &Context<'_, Value>,
) -> Option<Result<Value, Diagnostic>> {
    let vertices = vertices(edges, Some(start))?;
    Some((|| {
        let mut outgoing = vec![Vec::new(); vertices.len()];
        for edge in edges.iter() {
            cx.charge()?;
            let [from, to] = pair(edge).expect("eligibility checked");
            outgoing[id(&vertices, from)].push(id(&vertices, to));
        }
        let mut queue = VecDeque::from([id(&vertices, start)]);
        let mut seen = vec![false; vertices.len()];
        let mut result = BTreeSet::new();
        let mut nodes = 1;
        // Deliberately leave start unseen: reachable is positive-length
        // reachability. A cycle can discover start and enqueue it once more.
        while let Some(vertex) = queue.pop_front() {
            cx.charge()?;
            for target in std::mem::take(&mut outgoing[vertex]) {
                cx.charge()?;
                if !seen[target] {
                    vertices[target].account_nodes(&mut nodes, None)?;
                    seen[target] = true;
                    result.insert(vertices[target].clone());
                    queue.push_back(target);
                }
            }
        }
        Ok(Value::Set(result))
    })())
}

#[cfg(test)]
#[path = "relations_tests.rs"]
mod tests;
