mod assessment;
mod continuation;
mod fairness;
mod graph;
mod ids;
mod members;
mod observe_prefix;
mod path_table;
mod refinement;
mod replay;
mod response_cost;
mod rows;
mod rule_set;
mod scc;
mod seen;
mod witness;

pub use assessment::{AssessedFairnessRule, LassoAssessment};
pub use continuation::{TemporalChoices, TemporalContinuation};
pub use observe_prefix::PinnedResponse;
pub use refinement::{
    RefinementAction, RefinementArgument, RefinementError, RefinementFailures, RefinementMapping,
    RefinementModel, RefinementObligation, RefinementReport, check_refinement,
    replay_refinement_prefix,
};
pub use replay::{
    LassoSchedule, ReplayDisablingEdges, ReplayFairness, ReplayFairnessPosition,
    ReplayFairnessRule, ReplayGuard, TemporalCall, TemporalScheduleObservations,
    TemporalScheduleReport,
};
pub use response_cost::{MaximumResponseCost, ResponseOperationCost};

use std::{ops::ControlFlow, rc::Rc};

use constraint_solver_finite_search::{VisitOutcome, visit_assignments};

use super::{
    Bound, CheckedTemplate, Edge, GroundAction, InstanceStats, Run, State, Stats, states::States,
    tuple,
};
use crate::budget::{Meter, StaticTypeBudget};
use crate::domain::{DomainError, MAX_VALUE_NODES, axis_widths};
use crate::expression::{Context, require};
use crate::{Diagnostic, Expr, Sort, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

/// One grounded action obligation produced by a fairness clause.
#[derive(Debug, PartialEq, Eq)]
pub struct GroundedFairnessRule {
    pub kind: FairnessKind,
    pub action: usize,
    pub arguments: Vec<Value>,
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

/// The operation interrupted by a work cutoff in the active instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemporalCutoffPhase {
    GraphConstruction,
    Fairness,
    ResponseScan,
    SuffixReachability,
    FairScc,
    Witness,
}

impl TemporalCutoffPhase {
    /// Whether the active instance's reachable graph finished construction.
    pub fn graph_complete(self) -> bool {
        self != Self::GraphConstruction
    }
}

enum TemporalObservation<'a> {
    Phase(Option<TemporalCutoffPhase>),
    CompletedScan {
        clause: usize,
        triggered: bool,
        seeds: usize,
        bindings: &'a [Value],
    },
}

/// An atom binding whose completed response scan found no trigger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomTriggerAbsence {
    /// Zero-based position of the response clause.
    pub clause: usize,
    pub atom: Value,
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

/// Physical graph activity for an opt-in comparison. Charged work still
/// includes a graph construction for each attempted check that pays for one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphReuseStats {
    pub builds: usize,
    pub hits: usize,
}

/// Retains at most one complete temporal graph for an immutable model.
/// Each call still checks its query, admits its instance, and charges work
/// independently. Drop the session at the end of the comparison.
pub struct TemporalGraphSession {
    model: Rc<CheckedTemplate>,
    cache: GraphCache,
}

impl TemporalGraphSession {
    pub fn new(model: Rc<CheckedTemplate>) -> Self {
        Self {
            model,
            cache: GraphCache::default(),
        }
    }

    pub fn stats(&self) -> GraphReuseStats {
        self.cache.stats
    }

    pub fn check(
        &mut self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (TemporalReport, TemporalCoverage) {
        self.model
            .temporal_with_coverage(query, pinned, meter, Some(&mut self.cache), |_, _| {})
    }
}

#[derive(Default)]
struct GraphCache {
    entry: Option<PreparedGraph>,
    stats: GraphReuseStats,
}

type Parent = Option<(usize, Rc<GroundAction>)>;

struct PreparedGraph {
    constants: Vec<Value>,
    cost: u64,
    graph: graph::Graph,
    initialized: bool,
    named_edges: u64,
    states: States,
    parents: Vec<Parent>,
}

impl GraphCache {
    fn reuse(&mut self, constants: &[Value], meter: &Meter) -> Option<&PreparedGraph> {
        if self
            .entry
            .as_ref()
            .is_some_and(|entry| entry.constants == constants && meter.try_charge(entry.cost))
        {
            self.stats.hits += 1;
            self.entry.as_ref()
        } else {
            // In particular, release the resident graph before rebuilding a
            // partial graph at an allowance below its recorded cost.
            self.entry = None;
            self.stats.builds += 1;
            None
        }
    }
}

/// The current probe's meter and read-only view of traversal data.
struct GraphSearch<'a> {
    meter: &'a Meter,
    states: &'a States,
    parents: &'a [Parent],
}

