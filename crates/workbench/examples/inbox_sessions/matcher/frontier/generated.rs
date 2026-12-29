//! Generate caller commands from the current compatible model histories.
use std::{error::Error, ops::Range, thread};

use model_workbench::{FrontierStatus, SessionInstance, SessionModel, prepare};
use serde::Serialize;

use super::super::{Assessment, Identity, MAX_COMMANDS, Policy, VERSION, recheck};
use super::{
    ALPHABET, Checkpoint, Command, Projection, Recording, candidate_calls, is_cutoff,
    observe_checkpoint, start_frontier,
};
use crate::receiver::{Receiver, Variant};

#[path = "generated/guided.rs"]
mod guided;
#[path = "generated/replay.rs"]
mod replay;
pub(crate) use guided::{run_guidance_controls, run_live_retry_controls};
pub(crate) use replay::replay_choice_regression;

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
    adapter: &'static str,
    seed: u64,
    #[serde(flatten)]
    walk: Walk,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Walk {
    max_commands: usize,
    work_limit: u64,
    work: u64,
    stop: Stop,
    commands: Vec<Command>,
    recording: Recording,
}

fn generate(
    instance: &SessionInstance<'_>,
    variant: Variant,
    seed: u64,
    max_commands: usize,
    work_limit: u64,
) -> Result<GeneratedCase, Box<dyn Error>> {
    let mut rng = seed;
    let walk = walk(instance, variant, max_commands, work_limit, |_, menu| {
        crate::choices::position(
            &mut rng,
            menu.len().try_into().expect("nonempty enabled menu"),
        )
    })?;
    Ok(GeneratedCase {
        generator: "inbox-command-walk/v1",
        adapter: "inbox-observation-frontier/v1",
        seed,
        walk,
    })
}

fn walk(
    instance: &SessionInstance<'_>,
    variant: Variant,
    max_commands: usize,
    work_limit: u64,
    mut choose: impl FnMut(&[Checkpoint], &[Command]) -> usize,
) -> Result<Walk, Box<dyn Error>> {
    if max_commands > MAX_COMMANDS {
        return Err("generated campaign exceeds the command limit".into());
    }
    let projection = Projection::EffectsAndReplies;
    let identity = Identity::for_session(instance, projection)?;
    let mut receiver = Receiver::new(variant);
    let mut result = Walk {
        max_commands,
        work_limit,
        work: 0,
        stop: Stop::CommandLimit,
        commands: Vec::new(),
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
    if matches!(frontier.status(), FrontierStatus::Mismatch { .. }) {
        result.stop = Stop::Mismatch;
    } else {
        let mut eligible = Vec::with_capacity(ALPHABET.len());
        let mut menu = Vec::with_capacity(ALPHABET.len());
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
            menu.clear();
            menu.extend(eligible.iter().map(|(command, _)| *command));
            let (command, candidates) = eligible
                .get(choose(&result.recording.steps, &menu))
                .ok_or("input strategy selected an invalid command index")?;
            result.commands.push(*command);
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

fn verify_walk(instance: &SessionInstance<'_>, case: &Walk) -> Result<(), Box<dyn Error>> {
    let checked = recheck(
        instance,
        Projection::EffectsAndReplies,
        &case.recording,
        &case.commands,
        crate::LIMIT,
    )?;
    match (case.recording.receiver, case.stop, checked) {
        (_, Stop::CommandLimit, Assessment::Matched)
            if case.commands.len() == case.max_commands =>
        {
            Ok(())
        }
        (
            Variant::Volatile | Variant::SecondVolatile | Variant::DuplicateEffect,
            Stop::Mismatch,
            Assessment::Mismatch { step, .. },
        ) if step == case.commands.len() && step == case.recording.steps.len() => Ok(()),
        _ => Err("generated execution disagrees with the offline checker".into()),
    }
}

pub(super) fn seeded_duplicate(
    instance: &SessionInstance<'_>,
) -> Result<(Vec<Command>, Recording), Box<dyn Error>> {
    let generated = generate(instance, Variant::Volatile, 0, 16, crate::LIMIT)?;
    verify_walk(instance, &generated.walk)?;
    if generated.walk.stop != Stop::Mismatch {
        return Err("seed zero did not reproduce the volatile-marker failure".into());
    }
    Ok((generated.walk.commands, generated.walk.recording))
}

/// Exercise reproducible legal schedules against fresh receivers and recheck
/// the resulting observations with the independent deterministic adapter.
pub(crate) fn run_generated_controls(workers: usize) -> Result<Vec<GeneratedCase>, Box<dyn Error>> {
    const SEEDS: usize = 32;
    if !(1..=4).contains(&workers) {
        return Err("generated campaigns support one to four workers".into());
    }
    let cases = if workers == 1 {
        run_seed_range(0..SEEDS)?
    } else {
        // Each worker has its own prepared model and implementation state.
        // Joining contiguous seed ranges in order preserves recording order.
        thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|worker| {
                    let start = SEEDS * worker / workers;
                    let end = SEEDS * (worker + 1) / workers;
                    thread::Builder::new().spawn_scoped(scope, move || {
                        run_seed_range(start..end).map_err(|error| error.to_string())
                    })
                })
                .collect();
            let chunks: Vec<_> = handles
                .into_iter()
                .map(|handle| {
                    let handle = handle
                        .map_err(|error| format!("could not start campaign worker: {error}"))?;
                    handle
                        .join()
                        .map_err(|_| "generated campaign worker panicked".to_string())?
                })
                .collect();
            let mut cases = Vec::with_capacity(SEEDS * 2);
            for chunk in chunks {
                cases.extend(chunk?);
            }
            Ok::<_, Box<dyn Error>>(cases)
        })?
    };
    if !cases.iter().any(|case| {
        case.walk.recording.receiver == Variant::Volatile && case.walk.stop == Stop::Mismatch
    }) {
        return Err("seeded executions missed the volatile marker defect".into());
    }
    Ok(cases)
}

