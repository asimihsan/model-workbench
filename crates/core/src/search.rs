mod contrast;
mod execution;
mod exhaustion;
mod instance;
mod model;
mod order;
mod progress;
mod replay;
#[cfg(feature = "safety-orbit-study")]
mod safety_orbits;
mod seeds;
mod states;
mod temporal;
pub use contrast::{PinnedInvariant, ScheduleFailure, ScheduleOutcome, ScheduleReport};
pub use execution::{ExecutionInfo, ExecutionMode};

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
    AssessedFairnessRule, Fairness, FairnessKind, GraphReuseStats, GroundedFairnessRule, Lasso,
    LassoAssessment, LassoSchedule, LassoStart, ReplayDisablingEdges, ReplayFairness,
    ReplayFairnessPosition, ReplayFairnessRule, ReplayGuard, Response, ResponseCoverage,
    TemporalCall, TemporalChoices, TemporalContinuation, TemporalCoverage, TemporalCutoffPhase,
    TemporalGraphSession, TemporalQuery, TemporalReport, TemporalScheduleObservations,
    TemporalScheduleReport, TemporalStep, TemporalVerdict,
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
    static_part: CheckedStaticTemplate,
    variables: Vec<Sort>,
    init: Expr,
    actions: Vec<Action>,
    widths: Vec<usize>,
    parameter_widths: Vec<Vec<usize>>,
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
    initialized: bool,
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
            initialized: false,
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

    /// Select automatic unique-candidate execution or the original enumerator.
    pub fn set_execution(&mut self, mode: ExecutionMode) {
        self.execution.set(mode);
    }

    pub fn execution_info(&self) -> ExecutionInfo {
        self.execution.info()
    }

    pub fn check_query(&self, query: &Query) -> Result<(), Diagnostic> {
        self.check_query_metered(query, None)
    }

    fn check_query_metered(&self, query: &Query, meter: Option<&Meter>) -> Result<(), Diagnostic> {
        let (Query::Invariant(expr) | Query::Reachable(expr)) = query;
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
        require(expr.sort(&mut context)?, &Sort::Bool)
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
        let mut target = source.clone();
        for (index, expr) in writes {
            target[*index] = expr.eval(&mut cx)?;
        }
        for value in &target {
            value.account_nodes(&mut 0, meter)?;
        }
        Ok(Some(target))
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

    fn visit_named<B>(
        &self,
        source: &State,
        run: &mut Run<'_>,
        mut visit: impl FnMut(&mut Run<'_>, Edge) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        let _phase = crate::observe::span(crate::observe::Phase::Successors);
        for (id, action) in self.template.actions.iter().enumerate() {
            let result =
                visit_assignments(&self.template.parameter_widths[id], None, |ordinals, _| {
                    run.meter.charge()?;
                    let bindings = tuple(&action.parameters, ordinals, run.meter, &self.storage)?;
                    let mut record = |run: &mut Run<'_>, target: State| {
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
                    match &action.step {
                        Step::Update { guard, writes } => {
                            match self.update(
                                source,
                                &bindings,
                                &action.parameters,
                                guard,
                                writes,
                                Some(run.meter),
                            )? {
                                Some(target) => record(run, target),
                                None => Ok(ControlFlow::Continue(())),
                            }
                        }
                        Step::Relation(predicate) => {
                            if let Some(plan) = self.template.execution.action(id) {
                                let target = plan.evaluate(
                                    self,
                                    source,
                                    &bindings,
                                    &action.parameters,
                                    run.meter,
                                )?;
                                if predicate.predicate(
                                    &mut self
                                        .context(source, &target, &bindings, Some(run.meter))
                                        .with_binding_sorts(&action.parameters),
                                )? {
                                    return record(run, target);
                                }
                                return Ok(ControlFlow::Continue(()));
                            }
                            let candidates =
                                visit_assignments(&self.template.widths, None, |ordinals, _| {
                                    run.meter.charge()?;
                                    let target = tuple(
                                        &self.template.variables,
                                        ordinals,
                                        run.meter,
                                        &self.storage,
                                    )?;
                                    if predicate.predicate(
                                        &mut self
                                            .context(source, &target, &bindings, Some(run.meter))
                                            .with_binding_sorts(&action.parameters),
                                    )? {
                                        record(run, target)
                                    } else {
                                        Ok(ControlFlow::Continue(()))
                                    }
                                })?;
                            Ok(match candidates.outcome {
                                VisitOutcome::Stopped(found) => ControlFlow::Break(found),
                                _ => ControlFlow::Continue(()),
                            })
                        }
                    }
                })?;
            if let VisitOutcome::Stopped(found) = result.outcome {
                return Ok(ControlFlow::Break(found));
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn admissible_instance(&self, meter: &Meter) -> Result<bool, Diagnostic> {
        self.template
            .static_part
            .admissible_with_storage(&self.constants, meter, &self.storage)
    }

    fn search_fixed(&self, query: &Query, run: &mut Run<'_>) -> Result<Verdict, Verdict> {
        self.template
            .check_query_metered(query, Some(run.meter))
            .map_err(invalid)?;
        self.template
            .execution
            .charge(run.meter)
            .map_err(evaluation)?;
        if !self.admissible_instance(run.meter).map_err(evaluation)? {
            return Ok(Verdict::NoInstance);
        }
        self.search(query, run)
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
        let (Query::Invariant(expr) | Query::Reachable(expr)) = query;
        let invariant = matches!(query, Query::Invariant(_));
        let seed = self
            .visit_initial(run.meter, |state| {
                run.initialized = true;
                if !admit(&state, run.meter)? {
                    return Ok(ControlFlow::Continue(()));
                }
                let found = expr.predicate(&mut self.context(&state, &[], &[], Some(run.meter)))?
                    != invariant;
                let row = run.states.row(&state)?;
                run.insert(row, None)?;
                if found {
                    return Ok(ControlFlow::Break(run.states.len() - 1));
                }
                Ok(ControlFlow::Continue(()))
            })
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
            let result = self
                .visit_named(&state, run, |run, edge| {
                    visit_edge(&state, &edge);
                    if !admit(&edge.target, run.meter)? {
                        return Ok(ControlFlow::Continue(()));
                    }
                    let row = run.states.row(&edge.target)?;
                    if run.states.contains(&row) {
                        return Ok(ControlFlow::Continue(()));
                    }
                    let found =
                        expr.predicate(&mut self.context(&edge.target, &[], &[], Some(run.meter)))?
                            != invariant;
                    let taken = run.ground(edge.action, edge.bindings);
                    run.insert(row, Some((index, taken)))?;
                    Ok(if found {
                        ControlFlow::Break(run.states.len() - 1)
                    } else {
                        ControlFlow::Continue(())
                    })
                })
                .map_err(evaluation)?;
            if let ControlFlow::Break(found) = result {
                let witness = run.witness(found, &self.template.actions);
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
