//! Finite reference audit for a proposed ordered-state symmetry.
use std::collections::BTreeMap;
use std::ops::ControlFlow;

use super::{OrderedAtomPartition, checked_size, words};
use crate::search::{Bound, CheckedModel, Edge, Query, Run, State};
use crate::{Diagnostic, Expr, Meter, Value, ValueRef};

const MAX_STATES: usize = 2_048;
const MAX_EDGES_PER_SOURCE: usize = 1_024;
const MAX_RETAINED_NODES: usize = 262_144;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderedEquivariance {
    Agrees { states: usize, generators: usize },
    InitialMismatch,
    PropertyMismatch,
    TransitionMismatch,
    NoInstance,
    NoInitialState,
}

#[derive(Clone, Copy)]
struct Swap<'a> {
    sort: &'a str,
    first: usize,
    second: usize,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct NamedEdge {
    action: usize,
    bindings: Vec<Value>,
    target: State,
}

impl CheckedModel {
    /// Compare adjacent generators of each proposed atom class on the exact
    /// reachable graph. This bounded experiment itself runs the full search.
    /// Its result is specific to this configured model and state invariant.
    pub fn study_ordered_equivariance(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        meter: &Meter,
    ) -> Result<OrderedEquivariance, Diagnostic> {
        if cfg!(feature = "branch-observation-study") {
            return Err(Diagnostic::InvalidRead);
        }
        let Query::Invariant(property) = query else {
            return Err(Diagnostic::InvalidRead);
        };
        let plan = self.template.ordered_orbit_plan(partitions, meter)?;
        for action in &self.template.actions {
            meter.charge()?;
            action
                .parameters
                .iter()
                .try_fold(0, |size, sort| checked_size(size, words(sort, meter, 0)?))?;
        }
        let generators = plan
            .axes
            .iter()
            .flat_map(|(sort, axis)| {
                axis.choices.iter().flat_map(move |ordinals| {
                    ordinals.windows(2).map(move |pair| Swap {
                        sort,
                        first: pair[0] as usize,
                        second: pair[1] as usize,
                    })
                })
            })
            .collect::<Vec<_>>();
        for _ in &generators {
            meter.charge()?;
        }
        let bound = self.template.bind(&self.constants);
        self.template.check_query_metered(query, Some(meter))?;
        self.template.execution.charge(meter)?;
        if !bound.admissible_instance(meter)? {
            return Ok(OrderedEquivariance::NoInstance);
        }
        audit(&bound, property, &generators, meter)
    }
}

