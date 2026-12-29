//! Experimental ordered pruning of grounded action bindings.
use std::convert::Infallible;
use std::ops::ControlFlow;

use constraint_solver_finite_search::{
    PrunedVisitError, VisitDecision, VisitOutcome, visit_assignments_with_pruning,
};

use super::{
    Bound, CheckedModel, CheckedTemplate, Query, ReplayError, ReplayFailure, Report, Run, State,
    Stats, Step, Successors, Verdict, binding_membership::MembershipPlan, evaluation,
    replay::typed, tuple, write_target,
};
use crate::expression::dependencies::binding_prefix;
use crate::{Diagnostic, Expr, Meter, Value};

const ANALYSIS_NODE_LIMIT: usize = 65_536;

#[derive(Debug)]
pub struct PrefixSuccessors {
    pub successors: Successors,
    pub candidates_visited: u64,
    pub prefix_rejections: u64,
    pub work: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixCutoff {
    Admission,
    Planning,
    Traversal,
    Replay,
}

#[derive(Debug)]
pub struct PrefixTraversal {
    /// The fixed-template study leaves the discovered valuations internal.
    pub report: Report,
    pub cutoff: Option<PrefixCutoff>,
    pub candidates_visited: u64,
    pub prefix_rejections: u64,
    pub analysis_work: u64,
    pub replay_work: u64,
}

/// Binding events observed by the experimental ordered pruning visitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrefixCounts {
    pub candidates: u64,
    pub rejections: u64,
}

/// The requested or selected ordered binding generator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BindingStrategy {
    #[default]
    Enumerate,
    Prefix,
    Membership,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BindingStrategyCounts {
    pub enumerate: u64,
    pub prefix: u64,
    pub membership: u64,
}

impl BindingStrategyCounts {
    fn record(&mut self, strategy: BindingStrategy) {
        let count = match strategy {
            BindingStrategy::Enumerate => &mut self.enumerate,
            BindingStrategy::Prefix => &mut self.prefix,
            BindingStrategy::Membership => &mut self.membership,
        };
        *count = count.saturating_add(1);
    }
}

/// Evidence for a prepared class binding plan. Started groups count
/// physical attempts, including a group interrupted during candidate
/// generation. Groups served entirely by a cache do not start a generator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingExecution {
    pub requested: BindingStrategy,
    /// Action declarations grouped by their selected generator. This omits
    /// empty parameter domains and includes nullary actions.
    pub planned_actions: BindingStrategyCounts,
    pub started_groups: BindingStrategyCounts,
}

enum GuardOp<'expr> {
    Enter,
    Test {
        expression: &'expr Expr,
        prefix: usize,
    },
    Finish,
}

pub(super) struct ActionPrefix<'expr> {
    pub(super) id: usize,
    guard: Option<Vec<GuardOp<'expr>>>,
    membership: Option<MembershipPlan<'expr>>,
}

pub(super) struct PrefixPlan<'expr> {
    actions: Vec<ActionPrefix<'expr>>,
    requested: BindingStrategy,
    planned_actions: BindingStrategyCounts,
}

impl ActionPrefix<'_> {
    fn strategy(&self) -> BindingStrategy {
        if self.membership.is_some() {
            BindingStrategy::Membership
        } else if self.guard.is_some() {
            BindingStrategy::Prefix
        } else {
            BindingStrategy::Enumerate
        }
    }
}

impl<'expr> PrefixPlan<'expr> {
    pub(super) fn actions(&self) -> &[ActionPrefix<'expr>] {
        &self.actions
    }

    pub(super) fn execution(&self, started_groups: BindingStrategyCounts) -> BindingExecution {
        BindingExecution {
            requested: self.requested,
            planned_actions: self.planned_actions,
            started_groups,
        }
    }

    pub(super) fn build(
        template: &'expr CheckedTemplate,
        meter: &Meter,
    ) -> Result<Self, Diagnostic> {
        Self::build_for(template, meter, false)
    }

