//! Bounded enumeration of caller histories without state deduplication.
use std::error::Error;

use model_workbench::{FrontierCall, FrontierStatus, SessionInstance, SessionModel, prepare};
use serde::Serialize;

use super::super::{Assessment, Field, Identity, Policy, Projection, Recording, execute, recheck};
use super::{ALPHABET, Command, candidate_calls, is_cutoff, start_frontier};
use crate::receiver::{Receiver, Request, Variant};

const MAX_DEPTH: usize = 6;
const MAX_CASES: usize = 4096;
const CONTROL_DEPTH: usize = 3;
const CONTROL_CASES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stop {
    Exhausted,
    WorkLimit,
    CaseLimit,
}

#[derive(Debug, Serialize)]
struct Histories {
    alphabet: [Command; 8],
    depth: usize,
    case_limit: usize,
    work_limit: u64,
    work: u64,
    stop: Stop,
    commands: Vec<Vec<Command>>,
}

fn alternatives(command: Command) -> Vec<FrontierCall> {
    candidate_calls(command)
        .into_iter()
        .map(|(call, _)| call)
        .collect()
}

fn enumerate(
    instance: &SessionInstance<'_>,
    depth: usize,
    case_limit: usize,
    work_limit: u64,
) -> Result<Histories, Box<dyn Error>> {
    if depth > MAX_DEPTH || !(1..=MAX_CASES).contains(&case_limit) {
        return Err("history depth or case limit is outside the experiment bounds".into());
    }

    let initial = Receiver::new(Variant::Atomic).observe();
    let mut results = Histories {
        alphabet: ALPHABET,
        depth,
        case_limit,
        work_limit,
        work: 0,
        stop: Stop::Exhausted,
        commands: vec![Vec::new()],
    };
    let mut index = 0;
    // Each retained history is also a queue item. Reopen the model for the
    // prefix to avoid sharing an observation history between receiver resets.
    while let Some(prefix) = results.commands.get(index).cloned() {
        if index > 0 && prefix.len() == depth {
            break;
        }
        let mut frontier = match start_frontier(
            instance,
            Projection::EffectsAndReplies,
            initial,
            work_limit - results.work,
        ) {
            Ok(frontier) => frontier,
            Err(failure) if is_cutoff(&failure.error) => {
                results.work += failure.work;
                results.stop = Stop::WorkLimit;
                if index == 0 {
                    results.commands.clear();
                }
                break;
            }
            Err(failure) => return Err(failure.error.into()),
        };
        if !matches!(frontier.status(), FrontierStatus::Compatible { .. }) {
            return Err("the model does not admit the receiver's initial observation".into());
        }
        if depth == 0 {
            results.work += frontier.work();
            break;
        }
        for command in &prefix {
            match frontier.advance(&alternatives(*command), |_, _, _, _| Ok(Some(())))? {
                FrontierStatus::Compatible { .. } => {}
                FrontierStatus::Unresolved { .. } => {
                    results.work += frontier.work();
                    results.stop = Stop::WorkLimit;
                    return Ok(results);
                }
                FrontierStatus::Mismatch { .. } => {
                    return Err("an enumerated input prefix is no longer legal".into());
                }
            }
        }
        for command in ALPHABET {
            match frontier.command_enabled(&alternatives(command)) {
                Ok(true) => {
                    if results.commands.len() == case_limit {
                        results.work += frontier.work();
                        results.stop = Stop::CaseLimit;
                        return Ok(results);
                    }
                    let mut extension = prefix.clone();
                    extension.push(command);
                    results.commands.push(extension);
                }
                Ok(false) => {}
                Err(error) if is_cutoff(&error) => {
                    results.work += frontier.work();
                    results.stop = Stop::WorkLimit;
                    return Ok(results);
                }
                Err(error) => return Err(error.into()),
            }
        }
        results.work += frontier.work();
        index += 1;
    }
    Ok(results)
}

#[derive(Serialize)]
struct Failure {
    commands: Vec<Command>,
    recording: Recording,
    assessment: Assessment,
}

#[derive(Serialize)]
pub(crate) struct ExhaustiveReport {
    model: Identity,
    histories: Histories,
    reset: &'static str,
    case_work_limit: u64,
    variants: [Variant; 2],
    executed_cases: usize,
    failures: Vec<Failure>,
}

pub(crate) fn run_exhaustive_controls() -> Result<ExhaustiveReport, Box<dyn Error>> {
    let document = prepare(crate::SOURCE)?;
    let model = SessionModel::prepare(&document, Policy::Safe.scenario(), crate::PROPERTY)?;
    let instance = model.bind(None, crate::LIMIT)?;
    let histories = enumerate(&instance, CONTROL_DEPTH, CONTROL_CASES, crate::LIMIT)?;
    if histories.stop != Stop::Exhausted {
        return Err("bounded history qualification did not finish".into());
    }
    let projection = Projection::EffectsAndReplies;
    let mut report = ExhaustiveReport {
        model: Identity::for_session(&instance, projection)?,
        histories,
        reset: "fresh in-memory receiver per history and variant",
        case_work_limit: crate::LIMIT,
        variants: [Variant::Atomic, Variant::DuplicateEffect],
        executed_cases: 0,
        failures: Vec::new(),
    };
    for commands in &report.histories.commands {
        for variant in report.variants {
            let (recording, assessment) = execute(
                &instance,
                projection,
                variant,
                commands,
                report.case_work_limit,
            )?;
            if assessment
                != recheck(
                    &instance,
                    projection,
                    &recording,
                    commands,
                    report.case_work_limit,
                )?
            {
                return Err("exhaustive case disagrees with offline replay".into());
            }
            report.executed_cases += 1;
            match (&assessment, variant) {
                (Assessment::Matched, _) => {}
                (Assessment::Mismatch { .. }, Variant::DuplicateEffect) => {
                    report.failures.push(Failure {
                        commands: commands.clone(),
                        recording,
                        assessment,
                    });
                }
                _ => return Err("unexpected conformance result in exhaustive control".into()),
            }
        }
    }
    if report.failures.len() != 2
        || !Request::ALL.iter().all(|request| {
            report
                .failures
                .iter()
                .any(|failure| duplicate_failure(failure, *request))
        })
    {
        return Err("exhaustive control did not detect both duplicate effects".into());
    }
    Ok(report)
}

