//! Deterministic adapter from external receiver observations to a selected model session.
use std::error::Error;

use model_workbench::{
    Binding, DiagnosticKind, Instance, ModelSession, SessionError, SessionInstance, State, Value,
    state_field,
};
use serde::{Deserialize, Serialize};

use super::receiver::{Command, Observation, Phase, Receiver, Reply, Request, Variant};

#[path = "matcher/frontier.rs"]
mod frontier;
pub(crate) use frontier::{
    replay_choice_regression, run_exhaustive_controls, run_generated_controls,
    run_guidance_controls, run_live_retry_controls, run_minimization_control, verify_with_frontier,
};

const VERSION: u32 = 1;
const MAX_COMMANDS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Policy {
    Safe,
    Split,
}

impl Policy {
    pub(crate) fn scenario(self) -> &'static str {
        match self {
            Self::Safe => "Safe",
            Self::Split => "Split",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Projection {
    EffectsAndReplies,
    DurableMarkers,
    WithoutFirstApplicationCount,
    SwappedApplicationIdentities,
}

impl Projection {
    fn application_counts(self, observed: Observation) -> [Option<u32>; 2] {
        let [first, second] = observed.applications.map(|count| count.min(2));
        match self {
            Self::WithoutFirstApplicationCount => [None, Some(second)],
            Self::SwappedApplicationIdentities => [Some(second), Some(first)],
            Self::EffectsAndReplies | Self::DurableMarkers => [Some(first), Some(second)],
        }
    }

    fn checks_markers(self) -> bool {
        self != Self::EffectsAndReplies
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Identity {
    pub source_sha256: String,
    pub policy: Policy,
    pub instance: Instance,
    pub property: String,
    pub projection: Projection,
}

impl Identity {
    fn for_session(
        instance: &SessionInstance<'_>,
        projection: Projection,
    ) -> Result<Self, &'static str> {
        let model = instance.model();
        let policy = match model.scenario() {
            "Safe" => Policy::Safe,
            "Split" => Policy::Split,
            _ => return Err("unsupported Durable Inbox policy"),
        };
        if model.property() != super::PROPERTY {
            return Err("unsupported Durable Inbox invariant");
        }
        Ok(Self {
            source_sha256: model.source_sha256().into(),
            policy,
            instance: instance.configuration().clone(),
            property: model.property().into(),
            projection,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Checkpoint {
    pub command: Command,
    pub reply: Reply,
    pub observed: Observation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Recording {
    version: u32,
    pub identity: Identity,
    pub receiver: Variant,
    pub initial: Observation,
    pub steps: Vec<Checkpoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Field {
    Phase,
    Applications,
    Markers,
    Reply,
    Command,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum Assessment {
    Matched,
    Mismatch {
        /// Zero denotes the initial observation.
        step: usize,
        command: Option<Command>,
        field: Field,
        expected: Option<Observation>,
        observed: Observation,
        compared_applications: [Option<u32>; 2],
        expected_reply: Option<Reply>,
        observed_reply: Option<Reply>,
    },
    Unresolved {
        step: usize,
    },
}

struct Matcher<'a> {
    session: ModelSession<'a>,
    policy: Policy,
    projection: Projection,
}

impl<'a> Matcher<'a> {
    fn start(
        instance: &'a SessionInstance<'_>,
        policy: Policy,
        projection: Projection,
        limit: u64,
    ) -> Result<Self, SessionError> {
        let mut session = instance.open(limit)?;
        session.select_unique_initial()?;
        Ok(Self {
            session,
            policy,
            projection,
        })
    }

    fn initial(&self, observed: Observation) -> Result<Option<Assessment>, Box<dyn Error>> {
        self.compare(0, None, observed, None)
    }

    fn observe(
        &mut self,
        step: usize,
        checkpoint: Checkpoint,
    ) -> Result<Option<Assessment>, Box<dyn Error>> {
        let current = observe_model(&self.session.state()?)?;
        let (name, request, reply) = match checkpoint.command {
            Command::Submit(r) => ("submit", Some(r), Reply::Submitted(r)),
            Command::Deliver(r) if current.markers[r.index()] => {
                ("duplicate", Some(r), Reply::Duplicate(r))
            }
            Command::Deliver(r) if self.policy == Policy::Split => {
                ("apply", Some(r), Reply::EffectOnly(r))
            }
            Command::Deliver(r) => ("commit", Some(r), Reply::Applied(r)),
            Command::PersistMarker(r) => ("recordMarker", Some(r), Reply::MarkerStored(r)),
            Command::Crash => ("crash", None, Reply::Crashed),
            Command::Recover => ("recover", None, Reply::Recovered),
        };
        let argument = request.map(|r| Binding::new("r", request_value(r)));
        match self.session.apply(name, argument.as_slice()) {
            Ok(()) => self.compare(step, Some(checkpoint), checkpoint.observed, Some(reply)),
            Err(SessionError::Disabled) => Ok(Some(Assessment::Mismatch {
                step,
                command: Some(checkpoint.command),
                field: Field::Command,
                expected: None,
                observed: checkpoint.observed,
                compared_applications: [None; 2],
                expected_reply: None,
                observed_reply: Some(checkpoint.reply),
            })),
            Err(error) if is_cutoff(&error) => Ok(Some(Assessment::Unresolved { step })),
            Err(error) => Err(error.into()),
        }
    }

    fn compare(
        &self,
        step: usize,
        checkpoint: Option<Checkpoint>,
        observed: Observation,
        expected_reply: Option<Reply>,
    ) -> Result<Option<Assessment>, Box<dyn Error>> {
        let expected = observe_model(&self.session.state()?)?;
        let observed_reply = checkpoint.map(|row| row.reply);
        let compared_applications = self.projection.application_counts(observed);
        let Some(field) = difference(
            self.projection,
            expected,
            observed,
            expected_reply,
            observed_reply,
        ) else {
            return Ok(None);
        };
        Ok(Some(Assessment::Mismatch {
            step,
            command: checkpoint.map(|row| row.command),
            field,
            expected: Some(expected),
            observed,
            compared_applications,
            expected_reply,
            observed_reply,
        }))
    }
}

pub(crate) fn execute(
    instance: &SessionInstance<'_>,
    projection: Projection,
    variant: Variant,
    commands: &[Command],
    limit: u64,
) -> Result<(Recording, Assessment), Box<dyn Error>> {
    if commands.len() > MAX_COMMANDS {
        return Err("caller schedule exceeds the experiment limit".into());
    }
    let identity = Identity::for_session(instance, projection)?;
    let mut receiver = Receiver::new(variant);
    let initial = receiver.observe();
    let mut matcher = match Matcher::start(instance, identity.policy, identity.projection, limit) {
        Ok(matcher) => Some(matcher),
        Err(error) if is_cutoff(&error) => None,
        Err(error) => return Err(error.into()),
    };
    let mut assessment = match &matcher {
        Some(matcher) => matcher.initial(initial)?,
        None => Some(Assessment::Unresolved { step: 0 }),
    };
    let mut steps = Vec::new();
    for (index, &command) in commands.iter().enumerate() {
        let reply = receiver.execute(command)?;
        let checkpoint = Checkpoint {
            command,
            reply,
            observed: receiver.observe(),
        };
        steps.push(checkpoint);
        if assessment.is_none()
            && let Some(matcher) = &mut matcher
        {
            assessment = matcher.observe(index + 1, checkpoint)?;
        }
    }
    Ok((
        Recording {
            version: VERSION,
            identity,
            receiver: variant,
            initial,
            steps,
        },
        assessment.unwrap_or(Assessment::Matched),
    ))
}

pub(crate) fn recheck(
    instance: &SessionInstance<'_>,
    projection: Projection,
    recording: &Recording,
    commands: &[Command],
    limit: u64,
) -> Result<Assessment, Box<dyn Error>> {
    let identity = validate_recording(instance, projection, recording, commands)?;
    let mut matcher = match Matcher::start(instance, identity.policy, identity.projection, limit) {
        Ok(matcher) => matcher,
        Err(error) if is_cutoff(&error) => return Ok(Assessment::Unresolved { step: 0 }),
        Err(error) => return Err(error.into()),
    };
    if let Some(assessment) = matcher.initial(recording.initial)? {
        return Ok(assessment);
    }
    for (index, &checkpoint) in recording.steps.iter().enumerate() {
        if let Some(assessment) = matcher.observe(index + 1, checkpoint)? {
            return Ok(assessment);
        }
    }
    if recording.steps.len() < commands.len() {
        return Ok(Assessment::Unresolved {
            step: recording.steps.len() + 1,
        });
    }
    Ok(Assessment::Matched)
}

fn validate_recording(
    instance: &SessionInstance<'_>,
    projection: Projection,
    recording: &Recording,
    commands: &[Command],
) -> Result<Identity, Box<dyn Error>> {
    let identity = Identity::for_session(instance, projection)?;
    if recording.version != VERSION
        || recording.identity != identity
        || commands.len() > MAX_COMMANDS
        || recording.steps.len() > commands.len()
    {
        return Err("recording version, model selection, mapping or size differs".into());
    }
    if let Some(index) = recording
        .steps
        .iter()
        .zip(commands)
        .position(|(checkpoint, command)| checkpoint.command != *command)
    {
        return Err(format!(
            "recorded command differs from caller input at step {}",
            index + 1
        )
        .into());
    }
    Ok(identity)
}

fn is_cutoff(error: &SessionError) -> bool {
    matches!(error, SessionError::Diagnostic(error) if error.kind == DiagnosticKind::Cutoff)
}

fn request_value(request: Request) -> Value {
    Value::atom(
        "Request",
        match request {
            Request::First => "First",
            Request::Second => "Second",
        },
    )
}

fn observe_model(state: &State) -> Result<Observation, Box<dyn Error>> {
    let phase = match state_field(state, "phase") {
        Some(Value::Atom(atom)) if atom.sort == "Phase" => match atom.name.as_str() {
            "Running" => Phase::Running,
            "Down" => Phase::Down,
            "Restarted" => Phase::Restarted,
            _ => return Err("unknown model phase".into()),
        },
        _ => return Err("missing model phase".into()),
    };
    let Some(Value::Set(inbox)) = state_field(state, "inbox") else {
        return Err("missing modeled marker set".into());
    };
    let counts = state_field(state, "applications").ok_or("missing model application counts")?;
    let mut markers = [false; 2];
    let mut applications = [0; 2];
    for request in Request::ALL {
        let key = request_value(request);
        markers[request.index()] = inbox.contains(&key);
        applications[request.index()] = match counts.map_entry(&key) {
            Some(Value::Atom(atom)) if atom.sort == "Count" => match atom.name.as_str() {
                "Never" => 0,
                "Once" => 1,
                "Repeated" => 2,
                _ => return Err("unknown model count".into()),
            },
            _ => return Err("missing modeled count".into()),
        };
    }
    Ok(Observation {
        phase,
        applications,
        markers,
    })
}

fn difference(
    projection: Projection,
    expected: Observation,
    observed: Observation,
    expected_reply: Option<Reply>,
    observed_reply: Option<Reply>,
) -> Option<Field> {
    if expected.phase != observed.phase {
        Some(Field::Phase)
    } else if projection
        .application_counts(observed)
        .into_iter()
        .zip(expected.applications)
        .any(|(observed, expected)| observed.is_some_and(|count| count != expected))
    {
        Some(Field::Applications)
    } else if projection.checks_markers() && expected.markers != observed.markers {
        Some(Field::Markers)
    } else if expected_reply != observed_reply {
        Some(Field::Reply)
    } else {
        None
    }
}
