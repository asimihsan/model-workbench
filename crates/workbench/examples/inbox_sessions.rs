//! Reproduce a Durable Inbox implementation discrepancy from saved caller inputs.

use std::error::Error;

use matcher::{
    Assessment, Field, Policy, Projection, Recording, execute, recheck, replay_choice_regression,
    run_exhaustive_controls, run_generated_controls, run_guidance_controls,
    run_live_retry_controls, run_minimization_control, verify_with_frontier,
};
use model_workbench::{DEFAULT_WORK_LIMIT, FrontierStatus, SessionModel, prepare};
use model_workbench_conformance::{choices, deletions};
use receiver::{Command, Reply, Request, Variant};
use serde::Serialize;

#[path = "inbox_sessions/mapping_controls.rs"]
mod mapping_controls;
#[path = "inbox_sessions/matcher.rs"]
mod matcher;
#[path = "inbox_sessions/receiver.rs"]
mod receiver;
#[cfg(test)]
#[path = "inbox_sessions/tests.rs"]
mod tests;

const SOURCE: &str = include_str!("../../../examples/durable-inbox/durable_inbox.model");
const COMMANDS: &str = include_str!("inbox_sessions/crash-and-retry.json");
const PROPERTY: &str = "AtMostOnce";
const LIMIT: u64 = DEFAULT_WORK_LIMIT;

#[derive(Serialize)]
struct Case {
    name: &'static str,
    online: Assessment,
    offline: Assessment,
    recording: Recording,
}

fn compare_case(
    name: &'static str,
    scenario: Policy,
    projection: Projection,
    variant: Variant,
    commands: &[Command],
) -> Result<Case, Box<dyn Error>> {
    let document = prepare(SOURCE)?;
    let model = SessionModel::prepare(&document, scenario.scenario(), PROPERTY)?;
    let instance = model.bind(None, LIMIT)?;
    let (recording, online) = execute(&instance, projection, variant, commands, LIMIT)?;
    let saved = serde_json::to_vec(&recording)?;
    let decoded = serde_json::from_slice(&saved)?;
    if recording != decoded {
        return Err("saved recording changed its observations or receiver identity".into());
    }
    let offline = recheck(&instance, projection, &decoded, commands, LIMIT)?;
    let frontier = verify_with_frontier(&instance, projection, &decoded, commands, LIMIT)?;
    let agrees = match (&offline, frontier) {
        (Assessment::Matched, FrontierStatus::Compatible { step, .. }) => step == commands.len(),
        (Assessment::Mismatch { step, .. }, FrontierStatus::Mismatch { step: checked }) => {
            *step == checked
        }
        (Assessment::Unresolved { step }, FrontierStatus::Unresolved { step: checked }) => {
            *step == checked
        }
        _ => false,
    };
    if !agrees {
        return Err("deterministic and compatible-history matchers differ".into());
    }
    if online != offline {
        return Err("online and offline conformance differ".into());
    }
    Ok(Case {
        name,
        online,
        offline,
        recording,
    })
}

fn cases() -> Result<Vec<Case>, Box<dyn Error>> {
    let commands: Vec<Command> = serde_json::from_str(COMMANDS)?;
    let local_retry = [
        Command::Submit(Request::Second),
        Command::Deliver(Request::Second),
        Command::Deliver(Request::Second),
    ];
    let crash_between_writes = [
        Command::Submit(Request::Second),
        Command::Deliver(Request::Second),
        Command::Crash,
        Command::Recover,
        Command::Deliver(Request::Second),
        Command::PersistMarker(Request::Second),
    ];
    [
        (
            "repaired",
            Policy::Safe,
            Projection::EffectsAndReplies,
            Variant::Atomic,
            &commands[..],
        ),
        (
            "lost_marker",
            Policy::Safe,
            Projection::EffectsAndReplies,
            Variant::Volatile,
            &commands,
        ),
        (
            "lost_marker_durable_view",
            Policy::Safe,
            Projection::DurableMarkers,
            Variant::Volatile,
            &commands,
        ),
        (
            "same_process_retry",
            Policy::Safe,
            Projection::EffectsAndReplies,
            Variant::Volatile,
            &local_retry,
        ),
        (
            "split_against_atomic",
            Policy::Safe,
            Projection::DurableMarkers,
            Variant::Split,
            &crash_between_writes,
        ),
        (
            "split_against_split",
            Policy::Split,
            Projection::DurableMarkers,
            Variant::Split,
            &crash_between_writes,
        ),
    ]
    .into_iter()
    .map(|(name, policy, projection, variant, commands)| {
        compare_case(name, policy, projection, variant, commands)
    })
    .collect()
}

fn confirm_controls(cases: &[Case]) -> Result<(), Box<dyn Error>> {
    use Assessment::{Matched, Mismatch};
    let [repaired, lost, durable, same_process, split, split_model] = cases else {
        return Err("conformance case inventory differs".into());
    };
    if !matches!(repaired.online, Matched)
        || !matches!(
            lost.online,
            Mismatch {
                step: 5,
                field: Field::Applications,
                ..
            }
        )
        || !matches!(
            durable.online,
            Mismatch {
                step: 2,
                field: Field::Markers,
                ..
            }
        )
        || !matches!(same_process.online, Matched)
        || !matches!(
            split.online,
            Mismatch {
                step: 2,
                field: Field::Markers,
                ..
            }
        )
        || !matches!(split_model.online, Matched)
        || lost.recording.steps[4].observed.applications != [2, 0]
        || lost.recording.steps[4].reply != Reply::Applied(Request::First)
        || repaired.recording.steps[4].reply != Reply::Duplicate(Request::First)
        || repaired.recording.steps[6].observed.applications != [1, 1]
        || same_process.recording.steps[2].reply != Reply::Duplicate(Request::Second)
        || split_model.recording.steps[4].observed.applications != [0, 2]
    {
        return Err("a Durable Inbox conformance control disagreed".into());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (None, None) => {
            let cases = cases()?;
            println!("{}", serde_json::to_string_pretty(&cases)?);
            confirm_controls(&cases)
        }
        (Some("--observation-controls"), None) => {
            let controls = mapping_controls::run()?;
            println!("{}", serde_json::to_string_pretty(&controls)?);
            Ok(())
        }
        (Some("--generated-controls"), workers) if args.next().is_none() => {
            let workers = workers.as_deref().map(str::parse).transpose()?.unwrap_or(1);
            println!(
                "{}",
                serde_json::to_string_pretty(&run_generated_controls(workers)?)?
            );
            Ok(())
        }
        (Some("--exhaustive-controls"), None) => {
            println!("{}", serde_json::to_string_pretty(&run_exhaustive_controls()?)?);
            Ok(())
        }
        (Some("--minimization-control"), None) => {
            println!("{}", serde_json::to_string_pretty(&run_minimization_control()?)?);
            Ok(())
        }
        (Some("--guidance-controls"), None) => {
            println!("{}", serde_json::to_string_pretty(&run_guidance_controls()?)?);
            Ok(())
        }
        (Some("--live-retry-controls"), None) => {
            println!("{}", serde_json::to_string_pretty(&run_live_retry_controls()?)?);
            Ok(())
        }
        (Some("--replay-choice-regression"), Some(path)) if args.next().is_none() => {
            let report = replay_choice_regression(std::path::Path::new(&path))?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        _ => Err("usage: inbox_sessions [--observation-controls | --generated-controls [WORKERS] | --exhaustive-controls | --minimization-control | --guidance-controls | --live-retry-controls | --replay-choice-regression FILE]".into()),
    }
}
