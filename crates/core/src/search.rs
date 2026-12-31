#[cfg(feature = "behavioral-reduction-study")]
mod binding_membership;
#[cfg(feature = "behavioral-reduction-study")]
mod binding_prefix;
#[cfg(feature = "behavioral-reduction-study")]
mod boolean_safety;
#[cfg(feature = "behavioral-reduction-study")]
pub use boolean_safety::{BooleanSafety, BooleanSafetyAdmission};
mod conditional_effects;
pub use conditional_effects::ConditionalEffectGroup;
mod contrast;
mod execution;
mod exhaustion;
mod influence;
pub use influence::{ActionInfluence, PROPERTY_INFLUENCE_WORK_LIMIT, PropertyInfluence};
mod instance;
mod model;
mod order;
#[cfg(feature = "behavioral-reduction-study")]
mod ordered_orbits;
#[cfg(feature = "behavioral-reduction-study")]
pub use ordered_orbits::{
    CoupledSafetyStudy, OrderedAtomPartition, OrderedAtomSwap, OrderedEquivariance,
    OrderedOrbitKey, OrderedOrbitPlan,
};
mod progress;
#[cfg(feature = "behavioral-reduction-study")]
mod reduction;
#[cfg(feature = "behavioral-reduction-study")]
pub use reduction::{
    FixedSafetyAudit, ProjectionCutoff, ProjectionOutcome, ProjectionReport, ReductionDecline,
    ReductionPlan, ReductionPlanOutcome, SafetyReadAudit,
};
mod replay;
#[cfg(feature = "safety-orbit-study")]
mod safety_orbits;
mod seeds;
mod session;
#[cfg(feature = "shared-safety-study")]
mod shared_safety;
#[cfg(feature = "shared-safety-study")]
pub use shared_safety::{
    SharedInstanceRequest, SharedSafetyBatch, SharedSafetyResult, SharedTraversal,
};
#[cfg(all(
    feature = "shared-safety-study",
    feature = "behavioral-reduction-study"
))]
pub use shared_safety::{SharedProjectedSafetyBatch, SharedProjectedTraversal};
mod states;
#[cfg(feature = "behavioral-reduction-study")]
mod transition_census;
#[cfg(feature = "behavioral-reduction-study")]
mod transition_delta;
mod transitions;
pub use session::{GroundedStepError, ObservationScanError, PinnedExecution, StateChoice};
#[cfg(feature = "behavioral-reduction-study")]
pub use transition_census::{
    ActionGroupCounts, DeltaGroupCacheStats, EmptyGroupCacheLimits, EmptyGroupCacheStats,
    ProjectedDeltaCacheReport, ProjectedEmptyCacheReport, ProjectedTransitionReuseReport,
    TransitionCacheAvailability, TransitionCacheExecution, TransitionCacheKind,
    TransitionReuseCounts, TransitionReuseReport,
};
mod temporal;
#[cfg(feature = "behavioral-reduction-study")]
pub use binding_prefix::{
    BindingExecution, BindingStrategy, BindingStrategyCounts, PrefixCounts, PrefixCutoff,
    PrefixSuccessors, PrefixTraversal,
};
pub use contrast::{PinnedInvariant, ScheduleFailure, ScheduleOutcome, ScheduleReport};
pub use execution::{ExecutionInfo, ExecutionMode, InitializationFallback};
pub use temporal::{BoundedLassoError, BoundedLassoLimits, MAX_BOUNDED_LASSO_STEPS};

/// Transition counts for one named action in a labeled search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActionActivity {
    pub named: u64,
    pub changing: u64,
}

