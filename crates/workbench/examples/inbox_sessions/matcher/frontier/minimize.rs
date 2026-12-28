//! Reduce a reproducible caller schedule while preserving the selected defect.
use std::error::Error;

use model_workbench::{CommandPlan, SessionInstance, SessionModel, prepare};
use serde::Serialize;

use super::super::{Assessment, Field, Policy, Projection, Recording, execute, recheck};
use super::{candidate_calls, generated::seeded_duplicate, is_cutoff, start_frontier};
use crate::deletions;
use crate::receiver::{Command, Phase, Receiver, Request, Variant};

const ATTEMPT_LIMIT: usize = 256;
const PROJECTION: Projection = Projection::EffectsAndReplies;
const RECEIVER: Variant = Variant::Volatile;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stop {
    NoFurtherDeletion,
    AttemptLimit,
    WorkLimit,
    NotReproducible,
}

#[derive(Serialize)]
struct Trace {
    commands: Vec<Command>,
    recording: Recording,
}

#[derive(Serialize)]
pub(crate) struct Minimization {
    target: Request,
    stop: Stop,
    attempt_limit: usize,
    attempts: usize,
    work_limit_per_pass: u64,
    original: Trace,
    reduced: Option<Trace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repaired_original: Option<Trace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repaired_reduced: Option<Trace>,
}

type Trial = deletions::Trial<Recording, Stop>;

fn matches_failure(assessment: &Assessment, len: usize, target: Request) -> bool {
    matches!(
        assessment,
        Assessment::Mismatch {
            step,
            command: Some(Command::Deliver(request)),
            field: Field::Applications,
            observed,
            ..
        } if *step == len && *request == target && observed.phase == Phase::Restarted
            && observed.applications[target.index()] == 2
    )
}

fn trial(
    instance: &SessionInstance<'_>,
    commands: &[Command],
    target: Request,
    limit: u64,
) -> Result<Trial, Box<dyn Error>> {
    let initial = Receiver::new(RECEIVER).observe();
    let mut frontier = match start_frontier(instance, PROJECTION, initial, limit) {
        Ok(frontier) => frontier,
        Err(failure) if is_cutoff(&failure.error) => {
            return Ok(Trial::Unresolved(Stop::WorkLimit));
        }
        Err(failure) => return Err(failure.error.into()),
    };
    for command in commands {
        let calls = candidate_calls(*command)
            .into_iter()
            .map(|(call, _)| call)
            .collect::<Vec<_>>();
        match frontier.plan_command(&calls)? {
            CommandPlan::Advanced => {}
            CommandPlan::Disabled => return Ok(Trial::Rejected),
            CommandPlan::Cutoff => return Ok(Trial::Unresolved(Stop::WorkLimit)),
        }
    }
    let (recording, assessment) = execute(instance, PROJECTION, RECEIVER, commands, limit)?;
    if matches!(assessment, Assessment::Unresolved { .. }) {
        return Ok(Trial::Unresolved(Stop::WorkLimit));
    }
    if !matches_failure(&assessment, commands.len(), target) {
        return Ok(Trial::Rejected);
    }
    let (repeat, repeated_assessment) = execute(instance, PROJECTION, RECEIVER, commands, limit)?;
    if repeat != recording || repeated_assessment != assessment {
        return Ok(Trial::Unresolved(Stop::NotReproducible));
    }
    let offline = recheck(instance, PROJECTION, &recording, commands, limit)?;
    if matches!(offline, Assessment::Unresolved { .. }) {
        return Ok(Trial::Unresolved(Stop::WorkLimit));
    }
    if offline != assessment {
        return Ok(Trial::Unresolved(Stop::NotReproducible));
    }
    Ok(Trial::SameFailure(recording))
}

fn minimize(
    instance: &SessionInstance<'_>,
    original: Trace,
    target: Request,
    attempt_limit: usize,
    work_limit: u64,
) -> Result<Minimization, Box<dyn Error>> {
    let mut report = Minimization {
        target,
        stop: Stop::NoFurtherDeletion,
        attempt_limit,
        attempts: 0,
        work_limit_per_pass: work_limit,
        original,
        reduced: None,
        repaired_original: None,
        repaired_reduced: None,
    };
    match trial(instance, &report.original.commands, target, work_limit)? {
        Trial::SameFailure(recording) if recording == report.original.recording => {}
        Trial::Unresolved(reason) => {
            report.stop = reason;
            return Ok(report);
        }
        _ => {
            report.stop = Stop::NotReproducible;
            return Ok(report);
        }
    }

    let result = deletions::reduce(&report.original.commands, attempt_limit, |candidate| {
        trial(instance, candidate, target, work_limit)
    })?;
    report.stop = match result.stop {
        deletions::Stop::NoFurtherDeletion => Stop::NoFurtherDeletion,
        deletions::Stop::AttemptLimit => Stop::AttemptLimit,
        deletions::Stop::Unresolved(reason) => reason,
    };
    report.attempts = result.attempts;
    report.reduced = result.reduced.map(|(commands, recording)| Trace {
        commands,
        recording,
    });
    Ok(report)
}

