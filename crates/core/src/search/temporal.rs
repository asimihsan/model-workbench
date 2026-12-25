mod fairness;
mod graph;
mod ids;
mod members;
mod path_table;
mod replay;
mod rows;
mod rule_set;
mod scc;
mod seen;
mod witness;

use std::ops::ControlFlow;

use constraint_solver_finite_search::{VisitOutcome, visit_assignments};

use super::{Bound, CheckedTemplate, Edge, GroundAction, InstanceStats, Run, State, Stats, tuple};
use crate::budget::{Meter, StaticTypeBudget};
use crate::domain::axis_widths;
use crate::expression::{Context, require};
use crate::{Diagnostic, Expr, Sort, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FairnessKind {
    Weak,
    Strong,
}

#[derive(Clone, Debug)]
pub struct Fairness {
    pub kind: FairnessKind,
    pub binders: Vec<Sort>,
    pub action: usize,
    /// Static expressions with the clause's binding frame.
    pub arguments: Vec<Expr>,
}

#[derive(Clone, Debug)]
pub struct Response {
    pub binders: Vec<Sort>,
    pub trigger: Expr,
    pub response: Expr,
}

#[derive(Clone, Debug)]
pub struct TemporalQuery {
    pub responses: Vec<Response>,
    pub fairness: Vec<Fairness>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemporalStep {
    Named(Edge),
    Stutter(State),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lasso {
    pub initial: State,
    pub steps: Vec<TemporalStep>,
    /// Zero-based position of the state repeated at the end of steps.
    pub loop_start: usize,
    /// Zero-based trigger position, at or before loop_start.
    pub trigger: usize,
    pub response: usize,
    pub bindings: Vec<Value>,
}

#[derive(Clone, Copy, Debug)]
pub struct LassoStart<'a> {
    pub initial: &'a State,
    pub loop_start: usize,
    pub trigger: usize,
    pub response: usize,
    pub bindings: &'a [Value],
}

impl Lasso {
    pub fn start(&self) -> LassoStart<'_> {
        LassoStart {
            initial: &self.initial,
            loop_start: self.loop_start,
            trigger: self.trigger,
            response: self.response,
            bindings: &self.bindings,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemporalVerdict {
    Violation(Lasso),
    Holds,
    NoInstance,
    NoInitialState,
    NoFairBehavior,
    Invalid(Diagnostic),
    EvaluationError(Diagnostic),
    Cutoff,
}

#[derive(Debug)]
pub struct TemporalReport {
    pub verdict: TemporalVerdict,
    pub stats: Stats,
    pub constants: Option<Vec<Value>>,
    pub instances: InstanceStats,
    pub fair_instances: u64,
}

/// Counts for one response clause across the instances and bindings visited.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResponseCoverage {
    /// Bindings with no trigger on any reachable state.
    pub no_trigger: u64,
    /// Bindings with a trigger, all of whose trigger states satisfy the response.
    pub immediate: u64,
    /// Bindings with at least one trigger state that does not satisfy the response.
    pub pending: u64,
    /// Pairs of one visited binding and one pending trigger state.
    pub pending_seeds: u64,
}

/// Trigger observations from one exact temporal check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemporalCoverage {
    /// One entry per response clause in query order. An interrupted trigger
    /// scan contributes no counts. A finished scan counts even if its later
    /// suffix search is interrupted.
    pub responses: Vec<ResponseCoverage>,
    /// The check returned `Holds` after examining every response binding in
    /// every admissible instance with an initial state. For other verdicts,
    /// use the verdict and instance counts to identify why the check ended.
    pub exhaustive: bool,
}

impl From<&Edge> for GroundAction {
    fn from(edge: &Edge) -> Self {
        Self {
            action: edge.action,
            bindings: edge.bindings.clone(),
        }
    }
}

struct GroundFairness {
    kind: FairnessKind,
    key: GroundAction,
}

fn map_invalid(error: Diagnostic) -> TemporalVerdict {
    if error == Diagnostic::WorkLimit {
        TemporalVerdict::Cutoff
    } else {
        TemporalVerdict::Invalid(error)
    }
}

impl CheckedTemplate {
    pub fn check_temporal(&self, query: &TemporalQuery) -> Result<(), Diagnostic> {
        self.check_temporal_metered(query, None)
    }

    fn check_temporal_metered(
        &self,
        query: &TemporalQuery,
        meter: Option<&Meter>,
    ) -> Result<(), Diagnostic> {
        let typing = StaticTypeBudget::new();
        let mut context = Context {
            constants: &self.static_part.sorts,
            current: crate::expression::Current::Slice(&self.variables),
            next: &[],
            bindings: vec![],
            scope: self.scope.clone(),
            meter,
            typing: Some(&typing),
            runtime: Default::default(),
            storage: None,
        };
        for response in &query.responses {
            axis_widths(&response.binders)?;
            for sort in &response.binders {
                sort.register(&mut context.scope)?;
            }
            context.bindings.clone_from(&response.binders);
            require(response.trigger.sort(&mut context)?, &Sort::Bool)?;
            require(response.response.sort(&mut context)?, &Sort::Bool)?;
        }
        context.current = crate::expression::Current::Slice(&[]);
        for fairness in &query.fairness {
            axis_widths(&fairness.binders)?;
            for sort in &fairness.binders {
                sort.register(&mut context.scope)?;
            }
            context.bindings.clone_from(&fairness.binders);
            let action = self
                .actions
                .get(fairness.action)
                .ok_or(Diagnostic::InvalidRead)?;
            if fairness.arguments.len() != action.parameters.len() {
                return Err(Diagnostic::TypeMismatch);
            }
            for (expr, expected) in fairness.arguments.iter().zip(&action.parameters) {
                require(expr.sort(&mut context)?, expected)?;
            }
        }
        Ok(())
    }

    pub fn run_temporal(&self, query: &TemporalQuery, meter: &Meter) -> TemporalReport {
        self.run_temporal_with(query, None, meter, |_, _, _| {})
    }

    pub fn run_temporal_pinned(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        meter: &Meter,
    ) -> TemporalReport {
        self.run_temporal_with(query, Some(constants), meter, |_, _, _| {})
    }

    /// Run the exact check and count completed trigger scans without charging
    /// extra work or continuing past a verdict.
    pub fn run_temporal_with_coverage(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (TemporalReport, TemporalCoverage) {
        let mut responses = vec![ResponseCoverage::default(); query.responses.len()];
        let report = self.run_temporal_with(query, pinned, meter, |clause, triggered, seeds| {
            let coverage = &mut responses[clause];
            if seeds != 0 {
                coverage.pending = coverage.pending.saturating_add(1);
                coverage.pending_seeds = coverage.pending_seeds.saturating_add(seeds as u64);
            } else if triggered {
                coverage.immediate = coverage.immediate.saturating_add(1);
            } else {
                coverage.no_trigger = coverage.no_trigger.saturating_add(1);
            }
        });
        let exhaustive = report.verdict == TemporalVerdict::Holds;
        (
            report,
            TemporalCoverage {
                responses,
                exhaustive,
            },
        )
    }

    fn run_temporal_with(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
        mut observe: impl FnMut(usize, bool, usize),
    ) -> TemporalReport {
        let storage = std::rc::Rc::new(crate::expression::StorageContext::new(self.storage_mode()));
        let mut instances = InstanceStats::default();
        let mut stats = Stats::default();
        let mut constants = None;
        let mut fair_instances = 0_u64;
        let verdict = if let Err(error) = self
            .check_temporal_metered(query, Some(meter))
            .and_then(|()| self.static_part.check_generation(pinned.is_none()))
            .and_then(|()| self.execution.charge(meter))
        {
            map_invalid(error)
        } else {
            let outcome = self.static_part.visit(
                pinned,
                meter,
                &mut instances,
                &storage,
                |values, instances| {
                    let before = meter.work();
                    let mut run = Run::new(meter);
                    let bound = self.bind_with_storage(values, std::rc::Rc::clone(&storage));
                    let mut fair = false;
                    let result = bound.temporal_instance(query, &mut run, &mut fair, &mut observe);
                    instances.transition_work = instances
                        .transition_work
                        .saturating_add(meter.work() - before);
                    instances.initialized = instances
                        .initialized
                        .saturating_add(u64::from(run.initialized));
                    stats.states = stats.states.saturating_add(run.states.len());
                    stats.named_edges = stats.named_edges.saturating_add(run.stats.named_edges);
                    fair_instances = fair_instances.saturating_add(u64::from(fair));
                    if let Some(lasso) = result? {
                        constants = Some(values.to_vec());
                        Ok(ControlFlow::Break(lasso))
                    } else {
                        Ok(ControlFlow::Continue(()))
                    }
                },
            );
            match outcome {
                Err(Diagnostic::WorkLimit) => TemporalVerdict::Cutoff,
                Err(Diagnostic::InvalidPinnedConstants) => {
                    map_invalid(Diagnostic::InvalidPinnedConstants)
                }
                Err(error) => TemporalVerdict::EvaluationError(error),
                Ok(ControlFlow::Break(lasso)) => TemporalVerdict::Violation(lasso),
                Ok(ControlFlow::Continue(())) if instances.admissible == 0 => {
                    TemporalVerdict::NoInstance
                }
                Ok(ControlFlow::Continue(())) if instances.initialized == 0 => {
                    TemporalVerdict::NoInitialState
                }
                Ok(ControlFlow::Continue(())) if fair_instances == 0 => {
                    TemporalVerdict::NoFairBehavior
                }
                Ok(ControlFlow::Continue(())) => TemporalVerdict::Holds,
            }
        };
        stats.work = meter.work();
        instances.structural_work = stats.work.saturating_sub(instances.transition_work);
        TemporalReport {
            verdict,
            stats,
            constants,
            instances,
            fair_instances,
        }
    }
}

impl Bound<'_> {
    fn ground_fairness(
        &self,
        query: &TemporalQuery,
        meter: &Meter,
    ) -> Result<Vec<GroundFairness>, Diagnostic> {
        let mut rules = Vec::new();
        for clause in &query.fairness {
            let widths = axis_widths(&clause.binders)?;
            visit_assignments(&widths, None, |ordinals, _| {
                meter.charge()?;
                let bindings = tuple(&clause.binders, ordinals, meter, &self.storage)?;
                let mut context = self
                    .context(&[], &[], &bindings, Some(meter))
                    .with_binding_sorts(&clause.binders);
                let arguments = clause
                    .arguments
                    .iter()
                    .map(|arg| arg.eval(&mut context))
                    .collect::<Result<_, _>>()?;
                rules.push(GroundFairness {
                    kind: clause.kind,
                    key: GroundAction {
                        action: clause.action,
                        bindings: arguments,
                    },
                });
                Ok::<_, Diagnostic>(ControlFlow::<()>::Continue(()))
            })?;
        }
        Ok(rules)
    }

    fn temporal_instance(
        &self,
        query: &TemporalQuery,
        run: &mut Run<'_>,
        fair: &mut bool,
        observe: &mut impl FnMut(usize, bool, usize),
    ) -> Result<Option<Lasso>, Diagnostic> {
        let meter = run.meter;
        let graph = graph::Graph::build(self, run)?;
        let _phase = crate::observe::span(crate::observe::Phase::Fairness);
        if !run.initialized {
            return Ok(None);
        }
        let fairness = self.ground_fairness(query, meter)?;
        // Every initialized finite full graph has a bottom SCC. Every
        // state-changing successor from it stays inside, so a closed walk
        // visiting the relevant internal edges satisfies every action rule.
        *fair = true;
        let evidence = graph::FairEvidence::build(&graph, &fairness, meter)?;
        for (response, clause) in query.responses.iter().enumerate() {
            let widths = axis_widths(&clause.binders)?;
            let result = visit_assignments(&widths, None, |ordinals, _| {
                meter.charge()?;
                let bindings = tuple(&clause.binders, ordinals, meter, &self.storage)?;
                let search = witness::Suffix::build(
                    self,
                    run,
                    &graph,
                    clause,
                    &bindings,
                    |triggered, seeds| {
                        observe(response, triggered, seeds);
                    },
                )?;
                let Some(component) = scc::fair_component_with_storage(
                    &graph,
                    &evidence,
                    &search.allowed,
                    meter,
                    self.storage.temporal_storage_mode(),
                )?
                else {
                    return Ok::<_, Diagnostic>(ControlFlow::Continue(()));
                };
                let lasso = search.lasso(self, run, &graph, &component, response, bindings)?;
                Ok(ControlFlow::Break(lasso))
            })?;
            if let VisitOutcome::Stopped(lasso) = result.outcome {
                return Ok(Some(lasso));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod storage_tests;
