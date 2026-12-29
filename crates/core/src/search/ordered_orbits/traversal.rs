//! Shared bounded representative search and concrete witness checking.
use std::collections::HashSet;
use std::convert::Infallible;
use std::hash::Hash;

use crate::search::{
    Bound, ProjectionCutoff, ProjectionOutcome, ProjectionReport, Query, ReplayError,
    ReplayFailure, Run, State, Stats, Verdict, transition_census::TransitionCensus,
};
use crate::{Diagnostic, Meter};

const RETAINED_NODES: usize = 4_194_304;

pub(super) fn run<K: Eq + Hash>(
    bound: &Bound<'_>,
    query: &Query,
    meter: &Meter,
    analysis_work: u64,
    argument_nodes: usize,
    key: impl FnMut(&State, &Meter) -> Result<(K, usize), Diagnostic>,
) -> ProjectionReport {
    run_observed(
        bound,
        query,
        meter,
        analysis_work,
        argument_nodes,
        &mut None,
        key,
    )
}

pub(super) fn run_observed<K: Eq + Hash>(
    bound: &Bound<'_>,
    query: &Query,
    meter: &Meter,
    analysis_work: u64,
    argument_nodes: usize,
    census: &mut Option<TransitionCensus>,
    mut key: impl FnMut(&State, &Meter) -> Result<(K, usize), Diagnostic>,
) -> ProjectionReport {
    let mut report = ProjectionReport {
        outcome: ProjectionOutcome::Unsupported,
        stats: Stats::default(),
        analysis_work,
        replay_work: 0,
        binding_counts: None,
        cutoff: None,
    };
    let mut seen = HashSet::new();
    let mut retained = 0;
    let mut retention_cutoff = false;
    let mut run = Run::new(meter);
    run.transition_census = census.take();
    let result = bound
        .search_with(
            query,
            &mut run,
            |state, meter| {
                let (key, key_nodes) = key(state, meter)?;
                if seen.contains(&key) {
                    return Ok(false);
                }
                let mut nodes = key_nodes + 1;
                for value in state {
                    let mut field_nodes = 0;
                    value.account_nodes(&mut field_nodes, Some(meter))?;
                    nodes += field_nodes;
                }
                // The plan caps the logical argument payload of any retained
                // parent; include that bound once per representative.
                let total = retained + nodes + argument_nodes;
                if total > RETAINED_NODES || seen.try_reserve(1).is_err() {
                    retention_cutoff = true;
                    return Err(Diagnostic::WorkLimit);
                }
                retained = total;
                seen.insert(key);
                Ok(true)
            },
            None,
        )
        .unwrap_or_else(|verdict| verdict);
    *census = run.transition_census.take();
    if result == Verdict::Cutoff {
        report.cutoff = Some(if retention_cutoff {
            ProjectionCutoff::Retention
        } else {
            ProjectionCutoff::Traversal
        });
    }
    let before_replay = meter.work();
    report.outcome = if let Verdict::Violation(witness) = &result {
        let _phase = crate::observe::span(crate::observe::Phase::Replay);
        match bound.validate_path(
            query,
            &witness.initial,
            witness.edges.iter().map(Ok::<_, Infallible>),
            meter,
        ) {
            Ok(()) => ProjectionOutcome::Checked(result),
            Err(ReplayFailure::Validation(ReplayError::Cutoff)) => {
                report.cutoff = Some(ProjectionCutoff::Replay);
                ProjectionOutcome::Checked(Verdict::Cutoff)
            }
            Err(ReplayFailure::Validation(error)) => ProjectionOutcome::ReplayRejected(error),
            Err(ReplayFailure::Decode(impossible)) => match impossible {},
        }
    } else {
        ProjectionOutcome::Checked(result)
    };
    report.stats = Stats {
        work: meter.work(),
        states: run.states.len(),
        named_edges: run.stats.named_edges,
    };
    report.replay_work = meter.work() - before_replay;
    report
}
