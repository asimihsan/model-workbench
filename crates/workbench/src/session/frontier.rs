//! Bounded compatibility checking across partially observed model executions.
mod segment;
pub use segment::{OperationObservation, OperationPhase};

use std::rc::Rc;

use model_workbench_core as core;

use crate::{Binding, Diagnostic, DiagnosticKind, Instance, STUTTER_ACTION, State, Step};

use super::{
    ModelSession, SessionError, SessionInstance, SessionStartFailure, execution_error,
    invalid_arguments,
};

const MAX_WIDTH: usize = 4096;
const MAX_STEPS: usize = 256;
const MAX_CALLS: usize = 64;
const MAX_EVIDENCE_NODES: usize = 16_384;

/// An adapter maps each external command to explicit modeled alternatives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontierCall {
    Named {
        action: String,
        arguments: Vec<Binding>,
    },
    /// Admit an unchanged application state only when the adapter requests it.
    Stutter,
}

impl FrontierCall {
    pub fn named(action: impl Into<String>, arguments: impl IntoIterator<Item = Binding>) -> Self {
        Self::Named {
            action: action.into(),
            arguments: arguments.into_iter().collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontierStatus {
    Compatible { step: usize, paths: usize },
    Mismatch { step: usize },
    Unresolved { step: usize },
}

/// Outcome of planning one mapped command without an implementation observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandPlan {
    Advanced,
    Disabled,
    Cutoff,
}

/// A checked frontier. Distinct histories remain distinct even at equal model states.
pub struct ObservationFrontier<'a, H> {
    session: ModelSession<'a>,
    compatible: Vec<Track<H>>,
    width: usize,
    evidence_nodes: usize,
    step: usize,
}

/// Path evidence from a completed observation frontier, without a property endpoint claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompatiblePath {
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    pub initial: State,
    pub steps: Vec<Step>,
}

struct Track<H> {
    current: core::State,
    evidence: Rc<Path>,
    history: H,
}

struct Path {
    depth: usize,
    command_end: bool,
    state: State,
    incoming: Option<(CallName, Rc<Path>)>,
}

struct CallName {
    action: String,
    arguments: Vec<Binding>,
}

impl SessionInstance<'_> {
    /// Examine every initial valuation. Return no frontier on cutoff or adapter error.
    /// The adapter returns initial history for each valuation that fits the observation.
    pub fn observation_frontier<H>(
        &self,
        work_limit: u64,
        width: usize,
        mut initial: impl FnMut(&State) -> Result<Option<H>, Diagnostic>,
    ) -> Result<ObservationFrontier<'_, H>, SessionStartFailure> {
        if !(1..=MAX_WIDTH).contains(&width) {
            return Err(SessionStartFailure {
                error: Diagnostic::new(
                    DiagnosticKind::Input,
                    format!("frontier width must be 1 to {MAX_WIDTH}"),
                )
                .into(),
                work: 0,
            });
        }
        let session =
            self.open_with_work(work_limit)
                .map_err(|(error, work)| SessionStartFailure {
                    error: error.into(),
                    work,
                })?;
        let compatible = (|| {
            let mut compatible = Vec::new();
            let mut had_initial = false;
            session
                .execution
                .scan_initial(&session.meter, |current| {
                    had_initial = true;
                    crate::bindings::charge_decode(&session.meter)?;
                    let state = session.named(current.clone());
                    if let Some(history) = initial(&state)? {
                        if compatible.len() == width {
                            return Err(cutoff("initial observation exceeds the frontier width"));
                        }
                        compatible.push(Track {
                            current,
                            history,
                            evidence: Rc::new(Path {
                                depth: 0,
                                command_end: false,
                                state,
                                incoming: None,
                            }),
                        });
                    }
                    Ok(())
                })
                .map_err(|error| scan_error(error, None, &session.meter))?;
            if !had_initial {
                return Err(
                    Diagnostic::new(DiagnosticKind::NoInitialState, "no initial state").into(),
                );
            }
            Ok(compatible)
        })()
        .map_err(|error| SessionStartFailure {
            error,
            work: session.work(),
        })?;
        Ok(ObservationFrontier {
            evidence_nodes: compatible.len(),
            session,
            compatible,
            width,
            step: 0,
        })
    }
}