fn audit(
    bound: &Bound<'_>,
    property: &Expr,
    generators: &[Swap<'_>],
    meter: &Meter,
) -> Result<OrderedEquivariance, Diagnostic> {
    let mut traversal = Run::new(meter);
    let mut retained_nodes = 0;
    let seeds = bound.visit_initial(meter, |state| {
        for &swap in generators {
            let renamed = swap.values(&state, meter)?;
            if !bound.template.init.predicate(&mut bound.context(
                &renamed,
                &[],
                &[],
                Some(meter),
            ))? {
                return Ok(ControlFlow::Break(()));
            }
        }
        retain(&mut traversal, &state, &mut retained_nodes)?;
        Ok(ControlFlow::Continue(()))
    })?;
    if seeds.is_break() {
        return Ok(OrderedEquivariance::InitialMismatch);
    }
    if traversal.states.is_empty() {
        return Ok(OrderedEquivariance::NoInitialState);
    }

    let mut reference = Run::new(meter);
    let mut index = 0;
    while index < traversal.states.len() {
        let source = traversal.states.get(index);
        let holds = property.predicate(&mut bound.context(&source, &[], &[], Some(meter)))?;
        let edges = named(bound, &mut reference, &source)?;
        for &swap in generators {
            let renamed = swap.values(&source, meter)?;
            if holds != property.predicate(&mut bound.context(&renamed, &[], &[], Some(meter)))? {
                return Ok(OrderedEquivariance::PropertyMismatch);
            }
            let actual = named(bound, &mut reference, &renamed)?;
            let mut expected = BTreeMap::new();
            for (edge, count) in &edges {
                let edge = NamedEdge {
                    action: edge.action,
                    bindings: swap.values(&edge.bindings, meter)?,
                    target: swap.values(&edge.target, meter)?,
                };
                meter_edge(&edge, meter)?;
                expected.insert(edge, *count);
            }
            if actual != expected {
                return Ok(OrderedEquivariance::TransitionMismatch);
            }
        }
        for edge in edges.keys() {
            retain(&mut traversal, &edge.target, &mut retained_nodes)?;
        }
        index += 1;
    }
    Ok(OrderedEquivariance::Agrees {
        states: index,
        generators: generators.len(),
    })
}

fn retain(run: &mut Run<'_>, state: &State, retained_nodes: &mut usize) -> Result<(), Diagnostic> {
    let nodes = count_nodes(state, run.meter)?;
    let row = run.states.row(state)?;
    if !run.states.contains(&row) {
        if run.states.len() == MAX_STATES || *retained_nodes + nodes > MAX_RETAINED_NODES {
            return Err(Diagnostic::StateLimit);
        }
        run.insert(row, None)?;
        *retained_nodes += nodes;
    }
    Ok(())
}

fn named(
    bound: &Bound<'_>,
    run: &mut Run<'_>,
    source: &State,
) -> Result<BTreeMap<NamedEdge, usize>, Diagnostic> {
    let mut edges = BTreeMap::new();
    let mut visited = 0;
    let mut retained_nodes = 0;
    let ControlFlow::<()>::Continue(()) = bound.visit_named(source, run, |run, edge: Edge| {
        visited += 1;
        if visited > MAX_EDGES_PER_SOURCE {
            return Err(Diagnostic::StateLimit);
        }
        let edge = NamedEdge {
            action: edge.action,
            bindings: edge.bindings,
            target: edge.target,
        };
        retained_nodes += meter_edge(&edge, run.meter)?;
        if retained_nodes > MAX_RETAINED_NODES {
            return Err(Diagnostic::StateLimit);
        }
        *edges.entry(edge).or_insert(0) += 1;
        Ok(ControlFlow::Continue(()))
    })?
    else {
        unreachable!("the collector never breaks");
    };
    Ok(edges)
}

fn meter_edge(edge: &NamedEdge, meter: &Meter) -> Result<usize, Diagnostic> {
    meter.charge()?;
    count_nodes(edge.bindings.iter().chain(&edge.target), meter)
}

fn count_nodes<'a>(
    values: impl IntoIterator<Item = &'a Value>,
    meter: &Meter,
) -> Result<usize, Diagnostic> {
    let mut total = 0;
    for value in values {
        let mut nodes = 0;
        value.account_nodes(&mut nodes, Some(meter))?;
        total += nodes;
    }
    Ok(total)
}

impl Swap<'_> {
    fn values(self, values: &[Value], meter: &Meter) -> Result<Vec<Value>, Diagnostic> {
        meter.charge()?;
        values
            .iter()
            .map(|value| self.value(value, meter))
            .collect()
    }

    fn value(self, value: &Value, meter: &Meter) -> Result<Value, Diagnostic> {
        meter.charge()?;
        match value.kind() {
            ValueRef::Atom(name, ordinal) if name.as_ref() == self.sort => {
                let image = if ordinal == self.first {
                    self.second
                } else if ordinal == self.second {
                    self.first
                } else {
                    ordinal
                };
                Ok(Value::Atom(name.clone(), image))
            }
            ValueRef::Bool(_) | ValueRef::Atom(_, _) => Ok(value.clone()),
            ValueRef::Record(values) => Ok(Value::Record(self.values(values, meter)?)),
            ValueRef::Seq(values) => Ok(Value::Seq(self.values(values, meter)?)),
            _ => Err(Diagnostic::InvalidRead),
        }
    }
}

#[cfg(test)]
mod tests;
