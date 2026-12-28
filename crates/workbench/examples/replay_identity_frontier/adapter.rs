//! Project caller commands, receiver replies and committed SQLite state onto model edges.
use std::error::Error;

use model_workbench::{
    Diagnostic, DiagnosticKind, FrontierCall, FrontierStatus, SessionError, SessionInstance, State,
    Value, Witness, state_field,
};
use serde::Serialize;

use super::evidence::{Durable, Recording, Sample, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Matched,
    Mismatch,
    Unresolved,
}

#[derive(Serialize)]
pub(crate) struct Assessment {
    pub outcome: Outcome,
    pub step: usize,
    pub field: Option<&'static str>,
    pub work: u64,
    pub path: Option<Witness>,
}

#[derive(Clone, Copy)]
enum ReplyShape {
    Word(&'static str),
    Event(u8, u8),
    Ack,
}

struct Candidate {
    action: &'static str,
    reply: ReplyShape,
}

struct Mapping {
    candidates: Vec<Candidate>,
    process: ProcessBoundary,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProcessBoundary {
    Same,
    Crash,
    Restart,
}

pub(crate) fn assess(
    instance: &SessionInstance<'_>,
    recording: &Recording,
    limit: u64,
) -> Result<Assessment, Box<dyn Error>> {
    let mut result = Assessment {
        outcome: Outcome::Unresolved,
        step: 0,
        field: None,
        work: 0,
        path: None,
    };
    let Some(initial) = recording.initial.as_ref() else {
        result.field = Some("durable");
        return Ok(result);
    };
    let Some(mut previous_pid) = recording.initial_pid else {
        result.field = Some("process");
        return Ok(result);
    };
    if previous_pid == 0 {
        return Err("invalid initial PID".into());
    }
    if !initial.complete()? {
        result.field = Some("durable");
        return Ok(result);
    }
    let mut frontier = match instance
        .observation_frontier(limit, 32, |state| Ok(initial.matches(state).then_some(())))
    {
        Ok(frontier) => frontier,
        Err(failure) if is_cutoff(&failure.error) => {
            result.field = Some("budget");
            result.work = failure.work;
            return Ok(result);
        }
        Err(failure) => return Err(failure.error.into()),
    };
    if matches!(frontier.status(), FrontierStatus::Mismatch { .. }) {
        result.outcome = Outcome::Mismatch;
        result.field = Some("initial");
        result.work = frontier.work();
        return Ok(result);
    }
    for (index, sample) in recording.steps.iter().enumerate() {
        result.step = index + 1;
        match prepare_sample(sample, previous_pid)? {
            Prepared::Missing(field) => {
                result.field = Some(field);
                result.work = frontier.work();
                return Ok(result);
            }
            Prepared::ConflictingProcess => {
                result.outcome = Outcome::Mismatch;
                result.field = Some("process");
                result.work = frontier.work();
                return Ok(result);
            }
            Prepared::Ready {
                mapping,
                durable,
                reply,
                pid,
            } => {
                previous_pid = pid;
                let calls = mapping
                    .candidates
                    .iter()
                    .map(|candidate| FrontierCall::named(candidate.action, []))
                    .collect::<Vec<_>>();
                let mut examined = false;
                let mut matches_reply = false;
                let mut matches_durable = false;
                let outcome = frontier.advance(&calls, |_, call, state, _| {
                    let FrontierCall::Named { action, .. } = call else {
                        unreachable!("named Replay Identity adapter")
                    };
                    let candidate = mapping
                        .candidates
                        .iter()
                        .find(|candidate| candidate.action == action)
                        .ok_or_else(|| Diagnostic {
                            kind: DiagnosticKind::Unsupported,
                            message: "unmapped Replay Identity action".into(),
                            span: None,
                        })?;
                    examined = true;
                    let durable = durable.matches(state);
                    let reply = candidate.reply.matches(reply, state);
                    matches_reply |= reply;
                    matches_durable |= durable;
                    Ok((durable && reply).then_some(()))
                })?;
                result.work = frontier.work();
                match outcome {
                    FrontierStatus::Compatible { .. } => {}
                    FrontierStatus::Mismatch { .. } => {
                        result.outcome = Outcome::Mismatch;
                        result.field = Some(match (examined, matches_durable, matches_reply) {
                            (false, _, _) => "command",
                            (true, false, false) => "durable_and_reply",
                            (true, false, true) => "durable",
                            (true, true, false) => "reply",
                            (true, true, true) => "joint_observation",
                        });
                        return Ok(result);
                    }
                    FrontierStatus::Unresolved { .. } => {
                        result.field = Some("budget");
                        return Ok(result);
                    }
                }
            }
        }
    }
    result.work = frontier.work();
    if recording.interruption.is_some() || recording.end.is_none() {
        result.step += 1;
        result.field = Some("end");
        return Ok(result);
    }
    let received_end = recording
        .end
        .as_deref()
        .is_some_and(|reply| word(reply, "end"));
    if !received_end {
        result.step += 1;
        result.outcome = Outcome::Mismatch;
        result.field = Some("end");
        return Ok(result);
    }
    // The terminal transport probe filters possible endpoints without adding
    // a modeled delivery to the retained execution.
    let terminal = frontier.advance(&[FrontierCall::Stutter], |_, _, state, _| {
        Ok(normal_end(state).then_some(()))
    })?;
    result.work = frontier.work();
    match terminal {
        FrontierStatus::Compatible { .. } => {
            let mut path = frontier
                .example_path()
                .ok_or("compatible terminal path is missing")?;
            path.steps.pop();
            match instance.verify_compatible_path(&path, limit) {
                Ok(_) => {
                    result.outcome = Outcome::Matched;
                    result.path = Some(Witness {
                        initial: path.initial,
                        steps: path.steps,
                    });
                }
                Err(error) if is_cutoff(&error) => result.field = Some("path_verification_budget"),
                Err(error) => return Err(error.into()),
            }
        }
        FrontierStatus::Mismatch { step } => {
            result.step = step;
            result.outcome = Outcome::Mismatch;
            result.field = Some("end");
        }
        FrontierStatus::Unresolved { step } => {
            result.step = step;
            result.field = Some("budget");
        }
    }
    Ok(result)
}

enum Prepared<'a> {
    Missing(&'static str),
    ConflictingProcess,
    Ready {
        mapping: Mapping,
        durable: &'a Durable,
        reply: &'a [Token],
        pid: u32,
    },
}

fn prepare_sample(sample: &Sample, previous_pid: u32) -> Result<Prepared<'_>, Box<dyn Error>> {
    let Some(pid) = sample.pid else {
        return Ok(Prepared::Missing("process"));
    };
    if pid == 0 {
        return Err("invalid recorded PID".into());
    }
    let Some(durable) = sample.durable.as_ref() else {
        return Ok(Prepared::Missing("durable"));
    };
    if !durable.complete()? {
        return Ok(Prepared::Missing("durable"));
    }
    let Some(reply) = sample.reply.as_deref() else {
        return Ok(Prepared::Missing("reply"));
    };
    let mapping = Mapping::from_input(&sample.command)?;
    if reply.is_empty()
        || (matches!(reply, [Token::Word(tag), ..] if tag == "event") && reply.len() < 3)
        || (matches!(reply, [Token::Word(tag), ..] if tag == "ack") && reply.len() < 2)
    {
        return Ok(Prepared::Missing("reply"));
    }
    let restarted = mapping.process == ProcessBoundary::Restart;
    let expected_exit = (mapping.process == ProcessBoundary::Crash).then_some(-9);
    if (pid != previous_pid) != restarted || sample.exitcode != expected_exit {
        return Ok(Prepared::ConflictingProcess);
    }
    Ok(Prepared::Ready {
        mapping,
        durable,
        reply,
        pid,
    })
}

impl Mapping {
    fn from_input(command: &[Token]) -> Result<Self, &'static str> {
        use ProcessBoundary::{Crash, Restart, Same};
        use ReplyShape::{Ack, Event, Word};
        use Token::{Number, Word as Name};
        let single = |action, reply, process| Self {
            candidates: vec![Candidate { action, reply }],
            process,
        };
        match command {
            [Name(name)] => Ok(match name.as_str() {
                "next" => Self {
                    process: Same,
                    candidates: [
                        ("sendOriginalSecond", Event(0, 2)),
                        ("replayFirst", Event(1, 1)),
                        ("replaySecond", Event(1, 2)),
                    ]
                    .map(|(action, reply)| Candidate { action, reply })
                    .into(),
                },
                "request_reset" => single("requestReset", Word("reset_requested"), Same),
                "accept_reset" => single("acceptReset", Word("reset_persisted"), Same),
                "crash" => single("crash", Word("sigkill"), Crash),
                "restart" => single("restart", Word("new_process"), Restart),
                "connect" => single("reconnect", Word("connected"), Same),
                _ => return Err("unsupported Replay Identity command"),
            }),
            [Name(name), Number(generation), Number(position)] if name == "confirm" => {
                let action = match (generation, position) {
                    (0, 2) => "receiveOriginalAck",
                    (1, 1) => "confirmFirst",
                    (1, 2) => "confirmSecond",
                    _ => return Err("confirmation is outside the modeled input mapping"),
                };
                Ok(single(action, Ack, Same))
            }
            _ => Err("invalid Replay Identity command"),
        }
    }
}