impl SessionInstance<'_> {
    /// Validate path membership through original predicates, including explicit stutter.
    /// This does not repeat the adapter's observations or assert an invariant endpoint.
    pub fn verify_compatible_path(
        &self,
        path: &CompatiblePath,
        work_limit: u64,
    ) -> Result<u64, SessionError> {
        if path.source_sha256 != self.model.source_sha256()
            || path.scenario != self.model.scenario()
            || path.property != self.model.property()
            || &path.instance != self.configuration()
        {
            return Err(Diagnostic::new(
                DiagnosticKind::InvalidReplay,
                "compatible path model selection differs",
            )
            .into());
        }
        if path.steps.len() > MAX_STEPS {
            return Err(cutoff("compatible path exceeds the step limit"));
        }
        let mut session = self.open(work_limit)?;
        session.select_initial(&path.initial)?;
        for step in &path.steps {
            if step.action == STUTTER_ACTION {
                crate::bindings::charge_decode(&session.meter)?;
                if !step.arguments.is_empty() || session.state()? != step.destination {
                    return Err(Diagnostic::new(
                        DiagnosticKind::InvalidReplay,
                        "an explicit stutter must preserve the state and have no arguments",
                    )
                    .into());
                }
            } else {
                session.apply_to(&step.action, &step.arguments, &step.destination)?;
            }
        }
        Ok(session.work())
    }
}