pub use instance::{
    CheckedStaticTemplate, GenerationMode, InstanceReport, InstanceStats, StaticReport,
    StaticTemplate, StaticVerdict, StaticVisit,
};
pub use order::{ActionOrder, GroundedUpdate, OrderFailureSteps};
use progress::ProgressObserver;
pub use progress::{CheckedLayer, ExpansionProgress, InvariantInstanceProgress, InvariantProgress};
pub use replay::{ReplayError, ReplayFailure};
pub use temporal::{
    AssessedFairnessRule, AtomTriggerAbsence, Fairness, FairnessKind, GraphReuseStats,
    GroundedFairnessRule, Lasso, LassoAssessment, LassoSchedule, LassoStart, MaximumResponseCost,
    PendingActionCount, PendingActionCoverage, PinnedResponse, ReplayDisablingEdges,
    ReplayFairness, ReplayFairnessPosition, ReplayFairnessRule, ReplayGuard, Response,
    ResponseCoverage, ResponseOperationCost, TemporalCall, TemporalChoices, TemporalContinuation,
    TemporalCoverage, TemporalCutoffPhase, TemporalGraphSession, TemporalQualityReport,
    TemporalQuery, TemporalReport, TemporalScheduleObservations, TemporalScheduleReport,
    TemporalStep, TemporalVerdict,
};
pub use temporal::{
    RefinementAction, RefinementArgument, RefinementError, RefinementFailures, RefinementMapping,
    RefinementModel, RefinementObligation, RefinementReport, check_refinement,
    replay_refinement_prefix,
};

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;

use constraint_solver_finite_search::{VisitOutcome, visit_assignments};

use crate::budget::{Meter, StaticTypeBudget};
use crate::expression::{Context, StorageContext, require};
use crate::{Diagnostic, Expr, Sort, Value};
use states::{Row, States};

pub type State = Vec<Value>;

#[derive(Clone, Debug)]
pub enum Step {
    Update {
        guard: Expr,
        writes: Vec<(usize, Expr)>,
    },
    Relation(Expr),
}

#[derive(Clone, Debug)]
pub struct Action {
    pub name: Arc<str>,
    pub parameters: Vec<Sort>,
    pub step: Step,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub constants: Vec<(Sort, Value)>,
    pub variables: Vec<Sort>,
    pub facts: Vec<Expr>,
    pub init: Expr,
    pub actions: Vec<Action>,
}

/// A behavioral model whose constants can be fixed or selected by finite search.
#[derive(Clone, Debug)]
pub struct Template {
    pub constants: Vec<(Sort, Option<Value>)>,
    pub variables: Vec<Sort>,
    pub facts: Vec<Expr>,
    pub init: Expr,
    pub actions: Vec<Action>,
}

#[derive(Debug)]
pub struct CheckedTemplate {
    execution: execution::Plans,
    #[cfg(all(
        feature = "branch-observation-study",
        feature = "behavioral-reduction-study"
    ))]
    has_observation_markers: bool,
    static_part: CheckedStaticTemplate,
    variables: Vec<Sort>,
    init: Expr,
    actions: Vec<Action>,
    widths: Vec<usize>,
    parameter_widths: Vec<Vec<usize>>,
    successor_writes: Vec<Option<Box<[usize]>>>,
    #[cfg(feature = "behavioral-reduction-study")]
    varying_layout: Option<(usize, u64)>,
    #[cfg(feature = "behavioral-reduction-study")]
    ordered_field_kinds: bool,
    scope: BTreeMap<Arc<str>, usize>,
}

#[derive(Debug)]
pub struct CheckedModel {
    template: CheckedTemplate,
    constants: Vec<Value>,
}

struct Bound<'a> {
    template: &'a CheckedTemplate,
    constants: Cow<'a, [Value]>,
    storage: Rc<StorageContext>,
}

#[derive(Clone, Debug)]
pub enum Query {
    Reachable(Expr),
    Invariant(Expr),
    /// Check every reachable named edge, including a named self-loop.
    /// Current reads refer to its source, and next reads to its target.
    TransitionInvariant(Expr),
}

impl Query {
    fn expression(&self) -> &Expr {
        match self {
            Self::Reachable(expr) | Self::Invariant(expr) | Self::TransitionInvariant(expr) => expr,
        }
    }

    fn is_invariant(&self) -> bool {
        !matches!(self, Self::Reachable(_))
    }