impl ReplyShape {
    fn matches(self, reply: &[Token], destination: &State) -> bool {
        match self {
            Self::Word(expected) => word(reply, expected),
            Self::Event(generation, position) => {
                let generation_name = ["Original", "Renewed"][usize::from(generation)];
                let position_name = ["Empty", "First", "Second"][usize::from(position)];
                matches!(reply, [Token::Word(tag), Token::Number(g), Token::Number(p)]
                    if tag == "event" && (*g, *p) == (generation, position))
                    && atom_matches(destination, "generation", "Generation", generation_name)
                    && atom_matches(destination, "sent", "Position", position_name)
            }
            Self::Ack => match reply {
                [Token::Word(tag), Token::Word(disposition)] if tag == "ack" => {
                    let rejected = atom_matches(destination, "lastAck", "Ack", "Rejected");
                    let accepted = ["AcceptedFresh", "AcceptedStale"]
                        .into_iter()
                        .any(|ack| atom_matches(destination, "lastAck", "Ack", ack));
                    (rejected && disposition == "rejected")
                        || (accepted && disposition == "accepted")
                }
                _ => false,
            },
        }
    }
}

impl Durable {
    fn complete(&self) -> Result<bool, Box<dyn Error>> {
        let values = [
            (self.generation.as_deref(), &["Original", "Renewed"][..]),
            (self.cursor.as_deref(), &["Empty", "First", "Second"][..]),
            (
                self.reset.as_deref(),
                &["Unrequested", "Requested", "Accepted"][..],
            ),
        ];
        if values
            .iter()
            .any(|(value, allowed)| value.is_some_and(|value| !allowed.contains(&value)))
        {
            return Err("durable observation outside the Replay Identity domains".into());
        }
        Ok(values.iter().all(|(value, _)| value.is_some()))
    }

    fn matches(&self, state: &State) -> bool {
        [
            ("generation", "Generation", self.generation.as_deref()),
            ("cursor", "Position", self.cursor.as_deref()),
            ("reset", "Reset", self.reset.as_deref()),
        ]
        .into_iter()
        .all(|(field, sort, name)| name.is_some_and(|name| atom_matches(state, field, sort, name)))
    }
}

fn word(reply: &[Token], expected: &str) -> bool {
    matches!(reply, [Token::Word(value)] if value == expected)
}

fn atom_matches(state: &State, field: &str, sort: &str, name: &str) -> bool {
    matches!(state_field(state, field), Some(Value::Atom(atom)) if atom.sort == sort && atom.name == name)
}

fn normal_end(state: &State) -> bool {
    atom_matches(state, "process", "Process", "Connected")
        && atom_matches(state, "generation", "Generation", "Renewed")
        && atom_matches(state, "reset", "Reset", "Accepted")
        && atom_matches(state, "cursor", "Position", "Second")
        && atom_matches(state, "sent", "Position", "Second")
}

fn is_cutoff(error: &SessionError) -> bool {
    matches!(error, SessionError::Diagnostic(error) if error.kind == DiagnosticKind::Cutoff)
}
