//! Experimental ordered pruning of grounded action bindings.
use std::convert::Infallible;
use std::ops::ControlFlow;
use std::sync::Arc;

use constraint_solver_finite_search::{
    PrunedVisitError, VisitDecision, VisitOutcome, visit_assignments_with_pruning,
};

use super::{
    Bound, CheckedModel, CheckedTemplate, Edge, Query, ReplayError, ReplayFailure, Report, Run,
    State, Step, Successors, Verdict, evaluation, replay::typed, tuple, write_target,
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

#[derive(Debug)]
pub struct PrefixTraversal {
    pub report: Report,
    pub candidates_visited: u64,
    pub prefix_rejections: u64,
    pub analysis_work: u64,
    pub replay_work: u64,
}

#[derive(Default)]
pub(super) struct PrefixCounts {
    pub(super) candidates: u64,
    pub(super) rejections: u64,
}

pub(super) struct PrefixPlan(Vec<(usize, Option<Vec<usize>>)>);

impl PrefixPlan {
    fn build(template: &CheckedTemplate, meter: &Meter) -> Result<Self, Diagnostic> {
        let mut actions = Vec::new();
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
            let mut prefixes = None;
            if arity > 0
                && let Step::Update {
                    guard: Expr::And(parts),
                    ..
                } = &action.step
            {
                let mut prefix = 0;
                let mut certified = Vec::new();
                for part in parts {
                    meter.charge()?;
                    let available = (remaining as u64).min(meter.remaining()) as usize;
                    let mut budget = available;
                    let analyzed = binding_prefix(part, arity, &mut prefix, &mut budget);
                    let spent = available - budget;
                    remaining -= spent;
                    if !meter.try_charge(spent as u64) {
                        return Err(Diagnostic::WorkLimit);
                    }
                    if analyzed.is_err() {
                        // The ordinary visitor remains valid when a certificate cannot be built.
                        certified.clear();
                        break;
                    }
                    certified.push(prefix);
                }
                if certified.len() == parts.len() && certified.iter().any(|&prefix| prefix < arity)
                {
                    prefixes = Some(certified);
                }
            }
            actions.push((id, prefixes));
        }
        Ok(Self(actions))
    }
}

impl CheckedModel {
    /// Experimental one-state successor comparison. Branch observation is excluded.
    pub fn study_prefix_successors(
        &self,
        source: &State,
        limit: u64,
    ) -> Result<Option<PrefixSuccessors>, Verdict> {
        if cfg!(feature = "branch-observation-study") {
            return Ok(None);
        }
        let meter = Meter::new(Some(limit));
        if !typed(&self.template.variables, source, Some(&meter)).map_err(evaluation)? {
            return Err(Verdict::Invalid(Diagnostic::InvalidLiteral));
        }
        self.template.execution.charge(&meter).map_err(evaluation)?;
        let plan = PrefixPlan::build(&self.template, &meter).map_err(evaluation)?;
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
        let meter = Meter::new(Some(limit));
        let bound = self.bound();
        let preflight = bound.preflight_fixed(query, &meter);
        let before_analysis = meter.work();
        let (plan, preliminary_verdict) = match preflight {
            Ok(true) => match PrefixPlan::build(&self.template, &meter) {
                Ok(plan) => (Some(plan), None),
                Err(error) => (None, Some(evaluation(error))),
            },
            Ok(false) => (None, Some(Verdict::NoInstance)),
            Err(verdict) => (None, Some(verdict)),
        };
        let analysis_work = meter.work() - before_analysis;
        let mut run = Run::new(&meter);
        run.prefix_plan = plan.as_ref();
        let mut verdict = preliminary_verdict.unwrap_or_else(|| {
            bound
                .search(query, &mut run)
                .unwrap_or_else(|verdict| verdict)
        });
        let before_replay = meter.work();
        if let Verdict::Violation(witness) = &verdict {
            match self.validate_path(
                query,
                &witness.initial,
                witness.edges.iter().map(Ok::<_, Infallible>),
                &meter,
            ) {
                Ok(()) => {}
                Err(ReplayFailure::Validation(ReplayError::Cutoff)) => verdict = Verdict::Cutoff,
                Err(ReplayFailure::Validation(error)) => return Err(error),
                Err(ReplayFailure::Decode(impossible)) => match impossible {},
            }
        }
        let candidates_visited = run.prefix_counts.candidates;
        let prefix_rejections = run.prefix_counts.rejections;
        Ok(Some(PrefixTraversal {
            report: Bound::report(run, verdict),
            candidates_visited,
            prefix_rejections,
            analysis_work,
            replay_work: meter.work() - before_replay,
        }))
    }
}

impl Bound<'_> {
    pub(super) fn visit_prefix_named<B>(
        &self,
        source: &State,
        run: &mut Run<'_>,
        plan: &PrefixPlan,
        mut visit: impl FnMut(&mut Run<'_>, Edge) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        let meter = run.meter;
        for (id, prefixes) in &plan.0 {
            let id = *id;
            let action = &self.template.actions[id];
            let arity = action.parameters.len();
            let result = visit_assignments_with_pruning(
                &self.template.parameter_widths[id],
                None,
                |ordinals, _| {
                    meter.charge()?;
                    run.prefix_counts.candidates = run.prefix_counts.candidates.saturating_add(1);
                    let bindings = tuple(&action.parameters, ordinals, meter, &self.storage)?;
                    let mut stream = |target| {
                        run.stats.named_edges = run.stats.named_edges.saturating_add(1);
                        visit(
                            run,
                            Edge {
                                action: id,
                                name: Arc::clone(&action.name),
                                bindings: bindings.clone(),
                                target,
                            },
                        )
                    };
                    let result = if let (
                        Some(prefixes),
                        Step::Update {
                            guard: Expr::And(parts),
                            writes,
                        },
                    ) = (prefixes, &action.step)
                    {
                        let mut cx = self
                            .context(source, &[], &bindings, Some(meter))
                            .with_binding_sorts(&action.parameters);
                        meter.charge()?;
                        for (part, &prefix) in parts.iter().zip(prefixes) {
                            if !part.predicate(&mut cx)? {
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
                        Value::Bool(true).account_nodes(&mut 0, Some(meter))?;
                        stream(write_target(source, writes, &mut cx)?)?
                    } else {
                        self.visit_targets(id, source, &bindings, meter, stream)?
                    };
                    Ok(match result {
                        ControlFlow::Break(found) => VisitDecision::Stop(found),
                        ControlFlow::Continue(()) => VisitDecision::Continue,
                    })
                },
            )
            .map_err(|error| match error {
                PrunedVisitError::Visitor(error) => error,
                PrunedVisitError::InvalidPrefix { .. } => Diagnostic::InvalidRead,
            })?;
            match result.outcome {
                VisitOutcome::Stopped(found) => return Ok(ControlFlow::Break(found)),
                VisitOutcome::Exhausted => {}
                VisitOutcome::Cutoff => return Err(Diagnostic::WorkLimit),
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}
