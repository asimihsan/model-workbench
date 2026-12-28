//! Compare a recovery-window coverage target with the seeded Inbox generator.
use std::error::Error;

use model_workbench::{SessionInstance, SessionModel, prepare};
use serde::Serialize;

use super::super::super::{Policy, Recording};
use super::{ALPHABET, Checkpoint, Command, Stop, Walk, verify_walk, walk};
use crate::receiver::{Phase, Reply, Request, Variant};

#[path = "guided/live.rs"]
mod live;
pub(crate) use live::run_live_retry_controls;

const SEEDS: u64 = 32;
const COMMAND_LIMIT: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Selection {
    Seeded,
    RecoveryWindow,
}

#[derive(Clone, Copy)]
enum Target {
    Recovery(Option<Request>),
    LiveDuplicate(Request),
}

#[derive(Default)]
struct Coverage {
    commands: [bool; ALPHABET.len()],
    applied: [bool; 2],
    duplicate_reply: [bool; 2],
    applied_before_crash: [bool; 2],
    retried_after_restart: [bool; 2],
    preserved_after_retry: [bool; 2],
}

fn slot(command: Command) -> usize {
    ALPHABET
        .iter()
        .position(|entry| *entry == command)
        .expect("the caller command comes from the campaign alphabet")
}

impl Coverage {
    fn observe(&mut self, step: &Checkpoint) {
        self.commands[slot(step.command)] = true;
        let phase = step.observed.phase;
        match step.reply {
            Reply::Applied(request) => {
                self.applied[request.index()] = true;
                if phase == Phase::Running {
                    self.applied_before_crash[request.index()] = true;
                }
            }
            Reply::Duplicate(request) => {
                self.duplicate_reply[request.index()] = true;
            }
            _ => {}
        }
        if let Command::Deliver(request) = step.command {
            let index = request.index();
            if phase == Phase::Restarted && self.applied_before_crash[index] {
                self.retried_after_restart[index] = true;
                self.preserved_after_retry[index] |= step.reply == Reply::Duplicate(request)
                    && step.observed.applications[index] == 1;
            }
        }
    }

    fn score(&self, phase: Phase, command: Command, target: Target) -> (u8, bool) {
        let requested = match target {
            Target::Recovery(request) => request,
            Target::LiveDuplicate(request) => Some(request),
        };
        if let (Some(target), Command::Submit(request) | Command::Deliver(request)) =
            (requested, command)
            && target != request
        {
            return (0, false);
        }
        if matches!(target, Target::LiveDuplicate(_)) {
            let progress = match (phase, command) {
                (Phase::Running, Command::Submit(_)) => 1,
                (Phase::Running, Command::Deliver(_)) => 2,
                _ => 0,
            };
            return (progress, !self.commands[slot(command)]);
        }
        let committed = match requested {
            Some(request) => self.applied_before_crash[request.index()],
            None => self.applied_before_crash.contains(&true),
        };
        let progress = match (phase, command) {
            (Phase::Running, Command::Submit(_)) if !committed => 1,
            (Phase::Running, Command::Deliver(_)) if !committed => 2,
            (Phase::Running, Command::Crash) | (Phase::Down, Command::Recover) if committed => 2,
            (Phase::Restarted, Command::Deliver(request))
                if self.applied_before_crash[request.index()]
                    && !self.retried_after_restart[request.index()] =>
            {
                2
            }
            _ => 0,
        };
        (progress, !self.commands[slot(command)])
    }
}

fn guided_index(history: &[Checkpoint], menu: &[Command], random: u64, target: Target) -> usize {
    let mut coverage = Coverage::default();
    for step in history {
        coverage.observe(step);
    }
    let phase = history
        .last()
        .map_or(Phase::Running, |step| step.observed.phase);
    let candidates = menu
        .iter()
        .copied()
        .enumerate()
        .map(|(index, command)| (index, coverage.score(phase, command, target)));
    let best = candidates
        .clone()
        .map(|(_, score)| score)
        .max()
        .expect("selection receives a nonempty command menu");
    let choices: Vec<_> = candidates
        .filter_map(|(index, score)| (score == best).then_some(index))
        .collect();
    choices[(random % choices.len() as u64) as usize]
}

#[derive(Serialize)]
struct Case {
    seed: u64,
    commands: usize,
    work: u64,
    outcome: Stop,
    retried_after_restart: [bool; 2],
    preserved_after_retry: [bool; 2],
}

#[derive(Serialize)]
pub(crate) struct Campaign {
    selection: Selection,
    receiver: Variant,
    case_limit: u64,
    command_limit: usize,
    work_limit_per_case: u64,
    covered_commands: Vec<Command>,
    applied: [bool; 2],
    duplicate_reply: [bool; 2],
    fault_count: usize,
    first_failure: Option<Recording>,
    cases: Vec<Case>,
}

fn compare(
    instance: &SessionInstance<'_>,
    selection: Selection,
    receiver: Variant,
) -> Result<Campaign, Box<dyn Error>> {
    let mut observed_commands = [false; ALPHABET.len()];
    let mut result = Campaign {
        selection,
        receiver,
        case_limit: SEEDS,
        command_limit: COMMAND_LIMIT,
        work_limit_per_case: crate::LIMIT,
        covered_commands: Vec::new(),
        applied: [false; 2],
        duplicate_reply: [false; 2],
        fault_count: 0,
        first_failure: None,
        cases: Vec::new(),
    };
    for seed in 0..SEEDS {
        let mut rng = seed;
        let case = walk(
            instance,
            receiver,
            COMMAND_LIMIT,
            crate::LIMIT,
            |history, menu| {
                let random = crate::choices::word(&mut rng);
                match selection {
                    Selection::Seeded => (random % menu.len() as u64) as usize,
                    Selection::RecoveryWindow => {
                        guided_index(history, menu, random, Target::Recovery(None))
                    }
                }
            },
        )?;
        verify_walk(instance, &case)?;
        record_case(&mut result, &mut observed_commands, seed, case)?;
    }
    result.covered_commands = ALPHABET
        .into_iter()
        .zip(observed_commands)
        .filter_map(|(command, observed)| observed.then_some(command))
        .collect();
    Ok(result)
}