    pub(super) fn build_for(
        template: &'expr CheckedTemplate,
        meter: &Meter,
        index_membership: bool,
    ) -> Result<Self, Diagnostic> {
        let mut actions = Vec::new();
        let mut planned_actions = BindingStrategyCounts::default();
        let mut remaining = ANALYSIS_NODE_LIMIT;
        for (id, (action, widths)) in template
            .actions
            .iter()
            .zip(&template.parameter_widths)
            .enumerate()
        {
            let arity = action.parameters.len();
            if !meter.try_charge((arity as u64).saturating_add(1)) {
                return Err(Diagnostic::WorkLimit);
            }
            if widths.contains(&0) {
                continue;
            }
            let guard = match &action.step {
                Step::Update {
                    guard: Expr::And(parts),
                    ..
                } if arity != 0 => plan_guard(parts, arity, &mut remaining, meter)?,
                _ => None,
            };
            let membership = match &action.step {
                Step::Update { guard, .. } if index_membership => {
                    MembershipPlan::build(&template.variables, &action.parameters, guard, meter)?
                }
                _ => None,
            };
            let plan = ActionPrefix {
                id,
                guard,
                membership,
            };
            planned_actions.record(plan.strategy());
            actions.push(plan);
        }
        let requested = if index_membership {
            BindingStrategy::Membership
        } else {
            BindingStrategy::Prefix
        };
        Ok(Self {
            actions,
            requested,
            planned_actions,
        })
    }
}

fn plan_guard<'expr>(
    parts: &'expr [Expr],
    arity: usize,
    remaining: &mut usize,
    meter: &Meter,
) -> Result<Option<Vec<GuardOp<'expr>>>, Diagnostic> {
    let mut frames = vec![parts.iter()];
    let mut ops = vec![GuardOp::Enter];
    let mut prefix = 0;
    let mut can_prune = false;
    while let Some(frame) = frames.last_mut() {
        if *remaining == 0 {
            return Ok(None);
        }
        *remaining -= 1;
        meter.charge()?;
        match frame.next() {
            None => {
                frames.pop();
                ops.push(GuardOp::Finish);
            }
            Some(Expr::And(parts)) => {
                frames.push(parts.iter());
                ops.push(GuardOp::Enter);
            }
            Some(expression) => {
                let available = meter.remaining_capped(*remaining);
                let mut budget = available;
                let analyzed = binding_prefix(expression, arity, &mut prefix, &mut budget);
                let spent = available - budget;
                *remaining -= spent;
                if !meter.try_charge(spent as u64) {
                    return Err(Diagnostic::WorkLimit);
                }
                if analyzed.is_err() {
                    return Ok(None);
                }
                can_prune |= prefix < arity;
                ops.push(GuardOp::Test { expression, prefix });
            }
        }
    }
    Ok(can_prune.then_some(ops))
}

impl CheckedModel {
    /// Experimental one-state successor comparison. Branch observation is excluded.
    pub fn study_prefix_successors(
        &self,
        source: &State,
        limit: u64,
    ) -> Result<Option<PrefixSuccessors>, Verdict> {
        self.study_binding_successors(source, limit, false)
    }

    /// Compare a leading membership index against the ordinary named successor stream.
    pub fn study_membership_successors(
        &self,
        source: &State,
        limit: u64,
    ) -> Result<Option<PrefixSuccessors>, Verdict> {
        self.study_binding_successors(source, limit, true)
    }

    fn study_binding_successors(
        &self,
        source: &State,
        limit: u64,
        index_membership: bool,
    ) -> Result<Option<PrefixSuccessors>, Verdict> {
        if cfg!(feature = "branch-observation-study") {
            return Ok(None);
        }
        let meter = Meter::new(Some(limit));
        if !typed(&self.template.variables, source, Some(&meter)).map_err(evaluation)? {
            return Err(Verdict::Invalid(Diagnostic::InvalidLiteral));
        }
        self.template.execution.charge(&meter).map_err(evaluation)?;
        let plan =
            PrefixPlan::build_for(&self.template, &meter, index_membership).map_err(evaluation)?;
        let mut run = Run::new(&meter);
        run.prefix_plan = Some(&plan);
        let mut named = Vec::new();
        let _ = self
            .bound()
            .visit_named(source, &mut run, |_, edge| {
                named.push(edge);
                Ok(ControlFlow::<()>::Continue(()))
            })
            .map_err(evaluation)?;
        Ok(Some(PrefixSuccessors {
            successors: Successors {
                named,
                stutter: source.clone(),
            },
            candidates_visited: run.prefix_counts.candidates,
            prefix_rejections: run.prefix_counts.rejections,
            work: meter.work(),
        }))
    }

