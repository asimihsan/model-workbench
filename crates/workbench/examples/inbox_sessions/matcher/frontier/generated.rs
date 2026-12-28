//! Generate caller commands from the current compatible model histories.
use std::error::Error;

use model_workbench::{FrontierStatus, SessionInstance, SessionModel, prepare};
use serde::Serialize;

use super::super::{Assessment, Identity, MAX_COMMANDS, Policy, VERSION, recheck};
use super::{
    Checkpoint, Command, Projection, Recording, Request, candidate_calls, is_cutoff,
    observe_checkpoint, start_frontier,
};
use crate::receiver::{Receiver, Variant};

const ALPHABET: [Command; 8] = [
    Command::Submit(Request::First),
    Command::Submit(Request::Second),
    Command::Deliver(Request::First),
    Command::Deliver(Request::Second),
    Command::PersistMarker(Request::First),
    Command::PersistMarker(Request::Second),
    Command::Crash,
    Command::Recover,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stop {
    CommandLimit,
    NoEnabledCommand,
    WorkLimit,
    Mismatch,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct GeneratedCase {
    generator: &'static str,
    seed: u64,
    max_commands: usize,
    work_limit: u64,
    work: u64,
    stop: Stop,
    recording: Recording,
}

fn random_word(state: &mut u64) -> u64 {
    // SplitMix64 with explicit wrapping and a fixed command order.
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut word = *state;
    word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    word ^ (word >> 31)
}

fn generate(
    instance: &SessionInstance<'_>,
    variant: Variant,
    seed: u64,
    max_commands: usize,
    work_limit: u64,
) -> Result<GeneratedCase, Box<dyn Error>> {
    if max_commands > MAX_COMMANDS {
        return Err("generated campaign exceeds the command limit".into());
    }
    let projection = Projection::EffectsAndReplies;
    let identity = Identity::for_session(instance, projection)?;
    let mut receiver = Receiver::new(variant);
    let mut result = GeneratedCase {
        generator: "inbox-command-walk/v1",
        seed,
        max_commands,
        work_limit,
        work: 0,
        stop: Stop::CommandLimit,
        recording: Recording {
            version: VERSION,
            identity,
            receiver: variant,
            initial: receiver.observe(),
            steps: Vec::new(),
        },
    };
    let mut frontier =
        match start_frontier(instance, projection, result.recording.initial, work_limit) {
            Ok(frontier) => frontier,
            Err(failure) if is_cutoff(&failure.error) => {
                result.work = failure.work;
                result.stop = Stop::WorkLimit;
                return Ok(result);
            }
            Err(failure) => return Err(failure.error.into()),
        };
    let mut rng = seed;
    if matches!(frontier.status(), FrontierStatus::Mismatch { .. }) {
        result.stop = Stop::Mismatch;
    } else {
        let mut eligible = Vec::with_capacity(ALPHABET.len());
        'campaign: for _ in 0..max_commands {
            eligible.clear();
            for command in ALPHABET {
                let candidates = candidate_calls(command);
                let calls = candidates
                    .iter()
                    .map(|(call, _)| call.clone())
                    .collect::<Vec<_>>();
                match frontier.command_enabled(&calls) {
                    Ok(true) => eligible.push((command, candidates)),
                    Ok(false) => {}
                    Err(error) if is_cutoff(&error) => {
                        result.stop = Stop::WorkLimit;
                        break 'campaign;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            if eligible.is_empty() {
                result.stop = Stop::NoEnabledCommand;
                break;
            }
            let index = (random_word(&mut rng) % eligible.len() as u64) as usize;
            let (command, candidates) = &eligible[index];
            let reply = receiver.execute(*command)?;
            let checkpoint = Checkpoint {
                command: *command,
                reply,
                observed: receiver.observe(),
            };
            result.recording.steps.push(checkpoint);
            result.stop =
                match observe_checkpoint(&mut frontier, projection, &checkpoint, candidates)? {
                    FrontierStatus::Compatible { .. } => continue,
                    FrontierStatus::Mismatch { .. } => Stop::Mismatch,
                    FrontierStatus::Unresolved { .. } => Stop::WorkLimit,
                };
            break;
        }
    }
    result.work = frontier.work();
    Ok(result)
}

fn commands(recording: &Recording) -> Vec<Command> {
    recording.steps.iter().map(|step| step.command).collect()
}

/// Exercise reproducible legal schedules against fresh receivers and recheck
/// the resulting observations with the independent deterministic adapter.
pub(crate) fn run_generated_controls() -> Result<Vec<GeneratedCase>, Box<dyn Error>> {
    let document = prepare(crate::SOURCE)?;
    let model = SessionModel::prepare(&document, Policy::Safe.scenario(), crate::PROPERTY)?;
    let bound = model.bind(None, crate::LIMIT)?;
    let mut cases = Vec::new();
    let mut caught = false;
    for seed in 0..32 {
        for variant in [Variant::Atomic, Variant::Volatile] {
            let case = generate(&bound, variant, seed, 16, crate::LIMIT)?;
            let commands = commands(&case.recording);
            let checked = recheck(
                &bound,
                Projection::EffectsAndReplies,
                &case.recording,
                &commands,
                crate::LIMIT,
            )?;
            match (variant, case.stop, checked) {
                (_, Stop::CommandLimit | Stop::NoEnabledCommand, Assessment::Matched) => {}
                (Variant::Volatile, Stop::Mismatch, Assessment::Mismatch { step, .. })
                    if step == commands.len() =>
                {
                    caught = true;
                }
                _ => return Err("generated execution disagrees with the offline checker".into()),
            }
            cases.push(case);
        }
    }
    if !caught {
        return Err("seeded executions missed the volatile marker defect".into());
    }
    Ok(cases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_campaign_restarts_receivers_and_replays_findings() {
        let first = run_generated_controls().unwrap();
        let second = run_generated_controls().unwrap();
        assert_eq!(first, second);
        assert_eq!(first.len(), 64);
        let paired = first
            .chunks_exact(2)
            .find(|pair| pair[1].stop == Stop::Mismatch)
            .unwrap();
        let [repaired, mismatch] = paired else {
            unreachable!("each seed has a pair of receivers");
        };
        let failure = commands(&mismatch.recording);
        assert_eq!(mismatch.seed, 0);
        assert_eq!(
            failure,
            [
                Command::Submit(Request::Second),
                Command::Submit(Request::First),
                Command::Deliver(Request::Second),
                Command::Deliver(Request::Second),
                Command::Deliver(Request::Second),
                Command::Deliver(Request::First),
                Command::Crash,
                Command::Recover,
                Command::Deliver(Request::Second),
            ]
        );
        assert_eq!(commands(&repaired.recording)[..failure.len()], failure);
        assert!(
            repaired.recording.steps[failure.len() - 1]
                .observed
                .applications
                .iter()
                .all(|count| *count <= 1)
        );
        assert!(
            mismatch
                .recording
                .steps
                .last()
                .unwrap()
                .observed
                .applications
                .contains(&2),
            "the campaign must rediscover duplicate effects after restart"
        );
    }

    #[test]
    fn work_cutoff_dispatches_no_commands_when_preflight_cannot_finish() {
        let document = prepare(crate::SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
        let bound = model.bind(None, crate::LIMIT).unwrap();
        let completed = generate(&bound, Variant::Atomic, 0, 1, crate::LIMIT).unwrap();
        assert_eq!(completed.recording.steps.len(), 1);
        let initial_work = start_frontier(
            &bound,
            Projection::EffectsAndReplies,
            completed.recording.initial,
            crate::LIMIT,
        )
        .unwrap_or_else(|_| panic!("expected complete initial observation"))
        .work();
        let insufficient = generate(&bound, Variant::Atomic, 0, 1, initial_work).unwrap();
        assert_eq!(insufficient.stop, Stop::WorkLimit);
        assert_eq!(insufficient.work, initial_work);
        assert!(insufficient.recording.steps.is_empty());
    }
}
