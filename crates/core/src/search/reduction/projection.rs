//! Admission-only quotient for the bounded fixed safety study.
use std::collections::HashSet;
use std::convert::Infallible;
use std::ops::ControlFlow;
use std::rc::Rc;

use super::super::{
    CheckedTemplate, InstanceStats, Query, ReplayError, ReplayFailure, Run, State, Stats, Verdict,
    evaluation, invalid,
};
use super::{ANALYSIS_WORK_LIMIT, audit};
use crate::expression::StorageContext;
use crate::{Diagnostic, Meter, Value};

const RETAINED_NODE_LIMIT: usize = 4_194_304;
const KEY_NODE_LIMIT: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionCutoff {
    Planning,
    Traversal,
    Retention,
    Replay,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProjectionOutcome {
    Checked(Verdict),
    Unsupported,
    ReplayRejected(ReplayError),
}

#[derive(Debug)]
pub struct ProjectionReport {
    pub outcome: ProjectionOutcome,
    /// Retained representatives and generated concrete named edges.
    pub stats: Stats,
    pub analysis_work: u64,
    pub replay_work: u64,
    pub cutoff: Option<ProjectionCutoff>,
}

impl CheckedTemplate {
    /// Experimental fixed safety traversal. This always builds its own
    /// dependency plan and never accepts a caller-supplied state key.
    pub fn study_fixed_safety_projection(
        &self,
        query: &Query,
        work_limit: u64,
    ) -> ProjectionReport {
        self.study_projected(query, work_limit, RETAINED_NODE_LIMIT)
    }

    fn study_projected(
        &self,
        query: &Query,
        work_limit: u64,
        retained_node_limit: usize,
    ) -> ProjectionReport {
        let mut report = ProjectionReport {
            outcome: ProjectionOutcome::Unsupported,
            stats: Stats::default(),
            analysis_work: 0,
            replay_work: 0,
            cutoff: None,
        };
        if cfg!(feature = "branch-observation-study") {
            return report;
        }
        let Query::Invariant(predicate) = query else {
            return report;
        };

        let meter = Meter::new(Some(work_limit));
        let storage = Rc::new(StorageContext::new(self.storage_mode()));
        let inspected = meter.charge();
        let result = inspected.and_then(|()| {
            for value in &self.static_part.fixed {
                meter.charge()?;
                if value.is_none() {
                    return Ok(ControlFlow::Break(ProjectionOutcome::Unsupported));
                }
            }
            if let Err(error) = self.check_query_metered(query, Some(&meter)) {
                return Ok(ControlFlow::Break(ProjectionOutcome::Checked(invalid(
                    error,
                ))));
            }
            self.execution.charge(&meter)?;
            self.static_part.visit(
                None,
                &meter,
                &mut InstanceStats::default(),
                &storage,
                |constants, _| {
                    let limit = (work_limit - meter.work()).min(ANALYSIS_WORK_LIMIT);
                    let analysis_meter = Meter::new(Some(limit));
                    let plan = audit(self, predicate, constants, &analysis_meter, limit);
                    report.analysis_work = analysis_meter.work();
                    if !meter.try_charge(report.analysis_work) {
                        return Err(Diagnostic::WorkLimit);
                    }
                    let Some(plan) = plan? else {
                        return Ok(ControlFlow::Break(ProjectionOutcome::Unsupported));
                    };
                    let argument_nodes = max_argument_nodes(self, &meter)?;
                    let Some(argument_nodes) = argument_nodes else {
                        return Ok(ControlFlow::Break(ProjectionOutcome::Unsupported));
                    };
                    let mut membership = Membership::new(
                        plan.transition_closure.into_iter().collect(),
                        argument_nodes,
                        retained_node_limit,
                    );
                    let bound = self.bind_with_storage(constants, Rc::clone(&storage));
                    let mut run = Run::new(&meter);
                    let verdict = bound
                        .search_with(
                            query,
                            &mut run,
                            |state, meter| membership.admit(state, meter),
                            None,
                        )
                        .unwrap_or_else(|verdict| verdict);
                    report.stats.states = run.states.len();
                    report.stats.named_edges = run.stats.named_edges;
                    if verdict == Verdict::Cutoff {
                        report.cutoff = Some(if membership.limited {
                            ProjectionCutoff::Retention
                        } else {
                            ProjectionCutoff::Traversal
                        });
                    }
                    if let Verdict::Violation(witness) = &verdict {
                        let _phase = crate::observe::span(crate::observe::Phase::Replay);
                        let before = meter.work();
                        let replay = self.validate_pinned_path(
                            query,
                            constants,
                            &witness.initial,
                            witness.edges.iter().map(Ok::<_, Infallible>),
                            &meter,
                        );
                        report.replay_work = meter.work() - before;
                        match replay {
                            Ok(()) => {}
                            Err(ReplayFailure::Validation(ReplayError::Cutoff)) => {
                                report.cutoff = Some(ProjectionCutoff::Replay);
                                return Ok(ControlFlow::Break(ProjectionOutcome::Checked(
                                    Verdict::Cutoff,
                                )));
                            }
                            Err(ReplayFailure::Validation(error)) => {
                                return Ok(ControlFlow::Break(ProjectionOutcome::ReplayRejected(
                                    error,
                                )));
                            }
                            Err(ReplayFailure::Decode(impossible)) => match impossible {},
                        }
                    }
                    Ok(ControlFlow::Break(ProjectionOutcome::Checked(verdict)))
                },
            )
        });
        report.outcome = match result {
            Ok(ControlFlow::Break(outcome)) => outcome,
            Ok(ControlFlow::Continue(())) => ProjectionOutcome::Checked(Verdict::NoInstance),
            Err(error) => ProjectionOutcome::Checked(evaluation(error)),
        };
        if report.outcome == ProjectionOutcome::Checked(Verdict::Cutoff) && report.cutoff.is_none()
        {
            report.cutoff = Some(ProjectionCutoff::Planning);
        }
        report.stats.work = meter.work();
        report
    }
}

fn max_argument_nodes(
    template: &CheckedTemplate,
    meter: &Meter,
) -> Result<Option<usize>, Diagnostic> {
    let mut maximum = 0;
    for action in &template.actions {
        meter.charge()?;
        let mut action_nodes = 0usize;
        for sort in &action.parameters {
            meter.charge()?;
            let Some(nodes) = sort
                .maximum_value_nodes()
                .and_then(|nodes| action_nodes.checked_add(nodes))
            else {
                return Ok(None);
            };
            action_nodes = nodes;
        }
        maximum = maximum.max(action_nodes);
    }
    Ok(Some(maximum))
}

struct Membership {
    slots: Vec<usize>,
    keys: HashSet<Vec<Value>>,
    retained_nodes: usize,
    argument_nodes: usize,
    retained_node_limit: usize,
    limited: bool,
}

impl Membership {
    fn new(slots: Vec<usize>, argument_nodes: usize, retained_node_limit: usize) -> Self {
        Self {
            slots,
            keys: HashSet::new(),
            retained_nodes: 0,
            argument_nodes,
            retained_node_limit,
            limited: false,
        }
    }

    fn admit(&mut self, source: &State, meter: &Meter) -> Result<bool, Diagnostic> {
        meter.charge()?;
        let mut key_nodes = 0;
        for &slot in &self.slots {
            let mut nodes = 0;
            source[slot].account_nodes(&mut nodes, Some(meter))?;
            key_nodes += nodes;
            if key_nodes > KEY_NODE_LIMIT {
                self.limited = true;
                return Err(Diagnostic::WorkLimit);
            }
        }
        let key: Vec<_> = self
            .slots
            .iter()
            .map(|&slot| source[slot].clone())
            .collect();
        if self.keys.contains(&key) {
            return Ok(false);
        }

        // Count the full concrete representative and a conservative upper
        // bound for its parent call, as well as the projected key itself.
        let mut retained = self
            .retained_nodes
            .saturating_add(key_nodes)
            .saturating_add(self.argument_nodes)
            .saturating_add(1);
        for value in source {
            let mut nodes = 0;
            value.account_nodes(&mut nodes, Some(meter))?;
            retained = retained.saturating_add(nodes);
        }
        if retained > self.retained_node_limit || self.keys.try_reserve(1).is_err() {
            self.limited = true;
            return Err(Diagnostic::WorkLimit);
        }
        self.keys.insert(key);
        self.retained_nodes = retained;
        Ok(true)
    }
}

#[cfg(all(test, not(feature = "branch-observation-study")))]
mod tests {
    use super::*;
    use crate::{Expr, Sort, Template};

    #[test]
    fn retention_failure_cannot_admit_an_empty_key_or_prove_exhaustion() {
        let truth = Expr::Literal(Sort::Bool, Value::Bool(true));
        let template = Template {
            constants: Vec::new(),
            variables: Vec::new(),
            facts: Vec::new(),
            init: truth.clone(),
            actions: Vec::new(),
        }
        .check()
        .unwrap();
        let query = Query::Invariant(truth);
        let limited = template.study_projected(&query, 1_000, 0);
        assert_eq!(limited.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
        assert_eq!(limited.cutoff, Some(ProjectionCutoff::Retention));
        assert_eq!(limited.stats.states, 0);
        let enough = template.study_projected(&query, 1_000, 1);
        assert_eq!(enough.outcome, ProjectionOutcome::Checked(Verdict::Holds));
        assert_eq!(enough.stats.states, 1);
    }
}
