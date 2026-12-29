//! Conservative syntactic inputs to a property and its state updates.
use std::collections::BTreeSet;

use super::{CheckedTemplate, Query, Step};
use crate::expression::dependencies::read_slots;
use crate::{Diagnostic, Meter, ReadSlots};

/// A possible source of the property's values or named edges.
#[derive(Debug, PartialEq, Eq)]
pub enum ActionInfluence {
    Update {
        action: usize,
        guard: ReadSlots,
        /// Only writes whose target is in the reported closure.
        writes: Vec<(usize, ReadSlots)>,
    },
    Relation {
        action: usize,
        predicate: ReadSlots,
    },
}

/// This report describes syntax, without establishing reachability,
/// causality or freedom from evaluation errors. Facts and initialization
/// are listed separately because either can rule out an entire search.
#[derive(Debug, PartialEq, Eq)]
pub struct PropertyInfluence {
    pub property: ReadSlots,
    pub initializer: ReadSlots,
    /// Read slots for each fact, in source order.
    pub facts: Vec<ReadSlots>,
    pub upstream_state: BTreeSet<usize>,
    pub actions: Vec<ActionInfluence>,
}

/// Maximum work charged by one syntactic property influence inspection.
pub const PROPERTY_INFLUENCE_WORK_LIMIT: u64 = 65_536;

impl CheckedTemplate {
    /// Inspect a checked behavioral template without exploring reachable states.
    /// The caller can set a smaller allowance than the capped analysis budget.
    pub fn inspect_property_influence(
        &self,
        query: &Query,
        limit: u64,
    ) -> (Result<PropertyInfluence, Diagnostic>, u64) {
        let meter = Meter::new(Some(limit.min(PROPERTY_INFLUENCE_WORK_LIMIT)));
        let report = self.influence(query, &meter);
        (report, meter.work())
    }

    fn influence(&self, query: &Query, meter: &Meter) -> Result<PropertyInfluence, Diagnostic> {
        let property = read_slots(query.expression(), meter)?;
        self.check_query_metered(query, Some(meter))?;
        let initializer = read_slots(&self.init, meter)?;
        let facts = self
            .static_part
            .facts
            .iter()
            .map(|fact| read_slots(fact, meter))
            .collect::<Result<_, _>>()?;
        let dependencies = self
            .actions
            .iter()
            .enumerate()
            .map(|(action, step)| -> Result<_, Diagnostic> {
                meter.charge()?;
                match &step.step {
                    Step::Update { guard, writes } => Ok(ActionInfluence::Update {
                        action,
                        guard: read_slots(guard, meter)?,
                        writes: writes
                            .iter()
                            .map(|(slot, expr)| Ok((*slot, read_slots(expr, meter)?)))
                            .collect::<Result<_, Diagnostic>>()?,
                    }),
                    Step::Relation(predicate) => Ok(ActionInfluence::Relation {
                        action,
                        predicate: read_slots(predicate, meter)?,
                    }),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;

        let mut upstream_state = BTreeSet::new();
        extend(&mut upstream_state, &property, meter)?;
        let named_edges = matches!(query, Query::TransitionInvariant(_));
        loop {
            let previous = upstream_state.len();
            for dependency in &dependencies {
                meter.charge()?;
                match dependency {
                    ActionInfluence::Update { guard, writes, .. } => {
                        let mut relevant = named_edges;
                        for (slot, inputs) in writes {
                            meter.charge()?;
                            if upstream_state.contains(slot) {
                                relevant = true;
                                extend(&mut upstream_state, inputs, meter)?;
                            }
                        }
                        if relevant {
                            extend(&mut upstream_state, guard, meter)?;
                        }
                    }
                    ActionInfluence::Relation { predicate, .. }
                        if named_edges || !upstream_state.is_empty() =>
                    {
                        // No deterministic frame is known. The entire
                        // relation can constrain a selected successor.
                        extend(&mut upstream_state, predicate, meter)?;
                    }
                    ActionInfluence::Relation { .. } => {}
                }
            }
            if upstream_state.len() == previous {
                break;
            }
        }

        let mut actions = Vec::new();
        for mut dependency in dependencies {
            meter.charge()?;
            match &mut dependency {
                ActionInfluence::Update { writes, .. } => {
                    for _ in writes.iter() {
                        meter.charge()?;
                    }
                    writes.retain(|(slot, _)| upstream_state.contains(slot));
                    if named_edges || !writes.is_empty() {
                        actions.push(dependency);
                    }
                }
                ActionInfluence::Relation { .. } => {
                    if named_edges || !upstream_state.is_empty() {
                        actions.push(dependency);
                    }
                }
            }
        }
        Ok(PropertyInfluence {
            property,
            initializer,
            facts,
            upstream_state,
            actions,
        })
    }
}

fn extend(state: &mut BTreeSet<usize>, slots: &ReadSlots, meter: &Meter) -> Result<(), Diagnostic> {
    for &slot in slots.current.iter().chain(&slots.next) {
        meter.charge()?;
        state.insert(slot);
    }
    Ok(())
}
