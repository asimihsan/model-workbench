//! Finite reference audit for a proposed ordered-state symmetry.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use super::{OrderedAtomPartition, checked_size, rename_values, words};
use crate::search::{
    Bound, CheckedModel, CheckedTemplate, Edge, ProjectionCutoff, ProjectionOutcome,
    ProjectionReport, Query, Run, State, Stats, Verdict,
};
use crate::{Diagnostic, Expr, Meter, Value};

const MAX_STATES: usize = 2_048;
const MAX_EDGES_PER_SOURCE: usize = 1_024;
const MAX_RETAINED_NODES: usize = 262_144;

/// One simultaneous pair exchange in a coupled atom renaming.
pub struct OrderedAtomSwap<'a> {
    pub sort: &'a str,
    pub first: usize,
    pub second: usize,
}

pub(super) type Image<'a> = BTreeMap<(&'a str, usize), usize>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderedEquivariance {
    Agrees { states: usize, generators: usize },
    InitialMismatch,
    PropertyMismatch,
    TransitionMismatch,
    NoInstance,
    NoInitialState,
}

/// Result of checking one transposition and then, if it agrees, exploring
/// its representative graph. Both phases use the caller's meter.
#[derive(Debug)]
pub struct CoupledSafetyStudy {
    pub audit: OrderedEquivariance,
    pub audit_work: u64,
    pub reduced: Option<ProjectionReport>,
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
        let generators = plan
            .generators()
            .map(|swap| {
                meter.charge()?;
                Ok(BTreeMap::from([
                    ((swap.sort, swap.first), swap.second),
                    ((swap.sort, swap.second), swap.first),
                ]))
            })
            .collect::<Result<Vec<_>, Diagnostic>>()?;
        audit_fixed(
            &self.template,
            &self.constants,
            query,
            property,
            &generators,
            meter,
        )
    }
}

