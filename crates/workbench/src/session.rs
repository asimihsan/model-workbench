//! Experimental bounded stepping for a selected model instance.
#[cfg(test)]
mod ben_or_graph;
mod frontier;
mod history;
mod recording;
mod response;
mod safety;
mod sequence;

pub use frontier::{
    CommandPlan, CompatiblePath, FrontierCall, FrontierStatus, ObservationFrontier,
    OperationObservation, OperationPhase,
};
pub use history::{
    ACTION_HISTORY_STAGE_LIMIT, ActionHistoryFinding, ActionHistoryPattern, ActionHistoryReport,
    HistoryMembershipChange, HistoryObservation, HistoryStage, HistoryStatus, HistoryUpdate,
    MembershipDirection,
};
pub use model_workbench_protocol::state_field;
pub use recording::*;
pub use response::{ObservedObligation, ResponseObservation, ResponseObservationLimits};
pub use safety::{AcknowledgementGeneration, AtMostOnce, FencingOrder, RequestSlot, ResponseOrder};
pub use sequence::{
    SessionCall, SessionCheckpoint, SessionPrefix, SessionRun, SessionRunFailure,
    SessionStartFailure,
};

use std::collections::BTreeMap;

use model_workbench_core as core;

use crate::bindings::decode;
use crate::elaborate::{Elaboration, SelectedQuery, Selection};
use crate::{Binding, Diagnostic, DiagnosticKind, Document, Instance, State, Step};

/// An elaborated scenario and declared invariant, reusable for independent sessions.
pub struct SessionModel {
    selected: Selection,
    predicates: BTreeMap<String, core::Query>,
    source_sha256: String,
    scenario: String,
    property: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionError {
    Diagnostic(Diagnostic),
    InitialNotSelected,
    AmbiguousInitialState,
    InvalidCall(Diagnostic),
    Disabled,
    AmbiguousDestination,
    InvalidDestination,
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Diagnostic(error) | Self::InvalidCall(error) => std::fmt::Display::fmt(error, f),
            Self::InitialNotSelected => f.write_str("select an initial state first"),
            Self::AmbiguousInitialState => f.write_str("select one of several initial states"),
            Self::InvalidDestination => f.write_str("the selected destination is not permitted"),
            Self::Disabled => f.write_str("the selected action is disabled"),
            Self::AmbiguousDestination => {
                f.write_str("the selected action has several destinations")
            }
        }
    }
}

impl std::error::Error for SessionError {}

impl From<Diagnostic> for SessionError {
    fn from(value: Diagnostic) -> Self {
        Self::Diagnostic(value)
    }
}

/// A selected configuration and a shared work limit for all of its operations.
pub struct ModelSession<'a> {
    model: &'a SessionModel,
    instance: &'a Instance,
    execution: core::PinnedExecution<'a>,
    meter: core::Meter,
    initial: Option<core::State>,
    current: Option<core::State>,
}

/// A configuration whose scope and values are available for validation when opening a session.
/// Preparing once avoids re-elaborating or decoding the pin on reset or between steps.
pub struct SessionInstance<'a> {
    model: &'a SessionModel,
    instance: Instance,
    constants: Vec<core::Value>,
    setup_work: u64,
}

impl SessionModel {
    /// Select an existing behavioral invariant in the named scenario.
    pub fn prepare(
        document: &Document,
        scenario: &str,
        property: &str,
    ) -> Result<Self, Diagnostic> {
        Self::prepare_with_predicates(document, scenario, property, &[])
    }

    /// Prepare additional zero-argument Boolean predicates or invariants for state inspection.
    ///
    /// Only the selected invariant determines the identity and checks in sequence evidence.
    pub fn prepare_with_predicates(
        document: &Document,
        scenario: &str,
        property: &str,
        predicates: &[&str],
    ) -> Result<Self, Diagnostic> {
        let program = Elaboration::read(document.tree.root())?;
        let selected = program.select(scenario, property, core::StorageMode::Auto)?;
        if !matches!(
            &selected.plan,
            SelectedQuery::Behavior {
                query: core::Query::Invariant(_),
                ..
            }
        ) {
            return Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                "model sessions require a declared behavioral invariant",
            ));
        }
        let predicates = program.session_predicates(&selected, predicates)?;
        Ok(Self {
            selected,
            predicates,
            source_sha256: document.source_sha256().to_owned(),
            scenario: scenario.to_owned(),
            property: property.to_owned(),
        })
    }

    pub fn source_sha256(&self) -> &str {
        &self.source_sha256
    }

    pub fn scenario(&self) -> &str {
        &self.scenario
    }

    pub fn property(&self) -> &str {
        &self.property
    }

    /// Bind an explicit instance, or use the complete fixed configuration of the scenario.
    pub fn bind(
        &self,
        instance: Option<&Instance>,
        work_limit: u64,
    ) -> Result<SessionInstance<'_>, Diagnostic> {
        let meter = core::Meter::new(Some(work_limit));
        let (instance, constants) = if let Some(instance) = instance {
            if instance.scope != self.selected.atoms {
                return Err(Diagnostic::new(
                    DiagnosticKind::Input,
                    "pinned scope does not match scenario",
                ));
            }
            let constants =
                crate::queries::decode_constants(&self.selected, &instance.bindings, &meter)?;
            (instance.clone(), constants)
        } else {
            let constants = self
                .selected
                .constants
                .iter()
                .map(|(_, value)| value.clone())
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| {
                    Diagnostic::new(
                        DiagnosticKind::Input,
                        "unbound constants require an explicit instance",
                    )
                })?;
            (
                crate::report::instance(&self.selected, constants.clone()),
                constants,
            )
        };
        Ok(SessionInstance {
            model: self,
            instance,
            constants,
            setup_work: meter.work(),
        })
    }
}