fn run_seed_range(seeds: Range<usize>) -> Result<Vec<GeneratedCase>, Box<dyn Error>> {
    let document = prepare(crate::SOURCE)?;
    let model = SessionModel::prepare(&document, Policy::Safe.scenario(), crate::PROPERTY)?;
    let bound = model.bind(None, crate::LIMIT)?;
    let mut cases = Vec::with_capacity(seeds.len() * 2);
    for seed in seeds {
        for variant in [Variant::Atomic, Variant::Volatile] {
            let case = generate(&bound, variant, seed as u64, 16, crate::LIMIT)?;
            verify_walk(&bound, &case.walk)?;
            cases.push(case);
        }
    }
    Ok(cases)
}

#[cfg(test)]
#[path = "generated/proptest_controls.rs"]
mod proptest_controls;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receiver::Request;

    #[test]
    fn worker_count_preserves_seed_order_and_complete_recordings() {
        let baseline = run_generated_controls(1).unwrap();
        let inventory: Vec<_> = baseline
            .iter()
            .map(|case| (case.seed, case.walk.recording.receiver))
            .collect();
        let expected: Vec<_> = (0..32)
            .flat_map(|seed| [(seed, Variant::Atomic), (seed, Variant::Volatile)])
            .collect();
        assert_eq!(inventory, expected);
        let sequential = serde_json::to_vec(&baseline).unwrap();
        for workers in 2..=4 {
            let concurrent = serde_json::to_vec(&run_generated_controls(workers).unwrap()).unwrap();
            assert!(
                concurrent == sequential,
                "recordings differ with {workers} workers"
            );
        }
        for invalid in [0, 5, usize::MAX] {
            assert!(run_generated_controls(invalid).is_err());
        }
    }

    #[test]
    fn seeded_campaign_restarts_receivers_and_replays_findings() {
        let first = run_generated_controls(1).unwrap();
        let second = run_generated_controls(1).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.len(), 64);
        let mismatches = first
            .iter()
            .filter(|case| case.walk.stop == Stop::Mismatch)
            .map(|case| (case.seed, case.walk.commands.len()))
            .collect::<Vec<_>>();
        assert_eq!(
            mismatches,
            [
                (0, 9),
                (3, 7),
                (4, 10),
                (7, 11),
                (9, 7),
                (11, 6),
                (13, 8),
                (17, 6),
                (18, 6),
                (23, 7),
                (24, 6),
                (27, 9),
                (31, 5),
            ]
        );
        let paired = first
            .as_chunks::<2>()
            .0
            .iter()
            .find(|pair| pair[1].walk.stop == Stop::Mismatch)
            .unwrap();
        let [repaired, mismatch] = paired;
        let failure = &mismatch.walk.commands;
        assert_eq!(mismatch.seed, 0);
        assert_eq!(
            failure.as_slice(),
            &[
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
        assert_eq!(&repaired.walk.commands[..failure.len()], failure.as_slice());
        assert!(
            repaired.walk.recording.steps[failure.len() - 1]
                .observed
                .applications
                .iter()
                .all(|count| *count <= 1)
        );
        assert!(
            mismatch
                .walk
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
    fn offline_recheck_rejects_a_truncated_matched_control() {
        let document = prepare(crate::SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
        let bound = model.bind(None, crate::LIMIT).unwrap();
        let mut case = generate(&bound, Variant::Atomic, 0, 4, crate::LIMIT).unwrap();
        verify_walk(&bound, &case.walk).unwrap();
        case.walk.recording.steps.pop().unwrap();
        assert!(verify_walk(&bound, &case.walk).is_err());
    }

    #[test]
    fn work_cutoff_dispatches_no_commands_when_preflight_cannot_finish() {
        let document = prepare(crate::SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
        let bound = model.bind(None, crate::LIMIT).unwrap();
        let completed = generate(&bound, Variant::Atomic, 0, 1, crate::LIMIT).unwrap();
        assert_eq!(completed.walk.recording.steps.len(), 1);
        let initial_work = start_frontier(
            &bound,
            Projection::EffectsAndReplies,
            completed.walk.recording.initial,
            crate::LIMIT,
        )
        .unwrap_or_else(|_| panic!("expected complete initial observation"))
        .work();
        let insufficient = generate(&bound, Variant::Atomic, 0, 1, initial_work).unwrap();
        assert_eq!(insufficient.walk.stop, Stop::WorkLimit);
        assert_eq!(insufficient.walk.work, initial_work);
        assert!(insufficient.walk.recording.steps.is_empty());
    }
}