    /// Compare fixed state invariants through ordinary BFS with pruned action binding generation.
    /// A violation is returned only after ordinary replay within the same allowance.
    pub fn study_prefix_safety(
        &self,
        query: &Query,
        limit: u64,
    ) -> Result<Option<PrefixTraversal>, ReplayError> {
        if cfg!(feature = "branch-observation-study") || !matches!(query, Query::Invariant(_)) {
            return Ok(None);
        }
        self.bound()
            .run_prefix_safety(query, &Meter::new(Some(limit)), true)
            .map(Some)
    }
}

impl CheckedTemplate {
    /// Study ordered binding pruning for an already fixed state invariant.
    /// Retains witness evidence and counters without exporting the visited valuations.
    pub fn study_fixed_safety_prefix(
        &self,
        query: &Query,
        limit: u64,
    ) -> Result<Option<PrefixTraversal>, ReplayError> {
        if cfg!(feature = "branch-observation-study") || !matches!(query, Query::Invariant(_)) {
            return Ok(None);
        }
        let meter = Meter::new(Some(limit));
        let mut constants = Vec::new();
        for fixed in &self.static_part.fixed {
            let Some(value) = fixed else {
                return Ok(None);
            };
            if let Err(error) = meter
                .charge()
                .and_then(|()| value.account_nodes(&mut 0, Some(&meter)))
            {
                let verdict = evaluation(error);
                return Ok(Some(PrefixTraversal {
                    cutoff: (verdict == Verdict::Cutoff).then_some(PrefixCutoff::Admission),
                    report: Report {
                        verdict,
                        stats: Stats {
                            work: meter.work(),
                            ..Stats::default()
                        },
                        states: Vec::new(),
                    },
                    candidates_visited: 0,
                    prefix_rejections: 0,
                    analysis_work: 0,
                    replay_work: 0,
                }));
            }
            constants.push(value.clone());
        }
        self.bind(&constants)
            .run_prefix_safety(query, &meter, false)
            .map(Some)
    }
}

