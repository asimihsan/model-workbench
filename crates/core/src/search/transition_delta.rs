//! Bounded write-only replay for completed deterministic action groups.
use std::ops::ControlFlow;
use std::sync::Arc;

use super::{Bound, Edge, Run, State};
use crate::{Diagnostic, Value};

pub(super) struct PendingEdge {
    prefix: u64,
    bindings: Vec<u32>,
    written: Vec<Value>,
}

#[derive(Debug)]
pub(super) struct DeltaEdge {
    prefix: u64,
    bindings: Vec<u32>,
    values: Vec<u32>,
}

#[derive(Debug)]
pub(super) struct DeltaGroup {
    pub(super) edges: Vec<DeltaEdge>,
    pub(super) tail: u64,
}

pub(super) struct Capture {
    pub(super) after_callback: u64,
    pub(super) words: usize,
    pub(super) remaining_words: usize,
    pub(super) edges: Vec<DeltaEdge>,
}

impl Capture {
    pub(super) fn fits(&self, bindings: usize, written: usize) -> bool {
        3 + bindings + written <= self.remaining_words
    }

    // Only the named targets that already passed ordinary accounting reach here.
    // The target charge must be paid afresh on a hit because unmodified fields
    // may have different sizes under the same guard and write dependency key.
    pub(super) fn before_edge(
        &self,
        bindings: &[usize],
        written: &[usize],
        target: &State,
        work: u64,
    ) -> Option<PendingEdge> {
        if !self.fits(bindings.len(), written.len()) {
            return None;
        }
        let accounting = target.iter().try_fold(0, |sum, value| {
            Some(sum + u64::try_from(value.logical_nodes().ok()?).ok()?)
        })?;
        Some(PendingEdge {
            prefix: work
                .checked_sub(accounting)?
                .checked_sub(self.after_callback)?,
            bindings: bindings
                .iter()
                .map(|&ordinal| u32::try_from(ordinal).ok())
                .collect::<Option<_>>()?,
            written: written.iter().map(|&slot| target[slot].clone()).collect(),
        })
    }

    pub(super) fn after_edge(&mut self, edge: PendingEdge, run: &Run<'_>) -> Option<()> {
        let values = edge
            .written
            .iter()
            .map(|value| run.states.existing_value_number(value))
            .collect::<Option<Vec<_>>>()?;
        let words = 3 + edge.bindings.len() + values.len();
        self.remaining_words -= words;
        self.words += words;
        self.after_callback = run.meter.work();
        self.edges.push(DeltaEdge {
            prefix: edge.prefix,
            bindings: edge.bindings,
            values,
        });
        Some(())
    }
}

impl Bound<'_> {
    pub(super) fn visit_delta<B>(
        &self,
        id: usize,
        source: &State,
        run: &mut Run<'_>,
        group: &DeltaGroup,
        visit: &mut impl FnMut(&mut Run<'_>, Edge) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        let action = &self.template.actions[id];
        let written = self.template.successor_writes[id]
            .as_deref()
            .expect("deterministic writes");
        for delta in &group.edges {
            // The generation prefix consists of the original unit charges
            // up to target accounting, excluding the previous callback.
            if !run.meter.charge_unit_prefix(delta.prefix) {
                return Err(Diagnostic::WorkLimit);
            }
            let mut target = source.clone();
            for (&slot, &value) in written.iter().zip(&delta.values) {
                target[slot] = run.states.existing_value(value);
            }
            for value in &target {
                value.account_nodes(&mut 0, Some(run.meter))?;
            }
            let bindings = action
                .parameters
                .iter()
                .zip(&delta.bindings)
                .map(|(sort, &ordinal)| {
                    sort.decode_with_storage(ordinal as usize, None, &self.storage)
                })
                .collect::<Result<Vec<_>, _>>()?;
            run.stats.named_edges = run.stats.named_edges.saturating_add(1);
            if let Some(census) = &mut run.transition_census {
                census.record_delta_edge();
            }
            if let ControlFlow::Break(found) = visit(
                run,
                Edge {
                    action: id,
                    name: Arc::clone(&action.name),
                    bindings,
                    target,
                },
            )? {
                return Ok(ControlFlow::Break(found));
            }
        }
        if !run.meter.charge_unit_prefix(group.tail) {
            return Err(Diagnostic::WorkLimit);
        }
        Ok(ControlFlow::Continue(()))
    }
}
