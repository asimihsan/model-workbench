//! Execute and verify finite model paths, independently of property witness endpoints.
use serde::{Deserialize, Serialize};

use crate::{Binding, Diagnostic, DiagnosticKind, Instance, State, Step};

use super::{SessionError, SessionInstance};

const PREFIX_VERSION: u32 = 1;
const MAX_PREFIX_STEPS: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionCall {
    pub action: String,
    pub arguments: Vec<Binding>,
    /// Choose one permitted destination explicitly when a call is nondeterministic.
    pub destination: Option<State>,
}

impl SessionCall {
    pub fn new(action: impl Into<String>, arguments: impl IntoIterator<Item = Binding>) -> Self {
        Self {
            action: action.into(),
            arguments: arguments.into_iter().collect(),
            destination: None,
        }
    }

    pub fn choosing(mut self, destination: State) -> Self {
        self.destination = Some(destination);
        self
    }
}

/// A complete transition and invariant evaluation in a model path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionCheckpoint {
    pub transition: Step,
    pub invariant: bool,
}

/// Portable experimental evidence. Deserializing it does not verify its claims.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionPrefix {
    pub version: u32,
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    pub initial: State,
    pub initial_invariant: bool,
    pub steps: Vec<SessionCheckpoint>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRunFailure {
    /// Zero-based index in the supplied calls.
    pub call: usize,
    pub error: SessionError,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionStartFailure {
    pub error: SessionError,
    pub work: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRun {
    pub prefix: SessionPrefix,
    pub failure: Option<SessionRunFailure>,
    /// Work spent opening, selecting and stepping this session, including a failed call.
    /// Configuration decoding is reported separately by `SessionInstance::setup_work`.
    pub work: u64,
}

impl SessionInstance<'_> {
    /// Execute from an admissible start, or discover the unique start if omitted.
    ///
    /// The returned prefix includes each transition whose invariant evaluation completed,
    /// including false evaluations. An error before the initial invariant is evaluated
    /// prevents creating a prefix. A later error retains the prefix and spent work.
    pub fn run(
        &self,
        initial: Option<&State>,
        calls: &[SessionCall],
        work_limit: u64,
    ) -> Result<SessionRun, SessionStartFailure> {
        let mut session =
            self.open_with_work(work_limit)
                .map_err(|(error, work)| SessionStartFailure {
                    error: error.into(),
                    work,
                })?;
        let (initial, initial_invariant) = (|| {
            if let Some(initial) = initial {
                session.select_initial(initial)?;
            } else {
                session.select_unique_initial()?;
            }
            Ok((session.state()?, session.evaluate()?))
        })()
        .map_err(|error| SessionStartFailure {
            error,
            work: session.work(),
        })?;
        let mut prefix = SessionPrefix {
            version: PREFIX_VERSION,
            source_sha256: self.model.source_sha256().to_owned(),
            scenario: self.model.scenario().to_owned(),
            property: self.model.property().to_owned(),
            instance: self.instance.clone(),
            initial,
            initial_invariant,
            steps: Vec::new(),
        };
        for (index, call) in calls.iter().enumerate() {
            let next = (|| {
                if index == MAX_PREFIX_STEPS {
                    return Err(prefix_limit().into());
                }
                if let Some(destination) = &call.destination {
                    session.apply_to(&call.action, &call.arguments, destination)?;
                } else {
                    session.apply(&call.action, &call.arguments)?;
                }
                let invariant = session.evaluate()?;
                Ok(SessionCheckpoint {
                    transition: Step {
                        action: call.action.clone(),
                        arguments: call.arguments.clone(),
                        destination: session.state()?,
                    },
                    invariant,
                })
            })();
            match next {
                Ok(checkpoint) => prefix.steps.push(checkpoint),
                Err(error) => {
                    return Ok(SessionRun {
                        prefix,
                        failure: Some(SessionRunFailure { call: index, error }),
                        work: session.work(),
                    });
                }
            }
        }
        Ok(SessionRun {
            prefix,
            failure: None,
            work: session.work(),
        })
    }

    /// Re-evaluate initialization, original transitions and the recorded invariant values.
    /// A matching prefix need not establish a violation or any other witness endpoint.
    pub fn verify_prefix(
        &self,
        prefix: &SessionPrefix,
        work_limit: u64,
    ) -> Result<u64, SessionError> {
        if prefix.version != PREFIX_VERSION
            || prefix.source_sha256 != self.model.source_sha256()
            || prefix.scenario != self.model.scenario()
            || prefix.property != self.model.property()
            || prefix.instance != self.instance
        {
            return Err(Diagnostic::new(
                DiagnosticKind::InvalidReplay,
                "session prefix version, source, scenario, property or instance differs",
            )
            .into());
        }
        if prefix.steps.len() > MAX_PREFIX_STEPS {
            return Err(prefix_limit().into());
        }
        let mut session = self.open(work_limit)?;
        session.select_initial(&prefix.initial)?;
        if session.evaluate()? != prefix.initial_invariant {
            return Err(invariant_mismatch(0));
        }
        for (index, checkpoint) in prefix.steps.iter().enumerate() {
            let step = &checkpoint.transition;
            session.apply_to(&step.action, &step.arguments, &step.destination)?;
            if session.evaluate()? != checkpoint.invariant {
                return Err(invariant_mismatch(index + 1));
            }
        }
        Ok(session.work())
    }
}

fn invariant_mismatch(state: usize) -> SessionError {
    Diagnostic::new(
        DiagnosticKind::InvalidReplay,
        format!("session prefix invariant differs at state {state}"),
    )
    .into()
}

fn prefix_limit() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        format!("session prefix exceeds {MAX_PREFIX_STEPS} steps"),
    )
}