fn duplicate_failure(failure: &Failure, request: Request) -> bool {
    let delivery = Command::Deliver(request);
    let expected = [Command::Submit(request), delivery, delivery];
    let mut applications = [0; 2];
    applications[request.index()] = 2;
    failure.commands == expected
        && matches!(
            &failure.assessment,
            Assessment::Mismatch {
                step: 3,
                field: Field::Applications,
                observed,
                ..
            } if observed.applications == applications
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enumerate_reference(depth: usize) -> Vec<Vec<Command>> {
        #[derive(Clone, Copy)]
        enum Phase {
            Running,
            Down,
            Restarted,
        }

        // Durable Inbox Safe only needs submitted requests and the process
        // phase for input eligibility. This oracle never calls Workbench.
        let mut queue = vec![(Vec::new(), [false; 2], Phase::Running)];
        let mut next = 0;
        while let Some((history, submitted, phase)) = queue.get(next).cloned() {
            if history.len() == depth {
                break;
            }
            for command in ALPHABET {
                let mut requests = submitted;
                let mut phase = phase;
                match command {
                    Command::Submit(request) if !requests[request.index()] => {
                        requests[request.index()] = true;
                    }
                    Command::Deliver(request)
                        if requests[request.index()] && !matches!(phase, Phase::Down) => {}
                    Command::Crash if matches!(phase, Phase::Running) => phase = Phase::Down,
                    Command::Recover if matches!(phase, Phase::Down) => phase = Phase::Restarted,
                    _ => continue,
                }
                let mut extended = history.clone();
                extended.push(command);
                queue.push((extended, requests, phase));
            }
            next += 1;
        }
        queue.into_iter().map(|(history, _, _)| history).collect()
    }

    #[test]
    fn bounded_enumeration_matches_the_independent_sequence_oracle() {
        let document = prepare(crate::SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
        let instance = model.bind(None, crate::LIMIT).unwrap();
        for depth in 0..=CONTROL_DEPTH {
            let expected = enumerate_reference(depth);
            let actual = enumerate(&instance, depth, expected.len(), crate::LIMIT).unwrap();
            assert_eq!(actual.stop, Stop::Exhausted);
            assert_eq!(actual.commands, expected);
            let short_work = enumerate(&instance, depth, expected.len(), actual.work - 1).unwrap();
            assert_eq!(short_work.stop, Stop::WorkLimit);
            assert!(expected.starts_with(&short_work.commands));
            if expected.len() > 1 {
                let short_count =
                    enumerate(&instance, depth, expected.len() - 1, crate::LIMIT).unwrap();
                assert_eq!(short_count.stop, Stop::CaseLimit);
                assert_eq!(short_count.commands, expected[..expected.len() - 1]);
            }
        }
        let stopped = enumerate(&instance, 0, 1, 0).unwrap();
        assert_eq!(stopped.stop, Stop::WorkLimit);
        assert!(stopped.commands.is_empty());
    }

    #[test]
    fn equal_model_states_do_not_hide_a_history_dependent_receiver_failure() {
        let document = prepare(crate::SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
        let instance = model.bind(None, crate::LIMIT).unwrap();
        let short = [
            Command::Submit(Request::First),
            Command::Deliver(Request::First),
        ];
        let long = [short[0], short[1], short[1]];
        let endpoint = |commands: &[Command]| {
            let initial = Receiver::new(Variant::Atomic).observe();
            let mut frontier = start_frontier(
                &instance,
                Projection::EffectsAndReplies,
                initial,
                crate::LIMIT,
            )
            .unwrap_or_else(|_| panic!("expected a legal initial observation"));
            for command in commands {
                let status = frontier
                    .advance(&alternatives(*command), |_, _, _, _| Ok(Some(())))
                    .unwrap();
                assert!(matches!(
                    status,
                    FrontierStatus::Compatible { paths: 1, .. }
                ));
            }
            frontier.histories().next().unwrap().0.clone()
        };
        assert_eq!(endpoint(&short), endpoint(&long));

        let report = run_exhaustive_controls().unwrap();
        assert_eq!(report.histories.commands.len(), 35);
        assert_eq!(report.executed_cases, 70);
        assert!(report.histories.commands.iter().any(|path| path == &short));
        let failure = report
            .failures
            .iter()
            .find(|failure| failure.commands == long)
            .unwrap();
        assert!(matches!(
            failure.assessment,
            Assessment::Mismatch { step: 3, .. }
        ));
        assert_eq!(failure.recording.steps[2].observed.applications, [2, 0]);
    }
}