impl SessionInstance<'_> {
    /// The elaborated source and query used by this instance.
    pub fn model(&self) -> &SessionModel {
        self.model
    }

    /// The selected configuration supplied when opening a session.
    pub fn configuration(&self) -> &Instance {
        &self.instance
    }

    /// Work spent decoding an explicitly supplied configuration.
    pub fn setup_work(&self) -> u64 {
        self.setup_work
    }

    /// Open a session with a new allowance for pin validation and execution.
    pub fn open(&self, work_limit: u64) -> Result<ModelSession<'_>, Diagnostic> {
        self.open_with_work(work_limit).map_err(|(error, _)| error)
    }

    fn open_with_work(&self, work_limit: u64) -> Result<ModelSession<'_>, (Diagnostic, u64)> {
        let meter = core::Meter::new(Some(work_limit));
        let SelectedQuery::Behavior { model, query } = &self.model.selected.plan else {
            unreachable!("session preparation selects only behavioral queries");
        };
        let execution = model
            .pinned_execution(query, &self.constants, &meter)
            .map_err(|error| (execution_error(error, &meter), meter.work()))?;
        Ok(ModelSession {
            model: self.model,
            instance: &self.instance,
            execution,
            meter,
            initial: None,
            current: None,
        })
    }
}

impl ModelSession<'_> {
    pub fn instance(&self) -> &Instance {
        self.instance
    }

    pub fn work(&self) -> u64 {
        self.meter.work()
    }

    /// List admissible initial states, with a cutoff if more than 4,096 rows are needed.
    pub fn initial_states(&self) -> Result<Vec<State>, SessionError> {
        Ok(self
            .raw_initial_states()?
            .into_iter()
            .map(|state| self.named(state))
            .collect())
    }

    /// Select the unique initial state after a complete search.
    pub fn select_unique_initial(&mut self) -> Result<(), SessionError> {
        match self
            .execution
            .unique_initial(&self.meter)
            .map_err(|error| execution_error(error, &self.meter))?
        {
            core::StateChoice::Unique(state) => {
                self.set_initial(state);
                Ok(())
            }
            core::StateChoice::None => {
                Err(Diagnostic::new(DiagnosticKind::NoInitialState, "no initial state").into())
            }
            core::StateChoice::Ambiguous => Err(SessionError::AmbiguousInitialState),
        }
    }

    /// Select an explicit initial valuation and verify the original initialization predicate.
    pub fn select_initial(&mut self, state: &State) -> Result<(), SessionError> {
        let selected = &self.model.selected;
        let state = decode(&selected.atoms, &selected.variables, state, &self.meter)?;
        self.execution
            .validate_initial(&state, &self.meter)
            .map_err(|error| execution_error(error, &self.meter))?;
        self.set_initial(state);
        Ok(())
    }

    /// Restore the selected start while keeping all work already charged.
    pub fn reset(&mut self) -> Result<(), SessionError> {
        let initial = self
            .initial
            .as_ref()
            .ok_or(SessionError::InitialNotSelected)?;
        crate::bindings::charge_decode(&self.meter)?;
        self.current = Some(initial.clone());
        Ok(())
    }

    pub fn state(&self) -> Result<State, SessionError> {
        Ok(self.named(self.current()?.clone()))
    }

    /// List legal named edges, including explicit self-loops, up to the session list limit.
    pub fn enabled_edges(&self) -> Result<Vec<Step>, SessionError> {
        let edges = self
            .execution
            .enabled_edges(self.current()?, &self.meter)
            .map_err(|error| execution_error(error, &self.meter))?;
        Ok(edges
            .into_iter()
            .map(|edge| crate::report::named_step(&self.model.selected, edge))
            .collect())
    }

    /// Evaluate the invariant selected when the model was prepared.
    pub fn evaluate(&self) -> Result<bool, SessionError> {
        Ok(self
            .execution
            .evaluate(self.current()?, &self.meter)
            .map_err(|error| execution_error(error, &self.meter))?)
    }

    /// Evaluate a prepared state predicate against the current state and pinned configuration.
    pub fn evaluate_named(&self, name: &str) -> Result<bool, SessionError> {
        if name == self.model.property() {
            return self.evaluate();
        }
        let query = self.model.predicates.get(name).ok_or_else(|| {
            Diagnostic::new(
                DiagnosticKind::Input,
                format!("unprepared state predicate {name}"),
            )
        })?;
        self.execution
            .evaluate_state_query(query, self.current()?, &self.meter)
            .map_err(|error| execution_error(error, &self.meter).into())
    }

    /// Apply one call only after establishing a unique destination.
    pub fn apply(&mut self, action: &str, arguments: &[Binding]) -> Result<(), SessionError> {
        let state = self.current()?;
        let call = self.decode_call(action, arguments)?;
        match self
            .execution
            .grounded_destination(state, &call, &self.meter)
            .map_err(|error| match error {
                core::GroundedStepError::InvalidCall => invalid_arguments(action),
                core::GroundedStepError::Evaluation(error) => {
                    execution_error(error, &self.meter).into()
                }
            })? {
            core::StateChoice::Unique(state) => {
                self.current = Some(state);
                Ok(())
            }
            core::StateChoice::None => Err(SessionError::Disabled),
            core::StateChoice::Ambiguous => Err(SessionError::AmbiguousDestination),
        }
    }

    /// Apply an explicitly chosen destination after validating the original transition.
    pub fn apply_to(
        &mut self,
        action: &str,
        arguments: &[Binding],
        destination: &State,
    ) -> Result<(), SessionError> {
        let source = self.current()?;
        let call = self.decode_call(action, arguments)?;
        let SelectedQuery::Behavior { model, .. } = &self.model.selected.plan else {
            unreachable!("session preparation selects only behavioral queries");
        };
        if !model
            .accepts_call(&call, &self.meter)
            .map_err(|error| execution_error(error.into(), &self.meter))?
        {
            return Err(invalid_arguments(action));
        }
        let selected = &self.model.selected;
        let target = decode(
            &selected.atoms,
            &selected.variables,
            destination,
            &self.meter,
        )?;
        let edge = core::Edge {
            action: call.action,
            name: action.into(),
            bindings: call.bindings,
            target,
        };
        if !self
            .execution
            .allows(source, &edge, &self.meter)
            .map_err(|error| execution_error(error, &self.meter))?
        {
            return Err(SessionError::InvalidDestination);
        }
        self.current = Some(edge.target);
        Ok(())
    }

    fn decode_call(
        &self,
        action: &str,
        arguments: &[Binding],
    ) -> Result<core::GroundedUpdate, SessionError> {
        crate::trace::decode_call_parts(&self.model.selected, action, arguments, &self.meter)
            .map_err(|mut error| {
                if error.kind == DiagnosticKind::Cutoff {
                    SessionError::Diagnostic(error)
                } else {
                    error.kind = DiagnosticKind::Input;
                    SessionError::InvalidCall(error)
                }
            })
    }

    fn raw_initial_states(&self) -> Result<Vec<core::State>, SessionError> {
        Ok(self
            .execution
            .initial_states(&self.meter)
            .map_err(|error| execution_error(error, &self.meter))?)
    }

    fn set_initial(&mut self, state: core::State) {
        self.initial = Some(state.clone());
        self.current = Some(state);
    }

    fn current(&self) -> Result<&core::State, SessionError> {
        self.current
            .as_ref()
            .ok_or(SessionError::InitialNotSelected)
    }

    fn named(&self, state: core::State) -> State {
        let selected = &self.model.selected;
        crate::report::bindings(&selected.atoms, &selected.variables, state)
    }
}

fn execution_error(error: core::ReplayError, meter: &core::Meter) -> Diagnostic {
    match error {
        core::ReplayError::Cutoff => Diagnostic::new(
            DiagnosticKind::Cutoff,
            format!("session work cutoff after {}", meter.work()),
        ),
        core::ReplayError::BadInstance => Diagnostic::new(
            DiagnosticKind::Input,
            "instance does not match the declared types or fixed bindings",
        ),
        core::ReplayError::NoInstance => crate::queries::no_instance(),
        core::ReplayError::BadInitial => Diagnostic::new(
            DiagnosticKind::Input,
            "state does not satisfy the initialization predicate",
        ),
        core::ReplayError::Evaluation(error) => crate::queries::evaluation(error, meter.work()),
        _ => crate::trace::replay_error(error, meter.work()),
    }
}

fn invalid_arguments(action: &str) -> SessionError {
    SessionError::InvalidCall(Diagnostic::new(
        DiagnosticKind::Input,
        format!("arguments do not match action {action}"),
    ))
}