    fn is_transition(&self) -> bool {
        matches!(self, Self::TransitionInvariant(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    /// Declaration index is the action identity.
    pub action: usize,
    pub name: Arc<str>,
    pub bindings: Vec<Value>,
    pub target: State,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Successors {
    pub named: Vec<Edge>,
    pub stutter: State,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Witness {
    pub initial: State,
    pub edges: Vec<Edge>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Found(Witness),
    Violation(Witness),
    Holds,
    Unreachable,
    NoInstance,
    NoInitialState,
    Invalid(Diagnostic),
    EvaluationError(Diagnostic),
    TransitionPredicateError(Diagnostic),
    Cutoff,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub work: u64,
    pub states: usize,
    /// Named edges, including named self-loops, excluding implicit stutter.
    pub named_edges: u64,
}

#[derive(Debug)]
pub struct Report {
    pub verdict: Verdict,
    pub stats: Stats,
    /// Discovered valuations in breadth-first order. Partial for early outcomes.
    pub states: Vec<State>,
}

/// An action with the values bound to its parameters.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct GroundAction {
    action: usize,
    bindings: Vec<Value>,
}

struct Run<'a> {
    meter: &'a Meter,
    #[cfg(feature = "behavioral-reduction-study")]
    prefix_plan: Option<&'a binding_prefix::PrefixPlan<'a>>,
    #[cfg(feature = "behavioral-reduction-study")]
    prefix_counts: binding_prefix::PrefixCounts,
    #[cfg(feature = "behavioral-reduction-study")]
    binding_groups: BindingStrategyCounts,
    #[cfg(feature = "behavioral-reduction-study")]
    transition_census: Option<transition_census::TransitionCensus>,
    initialized: bool,
    initialization_cutoff: bool,
    stats: Stats,
    states: States,
    /// How each state was first reached: the source state and the action taken.
    parents: Vec<Option<(usize, Rc<GroundAction>)>>,
    /// Every action taken, held once however many edges it labels.
    actions: HashSet<Rc<GroundAction>>,
}

impl<'a> Run<'a> {
    fn new(meter: &'a Meter) -> Self {
        Self {
            meter,
            #[cfg(feature = "behavioral-reduction-study")]
            prefix_plan: None,
            #[cfg(feature = "behavioral-reduction-study")]
            prefix_counts: Default::default(),
            #[cfg(feature = "behavioral-reduction-study")]
            binding_groups: BindingStrategyCounts::default(),
            #[cfg(feature = "behavioral-reduction-study")]
            transition_census: None,
            initialized: false,
            initialization_cutoff: false,
            stats: Stats::default(),
            states: States::new(),
            parents: vec![],
            actions: HashSet::new(),
        }
    }

    fn insert(
        &mut self,
        row: Row,
        parent: Option<(usize, Rc<GroundAction>)>,
    ) -> Result<usize, Diagnostic> {
        let index = self.states.insert(row)?;
        // Only a newly added state has no parent entry yet.
        if index == self.parents.len() {
            self.parents.push(parent);
        }
        Ok(index)
    }

    fn ground(&mut self, action: usize, bindings: Vec<Value>) -> Rc<GroundAction> {
        let taken = GroundAction { action, bindings };
        if let Some(shared) = self.actions.get(&taken) {
            return Rc::clone(shared);
        }
        let shared = Rc::new(taken);
        self.actions.insert(Rc::clone(&shared));
        shared
    }

    fn witness(&self, mut index: usize, actions: &[Action]) -> Witness {
        let mut edges = Vec::new();
        while let Some((source, taken)) = &self.parents[index] {
            edges.push(Edge {
                action: taken.action,
                name: Arc::clone(&actions[taken.action].name),
                bindings: taken.bindings.clone(),
                target: self.states.get(index),
            });
            index = *source;
        }
        edges.reverse();
        Witness {
            initial: self.states.get(index),
            edges,
        }
    }
}

fn tuple(
    sorts: &[Sort],
    ordinals: &[usize],
    meter: &Meter,
    storage: &StorageContext,
) -> Result<State, Diagnostic> {
    sorts
        .iter()
        .zip(ordinals)
        .map(|(sort, n)| sort.decode_with_storage(*n, Some(meter), storage))
        .collect()
}

fn write_target(
    source: &State,
    writes: &[(usize, Expr)],
    cx: &mut Context<'_, Value>,
) -> Result<State, Diagnostic> {
    let mut target = source.clone();
    for (slot, expr) in writes {
        target[*slot] = expr.eval(cx)?;
    }
    for value in &target {
        value.account_nodes(&mut 0, cx.meter)?;
    }
    Ok(target)
}

fn evaluation(error: Diagnostic) -> Verdict {
    if error == Diagnostic::WorkLimit {
        Verdict::Cutoff
    } else {
        Verdict::EvaluationError(error)
    }
}

fn invalid(error: Diagnostic) -> Verdict {
    if error == Diagnostic::WorkLimit {
        Verdict::Cutoff
    } else {
        Verdict::Invalid(error)
    }
}

impl CheckedTemplate {
    /// Declared sorts of state variables, in layout order.
    pub fn variable_sorts(&self) -> &[Sort] {
        &self.variables
    }

    /// Declared sorts of a named action's parameters, in layout order.
    pub fn action_parameter_sorts(&self, action: usize) -> Option<&[Sort]> {
        self.actions
            .get(action)
            .map(|action| action.parameters.as_slice())
    }

    /// Traverse the reachable labeled graph and count every legal named edge.
    /// Counts follow declaration order. A cutoff retains the visited prefix.
    pub fn scan_action_activity(
        &self,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (InstanceReport, Vec<ActionActivity>) {
        let mut activity = vec![ActionActivity::default(); self.actions.len()];
        let query = Query::Invariant(Expr::Literal(Sort::Bool, Value::Bool(true)));
        let report = self.run_with(&query, pinned, meter, |bound, run| {
            bound.search_with_edges(
                &query,
                run,
                |_, _| Ok(true),
                None,
                |source, edge| {
                    let count = &mut activity[edge.action];
                    count.named = count.named.saturating_add(1);
                    if source != &edge.target {
                        count.changing = count.changing.saturating_add(1);
                    }
                },
            )
        });
        (report, activity)
    }

    pub fn storage_mode(&self) -> crate::StorageMode {
        self.static_part.storage_mode()
    }

    /// Select automatic certified execution or the original enumerator.
    pub fn set_execution(&mut self, mode: ExecutionMode) {
        self.execution.set(mode);
    }

    pub fn execution_info(&self) -> ExecutionInfo {
        self.execution.info()
    }

    /// Type-check the query and report whether its expression (including
    /// helper bodies) uses head, append or removeFirst. This is a planning
    /// hint only. Absence does not certify totality or symmetry.
    #[cfg(feature = "behavioral-reduction-study")]
    pub fn check_query_for_partial_queue_ops(&self, query: &Query) -> Result<bool, Diagnostic> {
        let typing = StaticTypeBudget::new();
        self.check_query_with_typing(query, None, &typing)?;
        Ok(typing.partial_queue_op.get())
    }

    pub fn check_query(&self, query: &Query) -> Result<(), Diagnostic> {
        self.check_query_metered(query, None)
    }

    fn check_query_metered(&self, query: &Query, meter: Option<&Meter>) -> Result<(), Diagnostic> {
        self.check_query_with_typing(query, meter, &StaticTypeBudget::new())
    }

    fn check_query_with_typing(
        &self,
        query: &Query,
        meter: Option<&Meter>,
        typing: &StaticTypeBudget,
    ) -> Result<(), Diagnostic> {
        let mut context = Context {
            constants: &self.static_part.sorts,
            current: crate::expression::Current::Slice(&self.variables),
            next: if query.is_transition() {
                &self.variables
            } else {
                &[]
            },
            bindings: vec![],
            scope: self.scope.clone(),
            meter,
            typing: Some(typing),
            runtime: Default::default(),
            storage: None,
        };
        require(query.expression().sort(&mut context)?, &Sort::Bool)
    }

    fn bind<'a>(&'a self, constants: &'a [Value]) -> Bound<'a> {
        self.bind_with_storage(constants, Rc::new(StorageContext::new(self.storage_mode())))
    }

    fn bind_with_storage<'a>(
        &'a self,
        constants: &'a [Value],
        storage: Rc<StorageContext>,
    ) -> Bound<'a> {
        let constants = storage.bind_constants(constants, &self.static_part.sorts);
        Bound {
            template: self,
            constants,
            storage,
        }
    }
}

impl Bound<'_> {
    fn context<'a>(
        &'a self,
        current: &'a [Value],
        next: &'a [Value],
        bindings: &[Value],
        meter: Option<&'a Meter>,
    ) -> Context<'a, Value> {
        self.context_with_current(
            crate::expression::Current::Slice(current),
            next,
            bindings,
            meter,
        )
    }

    fn context_with_current<'a>(
        &'a self,
        current: crate::expression::Current<'a, Value>,
        next: &'a [Value],
        bindings: &[Value],
        meter: Option<&'a Meter>,
    ) -> Context<'a, Value> {
        Context {
            constants: &self.constants,
            current,
            next,
            bindings: bindings.to_vec(),
            scope: BTreeMap::new(),
            meter,
            typing: None,
            runtime: self.storage.runtime_types(
                &self.template.static_part.sorts,
                if current.is_empty() {
                    &[]
                } else {
                    &self.template.variables
                },
                if next.is_empty() {
                    &[]
                } else {
                    &self.template.variables
                },
            ),
            storage: Some(&self.storage),
        }
    }

    fn update(
        &self,
        source: &State,
        bindings: &[Value],
        binding_sorts: &[Sort],
        guard: &Expr,
        writes: &[(usize, Expr)],
        meter: Option<&Meter>,
    ) -> Result<Option<State>, Diagnostic> {
        let mut cx = self
            .context(source, &[], bindings, meter)
            .with_binding_sorts(binding_sorts);
        if !guard.predicate(&mut cx)? {
            return Ok(None);
        }
        write_target(source, writes, &mut cx).map(Some)
    }

    fn run_fixed(&self, query: &Query, meter: &Meter) -> Report {
        let mut run = Run::new(meter);
        let verdict = self
            .search_fixed(query, &mut run)
            .unwrap_or_else(|verdict| verdict);
        Self::report(run, verdict)
    }

    fn report(mut run: Run<'_>, verdict: Verdict) -> Report {
        run.stats.states = run.states.len();
        run.stats.work = run.meter.work();
        Report {
            verdict,
            stats: run.stats,
            states: run.states.iter().collect(),
        }
    }

    /// Enumerate all named edges from a valuation, preserving action identity.
    fn successors(&self, source: &State, limit: Option<u64>) -> Result<Successors, Verdict> {
        if source.len() != self.template.widths.len()
            || !self
                .template
                .variables
                .iter()
                .zip(source)
                .all(|(sort, value)| sort.accepts(value))
        {
            return Err(Verdict::Invalid(Diagnostic::InvalidLiteral));
        }
        let mut named = Vec::new();
        let meter = Meter::new(limit);
        self.template.execution.charge(&meter).map_err(evaluation)?;
        let _ = self
            .visit_named(source, &mut Run::new(&meter), |_, edge| {
                named.push(edge);
                Ok(ControlFlow::<()>::Continue(()))
            })
            .map_err(evaluation)?;
        Ok(Successors {
            named,
            stutter: source.clone(),
        })
    }

    fn admissible_instance(&self, meter: &Meter) -> Result<bool, Diagnostic> {
        self.template
            .static_part
            .admissible_with_storage(&self.constants, meter, &self.storage)
    }

    fn search_fixed(&self, query: &Query, run: &mut Run<'_>) -> Result<Verdict, Verdict> {
        if !self.preflight_fixed(query, run.meter)? {
            return Ok(Verdict::NoInstance);
        }
        self.search(query, run)
    }

    fn preflight_fixed(&self, query: &Query, meter: &Meter) -> Result<bool, Verdict> {
        self.template
            .check_query_metered(query, Some(meter))
            .map_err(invalid)?;
        self.preflight_checked_fixed(meter)
    }

    fn preflight_checked_fixed(&self, meter: &Meter) -> Result<bool, Verdict> {
        self.template.execution.charge(meter).map_err(evaluation)?;
        self.admissible_instance(meter).map_err(evaluation)
    }

    fn search(&self, query: &Query, run: &mut Run<'_>) -> Result<Verdict, Verdict> {
        self.search_with(query, run, |_, _| Ok(true), None)
    }

    fn search_with(
        &self,
        query: &Query,
        run: &mut Run<'_>,
        admit: impl FnMut(&State, &Meter) -> Result<bool, Diagnostic>,
        observer: Option<&mut ProgressObserver>,
    ) -> Result<Verdict, Verdict> {
        self.search_with_edges(query, run, admit, observer, |_, _| {})
    }

    fn search_with_edges(
        &self,
        query: &Query,
        run: &mut Run<'_>,
        mut admit: impl FnMut(&State, &Meter) -> Result<bool, Diagnostic>,
        mut observer: Option<&mut ProgressObserver>,
        mut visit_edge: impl FnMut(&State, &Edge),
    ) -> Result<Verdict, Verdict> {
        enum Hit {
            State(usize),
            Edge(Edge),
            PredicateError(Diagnostic),
        }

        let expr = query.expression();
        let invariant = query.is_invariant();
        let transition = query.is_transition();
        let seed = self
            .visit_initial(run.meter, |state| {
                run.initialized = true;
                if !admit(&state, run.meter)? {
                    return Ok(ControlFlow::Continue(()));
                }
                let found = !transition
                    && expr.predicate(&mut self.context(&state, &[], &[], Some(run.meter)))?
                        != invariant;
                let row = run.states.row(&state)?;
                run.insert(row, None)?;
                if found {
                    return Ok(ControlFlow::Break(run.states.len() - 1));
                }
                Ok(ControlFlow::Continue(()))
            })
            .inspect_err(|error| run.initialization_cutoff = *error == Diagnostic::WorkLimit)
            .map_err(evaluation)?;
        if let ControlFlow::Break(index) = seed {
            let witness = run.witness(index, &self.template.actions);
            return Ok(if invariant {
                Verdict::Violation(witness)
            } else {
                Verdict::Found(witness)
            });
        }
        if let Some(observer) = observer.as_deref_mut() {
            observer.initial_states_finished(run.states.len());
        }
        if run.states.is_empty() {
            return Ok(Verdict::NoInitialState);
        }

        let mut index = 0;
        while index < run.states.len() {
            if let Some(observer) = observer.as_deref_mut() {
                observer.start_expansion();
            }
            let state = run.states.get(index);
            #[cfg(feature = "behavioral-reduction-study")]
            if let Some(census) = &mut run.transition_census {
                census.source(index);
            }
            let result = self
                .visit_named(&state, run, |run, edge| {
                    visit_edge(&state, &edge);
                    if !admit(&edge.target, run.meter)? {
                        return Ok(ControlFlow::Continue(()));
                    }
                    if transition {
                        let context = &mut self.context(&state, &edge.target, &[], Some(run.meter));
                        match expr.predicate(context) {
                            Ok(true) => {}
                            Ok(false) => return Ok(ControlFlow::Break(Hit::Edge(edge))),
                            Err(Diagnostic::WorkLimit) => return Err(Diagnostic::WorkLimit),
                            Err(error) => {
                                return Ok(ControlFlow::Break(Hit::PredicateError(error)));
                            }
                        }
                    }
                    let row = self.successor_row(run, index, &edge)?;
                    if run.states.contains(&row) {
                        return Ok(ControlFlow::Continue(()));
                    }
                    let found = !transition
                        && expr.predicate(&mut self.context(
                            &edge.target,
                            &[],
                            &[],
                            Some(run.meter),
                        ))? != invariant;
                    let taken = run.ground(edge.action, edge.bindings);
                    run.insert(row, Some((index, taken)))?;
                    Ok(if found {
                        ControlFlow::Break(Hit::State(run.states.len() - 1))
                    } else {
                        ControlFlow::Continue(())
                    })
                })
                .map_err(evaluation)?;
            if let ControlFlow::Break(found) = result {
                let witness = match found {
                    Hit::State(found) => run.witness(found, &self.template.actions),
                    Hit::Edge(edge) => {
                        let mut witness = run.witness(index, &self.template.actions);
                        witness.edges.push(edge);
                        witness
                    }
                    Hit::PredicateError(error) => {
                        return Ok(Verdict::TransitionPredicateError(error));
                    }
                };
                return Ok(if invariant {
                    Verdict::Violation(witness)
                } else {
                    Verdict::Found(witness)
                });
            }
            if let Some(observer) = observer.as_deref_mut() {
                observer.finish_expansion(run.states.len());
            }
            index += 1;
        }
        Ok(if invariant {
            Verdict::Holds
        } else {
            Verdict::Unreachable
        })
    }
}
