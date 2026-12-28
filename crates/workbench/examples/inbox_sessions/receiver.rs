//! In-memory receiver driven only by caller commands and fault barriers.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Request {
    First,
    Second,
}

impl Request {
    pub(crate) const ALL: [Self; 2] = [Self::First, Self::Second];

    pub(crate) fn index(self) -> usize {
        match self {
            Self::First => 0,
            Self::Second => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "request", rename_all = "snake_case")]
pub(crate) enum Command {
    Submit(Request),
    Deliver(Request),
    PersistMarker(Request),
    Crash,
    Recover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", content = "request", rename_all = "snake_case")]
pub(crate) enum Reply {
    Submitted(Request),
    Applied(Request),
    Duplicate(Request),
    EffectOnly(Request),
    MarkerStored(Request),
    Crashed,
    Recovered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Running,
    Down,
    Restarted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Observation {
    pub phase: Phase,
    pub applications: [u32; 2],
    pub markers: [bool; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Variant {
    Atomic,
    Volatile,
    SecondVolatile,
    Split,
    DuplicateEffect,
    WrongEffectIdentity,
}

pub(crate) struct Receiver {
    variant: Variant,
    submitted: [bool; 2],
    pending: Option<Request>,
    phase: Phase,
    // Effect rows and deduplication records are separate resources.
    effects: Vec<Request>,
    markers: [bool; 2],
}

impl Receiver {
    pub(crate) fn new(variant: Variant) -> Self {
        Self {
            variant,
            submitted: [false; 2],
            pending: None,
            phase: Phase::Running,
            effects: Vec::new(),
            markers: [false; 2],
        }
    }

    pub(crate) fn execute(&mut self, command: Command) -> Result<Reply, &'static str> {
        let up = self.phase != Phase::Down;
        match command {
            Command::Submit(request) if !self.submitted[request.index()] => {
                self.submitted[request.index()] = true;
                Ok(Reply::Submitted(request))
            }
            Command::Deliver(request) if up && self.submitted[request.index()] => {
                self.deliver(request)
            }
            Command::PersistMarker(request) if up && self.pending == Some(request) => {
                self.markers[request.index()] = true;
                self.pending = None;
                Ok(Reply::MarkerStored(request))
            }
            Command::Crash if self.phase == Phase::Running => {
                self.pending = None;
                if self.variant == Variant::Volatile {
                    self.markers = [false; 2];
                } else if self.variant == Variant::SecondVolatile {
                    self.markers[Request::Second.index()] = false;
                }
                self.phase = Phase::Down;
                Ok(Reply::Crashed)
            }
            Command::Recover if self.phase == Phase::Down => {
                self.phase = Phase::Restarted;
                Ok(Reply::Recovered)
            }
            _ => Err("command is not permitted by the receiver"),
        }
    }

    fn deliver(&mut self, request: Request) -> Result<Reply, &'static str> {
        if self.markers[request.index()] {
            if self.variant == Variant::DuplicateEffect {
                self.effects.push(request);
            }
            return Ok(Reply::Duplicate(request));
        }
        if self.pending.is_some() {
            return Err("a split write already occupies the barrier");
        }
        let written = if self.variant == Variant::WrongEffectIdentity {
            Request::ALL[1 - request.index()]
        } else {
            request
        };
        self.effects.push(written);
        if self.variant == Variant::Split {
            self.pending = Some(request);
            Ok(Reply::EffectOnly(request))
        } else {
            self.markers[request.index()] = true;
            Ok(Reply::Applied(request))
        }
    }

    pub(crate) fn observe(&self) -> Observation {
        let mut applications = [0; 2];
        for request in &self.effects {
            applications[request.index()] += 1;
        }
        Observation {
            phase: self.phase,
            applications,
            markers: if self.variant == Variant::Volatile {
                [false; 2]
            } else {
                self.markers
            },
        }
    }
}