fn verify_repair(
    instance: &SessionInstance<'_>,
    commands: &[Command],
) -> Result<Trace, Box<dyn Error>> {
    let (recording, assessed) = execute(
        instance,
        PROJECTION,
        Variant::Atomic,
        commands,
        crate::LIMIT,
    )?;
    if assessed != Assessment::Matched
        || recheck(instance, PROJECTION, &recording, commands, crate::LIMIT)? != Assessment::Matched
    {
        return Err(
            "the atomic receiver did not match the same schedule online and offline".into(),
        );
    }
    Ok(Trace {
        commands: commands.to_vec(),
        recording,
    })
}

pub(crate) fn run_minimization_control() -> Result<Minimization, Box<dyn Error>> {
    let document = prepare(crate::SOURCE)?;
    let model = SessionModel::prepare(&document, Policy::Safe.scenario(), crate::PROPERTY)?;
    let bound = model.bind(None, crate::LIMIT)?;
    let (commands, recording) = seeded_duplicate(&bound)?;
    let original = Trace {
        commands,
        recording,
    };
    let mut result = minimize(
        &bound,
        original,
        Request::Second,
        ATTEMPT_LIMIT,
        crate::LIMIT,
    )?;
    let expected = [
        Command::Submit(Request::Second),
        Command::Deliver(Request::Second),
        Command::Crash,
        Command::Recover,
        Command::Deliver(Request::Second),
    ];
    let reduced = result
        .reduced
        .as_ref()
        .ok_or("missing reduced inbox recording")?;
    if result.stop != Stop::NoFurtherDeletion || reduced.commands != expected {
        return Err("the minimization control did not preserve the expected defect".into());
    }
    result.repaired_original = Some(verify_repair(&bound, &result.original.commands)?);
    result.repaired_reduced = Some(verify_repair(&bound, &reduced.commands)?);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_zero_reduces_to_a_legal_duplicate_after_restart() {
        let result = run_minimization_control().unwrap();
        assert_eq!(result.original.commands.len(), 9);
        assert_eq!(result.stop, Stop::NoFurtherDeletion);
        let reduced = result.reduced.unwrap();
        assert_eq!(reduced.recording.steps.len(), 5);
        assert_eq!(reduced.recording.steps[4].observed.applications, [0, 2]);
    }

    #[test]
    fn the_seeded_duplicate_has_no_shorter_reproducing_subsequence() {
        use model_workbench_conformance::subsequences::{Outcome, shortest};

        let document = prepare(crate::SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
        let bound = model.bind(None, crate::LIMIT).unwrap();
        let (commands, recording) = seeded_duplicate(&bound).unwrap();
        let target = Request::Second;
        let Trial::SameFailure(reproduced) =
            trial(&bound, &commands, target, crate::LIMIT).unwrap()
        else {
            panic!("the original recording did not reproduce");
        };
        assert_eq!(reproduced, recording);
        let search = shortest(&commands, 512, |candidate| {
            trial(&bound, candidate, target, crate::LIMIT)
        })
        .unwrap();
        assert_eq!(search.attempts, 311);
        let Outcome::Shortest {
            commands,
            positions,
            evidence,
        } = search.outcome
        else {
            panic!("the bounded campaign did not certify a shortest failure");
        };
        assert_eq!(commands.len(), 5);
        assert_eq!(positions, [0, 2, 6, 7, 8]);
        assert_eq!(evidence.steps.len(), 5);
        assert_eq!(evidence.steps[4].observed.applications, [0, 2]);
        verify_repair(&bound, &commands).unwrap();
    }

    #[test]
    fn inadmissible_trials_and_incomplete_minimization_preserve_the_original() {
        let document = prepare(crate::SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
        let bound = model.bind(None, crate::LIMIT).unwrap();
        assert!(matches!(
            trial(&bound, &[Command::Recover], Request::Second, crate::LIMIT).unwrap(),
            Trial::Rejected
        ));
        let original = || {
            let (commands, recording) = seeded_duplicate(&bound).unwrap();
            Trace {
                commands,
                recording,
            }
        };
        for (attempts, work, request, expected) in [
            (0, crate::LIMIT, Request::Second, Stop::AttemptLimit),
            (ATTEMPT_LIMIT, 0, Request::Second, Stop::WorkLimit),
            (
                ATTEMPT_LIMIT,
                crate::LIMIT,
                Request::First,
                Stop::NotReproducible,
            ),
        ] {
            let result = minimize(&bound, original(), request, attempts, work).unwrap();
            assert_eq!(result.stop, expected);
            assert_eq!(result.original.commands.len(), 9);
            assert!(result.reduced.is_none());
        }
        let partial = minimize(&bound, original(), Request::Second, 25, crate::LIMIT).unwrap();
        assert_eq!(partial.stop, Stop::AttemptLimit);
        assert_eq!(partial.original.commands.len(), 9);
        let reduced = partial.reduced.unwrap();
        assert_eq!(reduced.commands.len(), 6);
        assert_eq!(
            reduced
                .recording
                .steps
                .last()
                .unwrap()
                .observed
                .applications[1],
            2
        );

        let mut altered = original();
        altered.recording.steps.pop().unwrap();
        let result = minimize(
            &bound,
            altered,
            Request::Second,
            ATTEMPT_LIMIT,
            crate::LIMIT,
        )
        .unwrap();
        assert_eq!(result.stop, Stop::NotReproducible);
        assert!(result.reduced.is_none());
    }
}