impl<H> ObservationFrontier<'_, H> {
    pub fn work(&self) -> u64 {
        self.session.work()
    }

    pub fn status(&self) -> FrontierStatus {
        if self.compatible.is_empty() {
            FrontierStatus::Mismatch { step: self.step }
        } else {
            FrontierStatus::Compatible {
                step: self.step,
                paths: self.compatible.len(),
            }
        }
    }

    pub fn histories(&self) -> impl Iterator<Item = (&State, &H)> {
        self.compatible
            .iter()
            .map(|track| (&track.evidence.state, &track.history))
    }

    /// Return one path consistent with all completed observations.
    /// Its endpoint need not establish the selected model invariant.
    pub fn example_path(&self) -> Option<CompatiblePath> {
        self.example_operation_path().map(|(path, _)| path)
    }

    /// One example and the cumulative modeled-step index of each observed
    /// command boundary. The indices retain internal calls in the same path.
    pub fn example_operation_path(&self) -> Option<(CompatiblePath, Vec<usize>)> {
        let mut path = self.compatible.first()?.evidence.as_ref();
        let mut steps = Vec::with_capacity(path.depth);
        let mut ends = Vec::with_capacity(self.step);
        while let Some((call, parent)) = &path.incoming {
            if path.command_end {
                ends.push(path.depth);
            }
            steps.push(Step {
                action: call.action.clone(),
                arguments: call.arguments.clone(),
                destination: path.state.clone(),
            });
            path = parent;
        }
        steps.reverse();
        ends.reverse();
        let model = self.session.model;
        Some((
            CompatiblePath {
                source_sha256: model.source_sha256().to_owned(),
                scenario: model.scenario().to_owned(),
                property: model.property().to_owned(),
                instance: self.session.instance().clone(),
                initial: path.state.clone(),
                steps,
            },
            ends,
        ))
    }

    fn step_limit_reached(&self) -> bool {
        self.step == MAX_STEPS
            || self
                .compatible
                .iter()
                .any(|path| path.evidence.depth == MAX_STEPS)
    }

    /// Check a caller command before executing it against an implementation.
    ///
    /// Every compatible history must admit at least one of the mapped calls.
    /// The check charges the shared work meter and leaves the path unchanged.
    /// A cutoff or an evaluation error prevents the caller from dispatching.
    pub fn command_enabled(&self, calls: &[FrontierCall]) -> Result<bool, SessionError> {
        if self.compatible.is_empty() {
            return Ok(false);
        }
        if self.step_limit_reached() {
            return Err(cutoff("command preflight exceeds the step limit"));
        }
        validate_call_inventory(calls)?;
        let decoded_calls = self.decode_calls(calls)?;
        let mut enabled = true;
        for track in &self.compatible {
            let mut has_destination = false;
            for (call, decoded) in calls.iter().zip(&decoded_calls) {
                crate::bindings::charge_decode(&self.session.meter)?;
                if let Some(decoded) = decoded {
                    self.session
                        .execution
                        .scan_grounded::<SessionError>(
                            &track.current,
                            decoded,
                            &self.session.meter,
                            |_| {
                                has_destination = true;
                                Ok(())
                            },
                        )
                        .map_err(|error| scan_error(error, Some(call), &self.session.meter))?;
                } else {
                    has_destination = true;
                }
            }
            enabled &= has_destination;
        }
        Ok(enabled)
    }

    /// Match one observation against successors of the current compatible paths.
    ///
    /// The observer receives source, mapped call, destination, and prior history.
    /// Return updated history only for a compatible candidate. Keep this callback
    /// free of external side effects: later candidates may still cause a cutoff.
    /// Each invocation charges a work unit. Adapter execution costs are external.
    /// Missing fields can be unconstrained or rejected by the adapter. They are
    /// never filled in by the frontier. A cutoff preserves the old frontier.
    pub fn advance(
        &mut self,
        calls: &[FrontierCall],
        mut observe: impl FnMut(&State, &FrontierCall, &State, &H) -> Result<Option<H>, Diagnostic>,
    ) -> Result<FrontierStatus, SessionError> {
        if self.compatible.is_empty() {
            return Ok(self.status());
        }
        validate_call_inventory(calls)?;
        let next_step = self.step + 1;
        if self.step_limit_reached() {
            return Ok(FrontierStatus::Unresolved { step: next_step });
        }
        match self.next_paths(calls, &mut observe) {
            Ok(next) => {
                self.evidence_nodes += next.len();
                self.compatible = next;
                self.step = next_step;
                Ok(self.status())
            }
            Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff => {
                Ok(FrontierStatus::Unresolved { step: next_step })
            }
            Err(error) => Err(error),
        }
    }

    fn decode_calls(
        &self,
        calls: &[FrontierCall],
    ) -> Result<Vec<Option<core::GroundedUpdate>>, SessionError> {
        let decoded = calls
            .iter()
            .map(|call| match call {
                FrontierCall::Named { action, arguments } => {
                    self.session.decode_call(action, arguments).map(Some)
                }
                FrontierCall::Stutter => Ok(None),
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (index, call) in decoded.iter().enumerate() {
            if decoded[..index].contains(call) {
                return Err(Diagnostic::new(
                    DiagnosticKind::Input,
                    "duplicate observation call alternative",
                )
                .into());
            }
        }
        Ok(decoded)
    }

    fn next_paths(
        &self,
        calls: &[FrontierCall],
        mut observe: impl FnMut(&State, &FrontierCall, &State, &H) -> Result<Option<H>, Diagnostic>,
    ) -> Result<Vec<Track<H>>, SessionError> {
        let decoded = self.decode_calls(calls)?;
        let mut next = Vec::new();
        for track in &self.compatible {
            for (call, decoded) in calls.iter().zip(&decoded) {
                let collect = |current: core::State| {
                    crate::bindings::charge_decode(&self.session.meter)?;
                    let state = self.session.named(current.clone());
                    let Some(history) =
                        observe(&track.evidence.state, call, &state, &track.history)?
                    else {
                        return Ok(());
                    };
                    if next.len() == self.width {
                        return Err(cutoff("observation exceeds the frontier width"));
                    }
                    if self.evidence_nodes + next.len() == MAX_EVIDENCE_NODES {
                        return Err(cutoff("observation exceeds the predecessor limit"));
                    }
                    let depth = track.evidence.depth + 1;
                    if depth > MAX_STEPS {
                        return Err(cutoff("observation exceeds the modeled step limit"));
                    }
                    next.push(Track {
                        current,
                        history,
                        evidence: Rc::new(Path {
                            depth,
                            command_end: true,
                            state,
                            incoming: Some((call.evidence(), Rc::clone(&track.evidence))),
                        }),
                    });
                    Ok(())
                };
                self.scan_call(&track.current, call, decoded.as_ref(), collect)?;
            }
        }
        Ok(next)
    }

    fn scan_call(
        &self,
        current: &core::State,
        call: &FrontierCall,
        decoded: Option<&core::GroundedUpdate>,
        mut collect: impl FnMut(core::State) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        if let Some(decoded) = decoded {
            self.session
                .execution
                .scan_grounded(current, decoded, &self.session.meter, collect)
                .map_err(|error| scan_error(error, Some(call), &self.session.meter))
        } else {
            collect(current.clone())
        }
    }
}

impl ObservationFrontier<'_, ()> {
    /// Require the command to be enabled on every current history, then
    /// advance through all its modeled outcomes without filtering on a reply.
    /// A disabled command or cutoff leaves the frontier at its previous step.
    /// Replay or live conformance should use actual observations with advance.
    pub fn plan_command(&mut self, calls: &[FrontierCall]) -> Result<CommandPlan, SessionError> {
        match self.command_enabled(calls) {
            Ok(true) => {}
            Ok(false) => return Ok(CommandPlan::Disabled),
            Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff => {
                return Ok(CommandPlan::Cutoff);
            }
            Err(error) => return Err(error),
        }
        match self.advance(calls, |_, _, _, _| Ok(Some(())))? {
            FrontierStatus::Compatible { .. } => Ok(CommandPlan::Advanced),
            FrontierStatus::Unresolved { .. } => Ok(CommandPlan::Cutoff),
            FrontierStatus::Mismatch { .. } => Err(Diagnostic::new(
                DiagnosticKind::Evaluation,
                "an enabled planned command produced no modeled outcome",
            )
            .into()),
        }
    }
}

