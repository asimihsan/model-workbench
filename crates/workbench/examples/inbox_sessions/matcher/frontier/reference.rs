//! Test-only, handwritten state machine for the Safe Inbox command alphabet.
use super::ALPHABET;
use crate::receiver::{Command, Phase, Receiver, Reply, Variant};

#[derive(Clone, Copy)]
pub(super) struct ReferenceInbox {
    phase: Phase,
    submitted: [bool; 2],
    applications: [u32; 2],
}

impl ReferenceInbox {
    pub(super) fn new() -> Self {
        Self {
            phase: Phase::Running,
            submitted: [false; 2],
            applications: [0; 2],
        }
    }

    pub(super) fn transition(mut self, command: Command) -> Option<(Self, Reply)> {
        let reply = match command {
            Command::Submit(request) if !self.submitted[request.index()] => {
                self.submitted[request.index()] = true;
                Reply::Submitted(request)
            }
            Command::Deliver(request)
                if self.phase != Phase::Down && self.submitted[request.index()] =>
            {
                if self.applications[request.index()] == 0 {
                    self.applications[request.index()] = 1;
                    Reply::Applied(request)
                } else {
                    Reply::Duplicate(request)
                }
            }
            Command::Crash if self.phase == Phase::Running => {
                self.phase = Phase::Down;
                Reply::Crashed
            }
            Command::Recover if self.phase == Phase::Down => {
                self.phase = Phase::Restarted;
                Reply::Recovered
            }
            _ => return None,
        };
        Some((self, reply))
    }
}

/// Use the reference state, without executing the receiver, to pick the next
/// legal command. Each later rank is interpreted in the updated reference.
pub(super) fn commands_for_choices(choices: &[u8]) -> Vec<Command> {
    let mut state = ReferenceInbox::new();
    choices
        .iter()
        .map(|rank| {
            let enabled: Vec<_> = ALPHABET
                .into_iter()
                .filter_map(|command| {
                    state
                        .transition(command)
                        .map(|(destination, _)| (command, destination))
                })
                .collect();
            let (command, destination) = enabled[usize::from(*rank) % enabled.len()];
            state = destination;
            command
        })
        .collect()
}

/// Check the same independent receiver with the handwritten reference state.
pub(super) fn first_disagreement(commands: &[Command], variant: Variant) -> Option<usize> {
    let mut state = ReferenceInbox::new();
    let mut receiver = Receiver::new(variant);
    for (index, command) in commands.iter().copied().enumerate() {
        let (destination, expected_reply) =
            state.transition(command).expect("legal reference command");
        let actual_reply = receiver
            .execute(command)
            .expect("permitted receiver command");
        let observed = receiver.observe();
        if (actual_reply, observed.phase, observed.applications)
            != (expected_reply, destination.phase, destination.applications)
        {
            return Some(index + 1);
        }
        state = destination;
    }
    None
}