impl Bound<'_> {
    fn run_prefix_safety(
        &self,
        query: &Query,
        meter: &Meter,
        retain_states: bool,
    ) -> Result<PrefixTraversal, ReplayError> {
        let preflight = self.preflight_fixed(query, meter);
        let before_analysis = meter.work();
        let mut cutoff = None;
        let (plan, preliminary_verdict) = match preflight {
            Ok(true) => match PrefixPlan::build(self.template, meter) {
                Ok(plan) => (Some(plan), None),
                Err(error) => {
                    cutoff = (error == Diagnostic::WorkLimit).then_some(PrefixCutoff::Planning);
                    (None, Some(evaluation(error)))
                }
            },
            Ok(false) => (None, Some(Verdict::NoInstance)),
            Err(verdict) => {
                cutoff = (verdict == Verdict::Cutoff).then_some(PrefixCutoff::Admission);
                (None, Some(verdict))
            }
        };
        let analysis_work = meter.work() - before_analysis;
        let mut run = Run::new(meter);
        run.prefix_plan = plan.as_ref();
        let mut verdict = preliminary_verdict.unwrap_or_else(|| {
            self.search(query, &mut run)
                .unwrap_or_else(|verdict| verdict)
        });
        if verdict == Verdict::Cutoff && cutoff.is_none() {
            cutoff = Some(PrefixCutoff::Traversal);
        }
        let before_replay = meter.work();
        if let Verdict::Violation(witness) = &verdict {
            match self.validate_path(
                query,
                &witness.initial,
                witness.edges.iter().map(Ok::<_, Infallible>),
                meter,
            ) {
                Ok(()) => {}
                Err(ReplayFailure::Validation(ReplayError::Cutoff)) => {
                    verdict = Verdict::Cutoff;
                    cutoff = Some(PrefixCutoff::Replay);
                }
                Err(ReplayFailure::Validation(error)) => return Err(error),
                Err(ReplayFailure::Decode(impossible)) => match impossible {},
            }
        }
        let candidates_visited = run.prefix_counts.candidates;
        let prefix_rejections = run.prefix_counts.rejections;
        run.stats.states = run.states.len();
        run.stats.work = meter.work();
        Ok(PrefixTraversal {
            report: Report {
                verdict,
                stats: run.stats,
                states: if retain_states {
                    run.states.iter().collect()
                } else {
                    Vec::new()
                },
            },
            cutoff,
            candidates_visited,
            prefix_rejections,
            analysis_work,
            replay_work: meter.work() - before_replay,
        })
    }
    pub(super) fn visit_prefix_group<B>(
        &self,
        source: &State,
        run: &mut Run<'_>,
        planned: &ActionPrefix<'_>,
        emit: &mut impl FnMut(
            &mut Run<'_>,
            &[usize],
            &[Value],
            State,
        ) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<VisitOutcome<B>, Diagnostic> {
        run.binding_groups.record(planned.strategy());
        let meter = run.meter;
        let id = planned.id;
        let action = &self.template.actions[id];
        let arity = action.parameters.len();
        let candidates = planned
            .membership
            .as_ref()
            .map(|plan| plan.candidates(source, meter))
            .transpose()?;
        let indexed_width = [candidates.as_ref().map_or(0, Vec::len)];
        let widths = if candidates.is_some() {
            &indexed_width[..]
        } else {
            &self.template.parameter_widths[id]
        };
        let result = visit_assignments_with_pruning(widths, None, |ordinals, _| {
            meter.charge()?;
            run.prefix_counts.candidates = run.prefix_counts.candidates.saturating_add(1);
            let ordinals = candidates
                .as_ref()
                .map_or(ordinals, |tuples| tuples[ordinals[0]].as_slice());
            let bindings = tuple(&action.parameters, ordinals, meter, &self.storage)?;
            let mut stream = |target| emit(run, ordinals, &bindings, target);
            let result = if let (Some(guard), Step::Update { writes, .. }) = (
                planned.guard.as_ref().filter(|_| candidates.is_none()),
                &action.step,
            ) {
                let mut cx = self
                    .context(source, &[], &bindings, Some(meter))
                    .with_binding_sorts(&action.parameters);
                for op in guard {
                    match *op {
                        GuardOp::Enter => meter.charge()?,
                        GuardOp::Finish => Value::Bool(true).account_nodes(&mut 0, Some(meter))?,
                        GuardOp::Test { expression, prefix } => {
                            if !expression.predicate(&mut cx)? {
                                if prefix == arity {
                                    return Ok(VisitDecision::Continue);
                                }
                                for _ in 0..=arity {
                                    meter.charge()?;
                                }
                                run.prefix_counts.rejections =
                                    run.prefix_counts.rejections.saturating_add(1);
                                return Ok(VisitDecision::SkipPrefix(prefix));
                            }
                        }
                    }
                }
                stream(write_target(source, writes, &mut cx)?)?
            } else {
                self.visit_targets(id, source, &bindings, meter, stream)?
            };
            Ok(match result {
                ControlFlow::Break(found) => VisitDecision::Stop(found),
                ControlFlow::Continue(()) => VisitDecision::Continue,
            })
        })
        .map_err(|error| match error {
            PrunedVisitError::Visitor(error) => error,
            PrunedVisitError::InvalidPrefix { .. } => Diagnostic::InvalidRead,
        })?;
        Ok(result.outcome)
    }
}