impl CheckedTemplate {
    /// Compare one coupled atom renaming over the entire bounded reachable graph.
    /// All exchanges are simultaneous. This reference audit never admits orbit
    /// representatives or supplies a fast-path certificate.
    pub fn study_fixed_coupled_equivariance(
        &self,
        query: &Query,
        exchanges: &[OrderedAtomSwap<'_>],
        meter: &Meter,
    ) -> Result<OrderedEquivariance, Diagnostic> {
        let Query::Invariant(property) = query else {
            return Err(Diagnostic::InvalidRead);
        };
        let (image, constants) = coupled_input(self, exchanges, meter)?;
        audit_fixed(self, &constants, query, property, &[image], meter)
    }

    /// Require a successful exact graph audit before merging any state orbits
    /// of the same transposition. This reference experiment pays for both
    /// traversals, and checks concrete violations by replay.
    pub fn study_fixed_coupled_safety(
        &self,
        query: &Query,
        exchanges: &[OrderedAtomSwap<'_>],
        meter: &Meter,
    ) -> Result<CoupledSafetyStudy, Diagnostic> {
        let Query::Invariant(property) = query else {
            return Err(Diagnostic::InvalidRead);
        };
        let before = meter.work();
        let (image, constants) = coupled_input(self, exchanges, meter)?;
        let audit = audit_fixed(
            self,
            &constants,
            query,
            property,
            std::slice::from_ref(&image),
            meter,
        )?;
        let audit_work = meter.work() - before;
        let mut study = CoupledSafetyStudy {
            audit,
            audit_work,
            reduced: None,
        };
        if !matches!(audit, OrderedEquivariance::Agrees { .. }) {
            return Ok(study);
        }
        let argument_nodes = match bounded_arguments(self, meter) {
            Ok(nodes) => nodes,
            Err(Diagnostic::WorkLimit) => {
                study.reduced = Some(ProjectionReport {
                    outcome: ProjectionOutcome::Checked(Verdict::Cutoff),
                    stats: Stats {
                        work: meter.work(),
                        ..Stats::default()
                    },
                    analysis_work: meter.work(),
                    replay_work: 0,
                    binding_counts: None,
                    binding_execution: None,
                    cache_execution: None,
                    cutoff: Some(ProjectionCutoff::Planning),
                });
                return Ok(study);
            }
            Err(error) => return Err(error),
        };
        let bound = self.bind(&constants);
        study.reduced = Some(reduce(&bound, query, meter, &image, argument_nodes, None));
        Ok(study)
    }

    /// Whether the sort occurs and fits the ordered partition width limit.
    /// This alone does not certify the state layout or any exchange.
    pub fn fits_ordered_axis(&self, sort: &str) -> bool {
        self.scope
            .get(sort)
            .is_some_and(|&width| width <= super::MAX_AXIS)
    }

    /// A template without atom sorts cannot admit an atom exchange.
    pub fn has_ordered_atom_sorts(&self) -> bool {
        !self.scope.is_empty()
    }

    /// Whether this sort occurs in the checked template.
    pub fn has_ordered_atom_sort(&self, sort: &str) -> bool {
        self.scope.contains_key(sort)
    }
}

pub(super) fn reduce(
    bound: &Bound<'_>,
    query: &Query,
    meter: &Meter,
    image: &Image<'_>,
    argument_nodes: usize,
    selected_slots: Option<&BTreeSet<usize>>,
) -> ProjectionReport {
    let rename = |sort: &str, ordinal| image.get(&(sort, ordinal)).copied().unwrap_or(ordinal);
    super::traversal::run(
        bound,
        query,
        meter,
        meter.work(),
        argument_nodes,
        |state, meter| {
            // Projection selects slots, while the involution renames atoms
            // within each slot. These two operations commute.
            let mut fields = Vec::new();
            let values = if let Some(slots) = selected_slots {
                for &slot in slots {
                    let value = &state[slot];
                    value.account_nodes(&mut 0, Some(meter))?;
                    fields.push(value.clone());
                }
                &fields
            } else {
                state
            };
            let swapped = rename_values(values, meter, &rename)?;
            let mut nodes = 0;
            for value in values {
                let mut field_nodes = 0;
                value.account_nodes(&mut field_nodes, Some(meter))?;
                nodes += field_nodes;
            }
            let key = if swapped < *values {
                swapped
            } else {
                values.clone()
            };
            Ok((key, nodes))
        },
    )
}

pub(super) fn bounded_arguments(
    template: &CheckedTemplate,
    meter: &Meter,
) -> Result<usize, Diagnostic> {
    let mut argument_nodes = 0;
    for action in &template.actions {
        meter.charge()?;
        let mut nodes = 0;
        for sort in &action.parameters {
            meter.charge()?;
            nodes = checked_size(
                nodes,
                sort.maximum_value_nodes().ok_or(Diagnostic::StateLimit)?,
            )?;
        }
        argument_nodes = argument_nodes.max(nodes);
    }
    Ok(argument_nodes)
}

pub(super) fn coupled_input<'a>(
    template: &CheckedTemplate,
    exchanges: &[OrderedAtomSwap<'a>],
    meter: &Meter,
) -> Result<(Image<'a>, Vec<Value>), Diagnostic> {
    if cfg!(feature = "branch-observation-study") {
        return Err(Diagnostic::InvalidRead);
    }
    let image = coupled_image(template, exchanges, meter)?;
    Ok((image, fixed_constants(template, meter)?))
}

pub(super) fn coupled_image<'a>(
    template: &CheckedTemplate,
    exchanges: &[OrderedAtomSwap<'a>],
    meter: &Meter,
) -> Result<Image<'a>, Diagnostic> {
    if exchanges.is_empty() {
        return Err(Diagnostic::InvalidRead);
    }
    if exchanges.len() > super::MAX_KEY_WORDS {
        return Err(Diagnostic::StateLimit);
    }
    let mut image = Image::new();
    for &OrderedAtomSwap {
        sort,
        first,
        second,
    } in exchanges
    {
        meter.charge()?;
        let width = *template.scope.get(sort).ok_or(Diagnostic::InvalidRead)?;
        if first == second
            || first >= width
            || second >= width
            || image.insert((sort, first), second).is_some()
            || image.insert((sort, second), first).is_some()
        {
            return Err(Diagnostic::InvalidRead);
        }
    }
    Ok(image)
}

pub(super) fn fixed_constants(
    template: &CheckedTemplate,
    meter: &Meter,
) -> Result<Vec<Value>, Diagnostic> {
    let mut constants = Vec::new();
    for value in &template.static_part.fixed {
        meter.charge()?;
        let value = value.as_ref().ok_or(Diagnostic::InvalidRead)?;
        value.account_nodes(&mut 0, Some(meter))?;
        constants.push(value.clone());
    }
    Ok(constants)
}

fn audit_fixed(
    template: &CheckedTemplate,
    constants: &[Value],
    query: &Query,
    property: &Expr,
    generators: &[Image<'_>],
    meter: &Meter,
) -> Result<OrderedEquivariance, Diagnostic> {
    template
        .variables
        .iter()
        .try_fold(0, |size, sort| checked_size(size, words(sort, meter, 0)?))?;
    for action in &template.actions {
        meter.charge()?;
        action
            .parameters
            .iter()
            .try_fold(0, |size, sort| checked_size(size, words(sort, meter, 0)?))?;
    }
    let bound = template.bind(constants);
    template.check_query_metered(query, Some(meter))?;
    template.execution.charge(meter)?;
    if !bound.admissible_instance(meter)? {
        return Ok(OrderedEquivariance::NoInstance);
    }
    audit(&bound, property, generators, meter)
}

fn audit(
    bound: &Bound<'_>,
    property: &Expr,
    generators: &[Image<'_>],
    meter: &Meter,
) -> Result<OrderedEquivariance, Diagnostic> {
    let mut traversal = Run::new(meter);
    let mut retained_nodes = 0;
    let seeds = bound.visit_initial(meter, |state| {
        for generator in generators {
            let image =
                |sort: &str, ordinal| generator.get(&(sort, ordinal)).copied().unwrap_or(ordinal);
            let renamed = rename_values(&state, meter, &image)?;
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
        for generator in generators {
            let image =
                |sort: &str, ordinal| generator.get(&(sort, ordinal)).copied().unwrap_or(ordinal);
            let renamed = rename_values(&source, meter, &image)?;
            if holds != property.predicate(&mut bound.context(&renamed, &[], &[], Some(meter)))? {
                return Ok(OrderedEquivariance::PropertyMismatch);
            }
            let actual = named(bound, &mut reference, &renamed)?;
            let mut expected = BTreeMap::new();
            for (edge, count) in &edges {
                let edge = NamedEdge {
                    action: edge.action,
                    bindings: rename_values(&edge.bindings, meter, &image)?,
                    target: rename_values(&edge.target, meter, &image)?,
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

#[cfg(test)]
mod tests;