impl Run<'_> {
    fn graph_search(&self) -> GraphSearch<'_> {
        GraphSearch {
            meter: self.meter,
            states: &self.states,
            parents: &self.parents,
        }
    }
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

    /// Check the arity, sorts and fixed values of a pinned assignment.
    /// This does not evaluate facts or initialization.
    pub fn validate_pinned_constants(
        &self,
        constants: &[Value],
        meter: &Meter,
    ) -> Result<(), Diagnostic> {
        self.static_part.validate_pin(constants, meter)
    }

    /// Visit the grounded rules of one facts-admissible pinned instance.
    /// The callback receives the zero-based source clause index in query order.
    /// This spends a separate inspection budget and evaluates no initial states
    /// or transitions. False means the instance fails its static facts.
    ///
    /// Inspection stops with an error beyond 4,096 rule occurrences or 4,096
    /// total argument value nodes, or when the callback returns an error.
    /// Discard observations if this call fails.
    pub fn visit_pinned_fairness(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        meter: &Meter,
        mut visit: impl FnMut(usize, GroundedFairnessRule) -> Result<(), Diagnostic>,
    ) -> Result<bool, Diagnostic> {
        self.check_temporal_metered(query, Some(meter))?;
        let storage = Rc::new(crate::expression::StorageContext::new(self.storage_mode()));
        let mut rules = 0;
        let mut argument_nodes = 0;
        let outcome = self.static_part.visit(
            Some(constants),
            meter,
            &mut InstanceStats::default(),
            &storage,
            |values, _| {
                self.bind_with_storage(values, Rc::clone(&storage))
                    .visit_ground_fairness(query, meter, |group, rule| {
                        if rules == MAX_VALUE_NODES {
                            return Err(DomainError::MaterializationLimit.into());
                        }
                        rules += 1;
                        for argument in &rule.key.bindings {
                            argument.account_nodes(&mut argument_nodes, Some(meter))?;
                        }
                        visit(
                            group,
                            GroundedFairnessRule {
                                kind: rule.kind,
                                action: rule.key.action,
                                arguments: rule.key.bindings,
                            },
                        )
                    })?;
                Ok(ControlFlow::Break(()))
            },
        )?;
        Ok(outcome.is_break())
    }

    pub fn run_temporal(&self, query: &TemporalQuery, meter: &Meter) -> TemporalReport {
        self.run_temporal_with(query, None, meter, None, |_| {})
    }

    pub fn run_temporal_pinned(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        meter: &Meter,
    ) -> TemporalReport {
        self.run_temporal_with(query, Some(constants), meter, None, |_| {})
    }

    /// Run the exact check and identify the active phase at a work cutoff.
    /// A cutoff before an instance starts has no active phase.
    pub fn run_temporal_with_progress(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (TemporalReport, Option<TemporalCutoffPhase>) {
        let mut phase = None;
        let report = self.run_temporal_with(query, pinned, meter, None, |observation| {
            if let TemporalObservation::Phase(active) = observation {
                phase = active;
            }
        });
        if report.verdict != TemporalVerdict::Cutoff {
            phase = None;
        }
        (report, phase)
    }

    /// Run the exact check and count completed trigger scans without charging
    /// extra work or continuing past a verdict.
    pub fn run_temporal_with_coverage(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (TemporalReport, TemporalCoverage) {
        self.temporal_with_coverage(query, pinned, meter, None, |_, _| {})
    }

    /// Retain up to 16 absent atom bindings from an exhaustive check of one
    /// admissible, initialized configuration. Collection adds no logical work.
    pub fn run_temporal_with_atom_trigger_absences(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (TemporalReport, TemporalCoverage, Vec<AtomTriggerAbsence>) {
        const MAX_EXAMPLES: usize = 16;
        let mut examples = Vec::new();
        let (report, scans) =
            self.temporal_with_coverage(query, pinned, meter, None, |clause, bindings| {
                if examples.len() < MAX_EXAMPLES
                    && let [atom] = bindings
                    && matches!(atom.kind(), crate::value::ValueRef::Atom(..))
                {
                    examples.push(AtomTriggerAbsence {
                        clause,
                        atom: atom.clone(),
                    });
                }
            });
        if !scans.exhaustive
            || report.instances.admissible != 1
            || report.instances.initialized != 1
        {
            examples.clear();
        }
        (report, scans, examples)
    }

    fn temporal_with_coverage(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
        cache: Option<&mut GraphCache>,
        mut observe_absence: impl FnMut(usize, &[Value]),
    ) -> (TemporalReport, TemporalCoverage) {
        let mut responses = vec![ResponseCoverage::default(); query.responses.len()];
        let report = self.run_temporal_with(query, pinned, meter, cache, |observation| {
            if let TemporalObservation::CompletedScan {
                clause,
                triggered,
                seeds,
                bindings,
            } = observation
            {
                let coverage = &mut responses[clause];
                if seeds != 0 {
                    coverage.pending = coverage.pending.saturating_add(1);
                    coverage.pending_seeds = coverage.pending_seeds.saturating_add(seeds as u64);
                } else if triggered {
                    coverage.immediate = coverage.immediate.saturating_add(1);
                } else {
                    coverage.no_trigger = coverage.no_trigger.saturating_add(1);
                    observe_absence(clause, bindings);
                }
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
        mut cache: Option<&mut GraphCache>,
        mut observe: impl FnMut(TemporalObservation<'_>),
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
                    let bound = self.bind_with_storage(values, Rc::clone(&storage));
                    let mut fair = false;
                    let result = bound.temporal_instance(
                        query,
                        meter,
                        values,
                        cache.as_deref_mut(),
                        &mut fair,
                        &mut observe,
                    );
                    instances.transition_work = instances
                        .transition_work
                        .saturating_add(meter.work() - before);
                    instances.initialized = instances
                        .initialized
                        .saturating_add(u64::from(result.initialized));
                    stats.states = stats.states.saturating_add(result.states);
                    stats.named_edges = stats.named_edges.saturating_add(result.named_edges);
                    fair_instances = fair_instances.saturating_add(u64::from(fair));
                    if let Some(lasso) = result.lasso? {
                        constants = Some(values.to_vec());
                        Ok(ControlFlow::Break(lasso))
                    } else {
                        observe(TemporalObservation::Phase(None));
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
                Ok(ControlFlow::Continue(())) if instances.initialized < instances.admissible => {
                    TemporalVerdict::NoInitialState
                }
                Ok(ControlFlow::Continue(())) if fair_instances < instances.initialized => {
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
        self.visit_ground_fairness(query, meter, |_, rule| {
            rules.push(rule);
            Ok(())
        })?;
        Ok(rules)
    }

    fn visit_ground_fairness(
        &self,
        query: &TemporalQuery,
        meter: &Meter,
        mut visit: impl FnMut(usize, GroundFairness) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        for (index, clause) in query.fairness.iter().enumerate() {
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
                visit(
                    index,
                    GroundFairness {
                        kind: clause.kind,
                        key: GroundAction {
                            action: clause.action,
                            bindings: arguments,
                        },
                    },
                )?;
                Ok::<_, Diagnostic>(ControlFlow::<()>::Continue(()))
            })?;
        }
        Ok(())
    }

    fn temporal_instance(
        &self,
        query: &TemporalQuery,
        meter: &Meter,
        constants: &[Value],
        mut cache: Option<&mut GraphCache>,
        fair: &mut bool,
        observe: &mut impl FnMut(TemporalObservation<'_>),
    ) -> InstanceSearch {
        if let Some(entry) = cache
            .as_deref_mut()
            .and_then(|cache| cache.reuse(constants, meter))
        {
            let input = GraphSearch {
                meter,
                states: &entry.states,
                parents: &entry.parents,
            };
            return InstanceSearch {
                lasso: self.temporal_on_graph(
                    query,
                    &input,
                    &entry.graph,
                    entry.initialized,
                    fair,
                    observe,
                ),
                initialized: entry.initialized,
                states: entry.states.len(),
                named_edges: entry.named_edges,
            };
        }
        let before = meter.work();
        let mut run = Run::new(meter);
        observe(TemporalObservation::Phase(Some(
            TemporalCutoffPhase::GraphConstruction,
        )));
        let graph = graph::Graph::build(self, &mut run);
        let cost = meter.work() - before;
        let lasso = graph.as_ref().map_err(|error| *error).and_then(|graph| {
            self.temporal_on_graph(
                query,
                &run.graph_search(),
                graph,
                run.initialized,
                fair,
                observe,
            )
        });
        let result = InstanceSearch {
            lasso,
            initialized: run.initialized,
            states: run.states.len(),
            named_edges: run.stats.named_edges,
        };
        if meter.work() != u64::MAX
            && let (Some(cache), Ok(graph)) = (cache, graph)
        {
            cache.entry = Some(PreparedGraph {
                constants: constants.to_vec(),
                cost,
                graph,
                initialized: result.initialized,
                named_edges: result.named_edges,
                states: run.states,
                parents: run.parents,
            });
        }
        result
    }

    fn temporal_on_graph(
        &self,
        query: &TemporalQuery,
        run: &GraphSearch<'_>,
        graph: &graph::Graph,
        initialized: bool,
        fair: &mut bool,
        observe: &mut impl FnMut(TemporalObservation<'_>),
    ) -> Result<Option<Lasso>, Diagnostic> {
        let meter = run.meter;
        let _phase = crate::observe::span(crate::observe::Phase::Fairness);
        if !initialized {
            return Ok(None);
        }
        observe(TemporalObservation::Phase(Some(
            TemporalCutoffPhase::Fairness,
        )));
        let fairness = self.ground_fairness(query, meter)?;
        // Every initialized finite full graph has a bottom SCC. Every
        // state-changing successor from it stays inside, so a closed walk
        // visiting the relevant internal edges satisfies every action rule.
        *fair = true;
        let evidence = graph::FairEvidence::build(graph, &fairness, meter)?;
        for (response, clause) in query.responses.iter().enumerate() {
            let widths = axis_widths(&clause.binders)?;
            let result = visit_assignments(&widths, None, |ordinals, _| {
                observe(TemporalObservation::Phase(Some(
                    TemporalCutoffPhase::ResponseScan,
                )));
                meter.charge()?;
                let bindings = tuple(&clause.binders, ordinals, meter, &self.storage)?;
                let search = witness::Suffix::build(
                    self,
                    run,
                    graph,
                    clause,
                    &bindings,
                    |triggers, seeds| {
                        observe(TemporalObservation::CompletedScan {
                            clause: response,
                            triggered: triggers != 0,
                            seeds: seeds.len(),
                            bindings: &bindings,
                        });
                        observe(TemporalObservation::Phase(Some(
                            TemporalCutoffPhase::SuffixReachability,
                        )));
                    },
                )?;
                observe(TemporalObservation::Phase(Some(
                    TemporalCutoffPhase::FairScc,
                )));
                let Some(component) = scc::fair_component_with_storage(
                    graph,
                    &evidence,
                    &search.allowed,
                    meter,
                    self.storage.temporal_storage_mode(),
                )?
                else {
                    return Ok::<_, Diagnostic>(ControlFlow::Continue(()));
                };
                observe(TemporalObservation::Phase(Some(
                    TemporalCutoffPhase::Witness,
                )));
                let lasso = search.lasso(self, run, graph, &component, response, bindings)?;
                Ok(ControlFlow::Break(lasso))
            })?;
            if let VisitOutcome::Stopped(lasso) = result.outcome {
                return Ok(Some(lasso));
            }
        }
        Ok(None)
    }
}

struct InstanceSearch {
    lasso: Result<Option<Lasso>, Diagnostic>,
    initialized: bool,
    states: usize,
    named_edges: u64,
}

#[cfg(test)]
mod progress_tests;
#[cfg(test)]
mod reuse_tests;
#[cfg(test)]
mod storage_tests;

#[cfg(test)]
mod continuation_tests;
