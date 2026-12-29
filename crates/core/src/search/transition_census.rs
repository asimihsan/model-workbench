//! Measure complete action-group reuse without storing or replaying successors.
use std::collections::{BTreeSet, HashSet};

use super::{CheckedTemplate, InstanceReport, ProjectionReport, Query, Run, Step};
use crate::expression::dependencies::current_slots;
use crate::{Diagnostic, Meter};

const ANALYSIS_NODES: usize = 65_536;
const MAX_KEYS: usize = 16_384;
const MAX_ORDINALS: usize = 1_048_576;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ActionGroupCounts {
    pub completed: u64,
    pub empty: u64,
    pub repeated: u64,
    pub untracked: u64,
    pub named_edges: u64,
    pub generation_work: u64,
    pub repeated_generation_work: u64,
}

#[derive(Debug)]
pub struct TransitionReuseReport {
    pub reference: InstanceReport,
    /// An absent row marks a relational action, which has no certified write delta.
    pub actions: Vec<Option<ActionGroupCounts>>,
    pub retained_keys: usize,
    pub retained_ordinals: usize,
}

/// Reuse counts from the concrete states admitted by one search.
#[derive(Debug)]
pub struct TransitionReuseCounts {
    pub actions: Vec<Option<ActionGroupCounts>>,
    pub retained_keys: usize,
    pub retained_ordinals: usize,
}

#[derive(Debug)]
pub struct ProjectedTransitionReuseReport {
    pub reference: ProjectionReport,
    /// Absent when planning declines traversal or the census exceeds its cap.
    pub counts: Option<TransitionReuseCounts>,
}

#[derive(Debug)]
struct ActionCensus {
    reads: Vec<usize>,
    seen: HashSet<Vec<u32>>,
    counts: ActionGroupCounts,
}

pub(super) struct TransitionCensus {
    source: Option<usize>,
    actions: Vec<Option<ActionCensus>>,
    keys: usize,
    ordinals: usize,
}

pub(super) struct Group {
    action: usize,
    key: Vec<u32>,
    start_work: u64,
    start_edges: u64,
    pub(super) callback_work: u64,
}

impl CheckedTemplate {
    /// Observe reuse on a fixed-configured ordinary invariant check. Census
    /// analysis and retained keys have separate caps and do not change the
    /// ordinary check's deterministic work allowance.
    pub fn study_fixed_transition_reuse(
        &self,
        query: &Query,
        meter: &Meter,
    ) -> Result<Option<TransitionReuseReport>, Diagnostic> {
        if cfg!(feature = "branch-observation-study")
            || !query.is_invariant()
            || self.static_part.fixed.iter().any(Option::is_none)
        {
            return Ok(None);
        }
        let census = TransitionCensus::build(self)?;
        let mut pending = Some(census);
        let reference = self.run_with(query, None, meter, |bound, run| {
            run.transition_census = pending.take();
            let result = bound.search(query, run);
            pending = run.transition_census.take();
            result
        });
        let census = pending.expect("fixed census is returned after traversal");
        Ok(Some(TransitionReuseReport {
            reference,
            retained_keys: census.keys,
            retained_ordinals: census.ordinals,
            actions: census.into_actions(),
        }))
    }
}

impl TransitionCensus {
    pub(super) fn build(template: &CheckedTemplate) -> Result<Self, Diagnostic> {
        let mut remaining = ANALYSIS_NODES;
        let mut actions = Vec::with_capacity(template.actions.len());
        for action in &template.actions {
            remaining = remaining.checked_sub(1).ok_or(Diagnostic::WorkLimit)?;
            let Step::Update { guard, writes } = &action.step else {
                actions.push(None);
                continue;
            };
            let mut reads = BTreeSet::new();
            let expressions = std::iter::once(guard).chain(writes.iter().map(|(_, rhs)| rhs));
            for expression in expressions {
                reads.extend(current_slots(expression, &mut remaining)?);
            }
            actions.push(Some(ActionCensus {
                reads: reads.into_iter().collect(),
                seen: HashSet::new(),
                counts: ActionGroupCounts::default(),
            }));
        }
        Ok(Self {
            source: None,
            actions,
            keys: 0,
            ordinals: 0,
        })
    }

    pub(super) fn into_counts(self) -> TransitionReuseCounts {
        TransitionReuseCounts {
            retained_keys: self.keys,
            retained_ordinals: self.ordinals,
            actions: self.into_actions(),
        }
    }

    fn into_actions(self) -> Vec<Option<ActionGroupCounts>> {
        self.actions
            .into_iter()
            .map(|action| action.map(|action| action.counts))
            .collect()
    }

    pub(super) fn source(&mut self, index: usize) {
        self.source = Some(index);
    }

    pub(super) fn begin(run: &Run<'_>, action: usize) -> Option<Group> {
        let census = run.transition_census.as_ref()?;
        let source = census.source?;
        let group = census.actions.get(action)?.as_ref()?;
        let key = run.states.project_ordinals(source, &group.reads);
        Some(Group {
            action,
            key,
            start_work: run.meter.work(),
            start_edges: run.stats.named_edges,
            callback_work: 0,
        })
    }

    pub(super) fn complete(run: &mut Run<'_>, group: Group) {
        let Some(census) = &mut run.transition_census else {
            return;
        };
        let Some(action) = &mut census.actions[group.action] else {
            return;
        };
        let edges = run.stats.named_edges - group.start_edges;
        let generated = run.meter.work() - group.start_work - group.callback_work;
        let counts = &mut action.counts;
        counts.completed = counts.completed.saturating_add(1);
        counts.empty = counts.empty.saturating_add(u64::from(edges == 0));
        counts.named_edges = counts.named_edges.saturating_add(edges);
        counts.generation_work = counts.generation_work.saturating_add(generated);
        if action.seen.contains(&group.key) {
            counts.repeated = counts.repeated.saturating_add(1);
            counts.repeated_generation_work =
                counts.repeated_generation_work.saturating_add(generated);
        } else if census.keys < MAX_KEYS && group.key.len() <= MAX_ORDINALS - census.ordinals {
            census.keys += 1;
            census.ordinals += group.key.len();
            action.seen.insert(group.key);
        } else {
            counts.untracked = counts.untracked.saturating_add(1);
        }
    }
}