impl FrontierCall {
    fn evidence(&self) -> CallName {
        match self {
            Self::Named { action, arguments } => CallName {
                action: action.clone(),
                arguments: arguments.clone(),
            },
            Self::Stutter => CallName {
                action: STUTTER_ACTION.into(),
                arguments: Vec::new(),
            },
        }
    }
}

fn validate_call_inventory(calls: &[FrontierCall]) -> Result<(), SessionError> {
    if calls.is_empty() || calls.len() > MAX_CALLS {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("observation needs 1 to {MAX_CALLS} call alternatives"),
        )
        .into());
    }
    Ok(())
}

fn cutoff(message: &str) -> SessionError {
    Diagnostic::new(DiagnosticKind::Cutoff, message).into()
}

fn scan_error(
    error: core::ObservationScanError<SessionError>,
    call: Option<&FrontierCall>,
    meter: &core::Meter,
) -> SessionError {
    match error {
        core::ObservationScanError::Observer(error) => error,
        core::ObservationScanError::Model(core::GroundedStepError::Evaluation(error)) => {
            execution_error(error, meter).into()
        }
        core::ObservationScanError::Model(core::GroundedStepError::InvalidCall) => match call {
            Some(FrontierCall::Named { action, .. }) => invalid_arguments(action),
            _ => unreachable!("only named calls can have invalid arguments"),
        },
    }
}