fn record_case(
    campaign: &mut Campaign,
    observed_commands: &mut [bool; ALPHABET.len()],
    seed: u64,
    case: Walk,
) -> Result<(), Box<dyn Error>> {
    let mut coverage = Coverage::default();
    for step in &case.recording.steps {
        coverage.observe(step);
    }
    for (observed, visited) in observed_commands.iter_mut().zip(coverage.commands) {
        *observed |= visited;
    }
    for index in 0..2 {
        campaign.applied[index] |= coverage.applied[index];
        campaign.duplicate_reply[index] |= coverage.duplicate_reply[index];
    }
    campaign.cases.push(Case {
        seed,
        commands: case.commands.len(),
        work: case.work,
        outcome: case.stop,
        retried_after_restart: coverage.retried_after_restart,
        preserved_after_retry: coverage.preserved_after_retry,
    });
    if case.stop == Stop::Mismatch {
        let step = case
            .recording
            .steps
            .last()
            .ok_or("missing failing checkpoint")?;
        let Command::Deliver(request) = step.command else {
            return Err("unexpected caller command in recovery-window mismatch".into());
        };
        if !coverage.retried_after_restart[request.index()]
            || step.observed.applications[request.index()] != 2
        {
            return Err("recovery-window mismatch did not duplicate an earlier effect".into());
        }
        campaign.fault_count += 1;
        campaign.first_failure.get_or_insert(case.recording);
    }
    Ok(())
}

pub(crate) fn run_guidance_controls() -> Result<Vec<Campaign>, Box<dyn Error>> {
    let document = prepare(crate::SOURCE)?;
    let model = SessionModel::prepare(&document, Policy::Safe.scenario(), crate::PROPERTY)?;
    let instance = model.bind(None, crate::LIMIT)?;
    let campaigns = [
        (Selection::Seeded, Variant::Atomic),
        (Selection::RecoveryWindow, Variant::Atomic),
        (Selection::Seeded, Variant::Volatile),
        (Selection::RecoveryWindow, Variant::Volatile),
    ]
    .into_iter()
    .map(|(selection, receiver)| compare(&instance, selection, receiver))
    .collect::<Result<Vec<_>, _>>()?;
    let [
        seeded_atomic,
        guided_atomic,
        seeded_volatile,
        guided_volatile,
    ] = campaigns.as_slice()
    else {
        return Err("guidance campaign inventory changed".into());
    };
    if seeded_atomic.fault_count != 0
        || guided_atomic.fault_count != 0
        || !guided_atomic
            .cases
            .iter()
            .all(|case| case.preserved_after_retry.contains(&true))
        || seeded_volatile.fault_count != 13
        || guided_volatile.fault_count != SEEDS as usize
        || !guided_volatile.cases.iter().all(|case| case.commands == 5)
    {
        return Err("seeded and guided recovery controls changed".into());
    }
    Ok(campaigns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guidance_targets_the_fault_under_the_same_bounds() {
        let campaigns = run_guidance_controls().unwrap();
        assert!(campaigns.iter().all(|campaign| {
            campaign.cases.len() == SEEDS as usize
                && campaign.command_limit == COMMAND_LIMIT
                && campaign.work_limit_per_case == crate::LIMIT
                && campaign
                    .cases
                    .iter()
                    .all(|case| case.commands <= COMMAND_LIMIT && case.work <= crate::LIMIT)
        }));
        let guided_volatile = &campaigns[3];
        assert_eq!(guided_volatile.applied, [true; 2]);
        assert_eq!(guided_volatile.duplicate_reply, [false; 2]);
    }

    #[test]
    fn a_completed_recovery_window_for_first_can_hide_a_fault_for_second() {
        let document = prepare(crate::SOURCE).unwrap();
        let model =
            SessionModel::prepare(&document, Policy::Safe.scenario(), crate::PROPERTY).unwrap();
        let instance = model.bind(None, crate::LIMIT).unwrap();
        for receiver in [Variant::Atomic, Variant::SecondVolatile] {
            for request in [Request::First, Request::Second] {
                let expected = [
                    Command::Submit(request),
                    Command::Deliver(request),
                    Command::Crash,
                    Command::Recover,
                    Command::Deliver(request),
                ];
                for seed in 0..SEEDS {
                    let mut rng = seed;
                    let case = walk(
                        &instance,
                        receiver,
                        expected.len(),
                        crate::LIMIT,
                        |history, menu| {
                            guided_index(
                                history,
                                menu,
                                crate::choices::word(&mut rng),
                                Target::Recovery(Some(request)),
                            )
                        },
                    )
                    .unwrap();
                    verify_walk(&instance, &case).unwrap();
                    assert_eq!(case.commands, expected);
                    let failure = receiver == Variant::SecondVolatile && request == Request::Second;
                    let last = case.recording.steps.last().unwrap();
                    if failure {
                        assert_eq!(case.stop, Stop::Mismatch);
                        assert_eq!(last.reply, Reply::Applied(request));
                        assert_eq!(last.observed.applications[request.index()], 2);
                    } else {
                        assert_eq!(case.stop, Stop::CommandLimit);
                        assert_eq!(last.reply, Reply::Duplicate(request));
                        assert_eq!(last.observed.applications[request.index()], 1);
                    }
                }
            }
        }
    }
}
