//! Generate caller schedules and minimize a reproducible stale acknowledgment.
use std::error::Error;

use model_workbench::{
    CommandPlan, CompatiblePath, DiagnosticKind, FrontierCall, FrontierStatus, SessionError,
    SessionInstance, SessionModel, State, Value, prepare, state_field,
};
use serde::Serialize;
use serde_json::Value as Json;

use crate::{LIMIT, SOURCE, choices, deletions};

#[path = "campaign/capture.rs"]
mod capture;
pub(crate) use capture::UnresolvedCampaign;
use capture::capture;

#[path = "campaign/parallel.rs"]
mod parallel;
pub(super) use parallel::qualify_workers;

#[path = "campaign/saved.rs"]
mod saved;
pub(super) use saved::replay;

const FORMAT: &str = "model-workbench/replay-identity-campaign/v1";
const MAX_STEPS: usize = 16;
const REDUCED_STEPS: usize = 8;
const SEED_LIMIT: u64 = 64;
const ATTEMPT_LIMIT: usize = 256;
const STALE: &str = "receiveOriginalAck";
const READ: &str = "@stutter";
const MENU: &[&str] = &[
    "sendOriginalSecond",
    "requestReset",
    "acceptReset",
    "crash",
    "restart",
    "reconnect",
    "replayFirst",
    STALE,
    "confirmFirst",
    "replaySecond",
    "confirmSecond",
    READ,
];

#[derive(Serialize)]
struct Schedule<'a> {
    initial: &'a State,
    steps: Vec<Checkpoint<'a>>,
}

#[derive(Serialize)]
struct Checkpoint<'a> {
    action: &'a str,
    state: &'a State,
}

#[derive(Serialize)]
struct TrialReceipt {
    schedule: Json,
    model_source_sha256: String,
    scenario: String,
    property: String,
    instance: model_workbench::Instance,
    faulty: Json,
}

fn call(command: &str) -> FrontierCall {
    if command == READ {
        FrontierCall::Stutter
    } else {
        FrontierCall::named(command, [])
    }
}

fn atom(state: &State, field: &str, name: &str) -> bool {
    matches!(state_field(state, field), Some(Value::Atom(atom)) if atom.name == name)
}

fn target(path: &CompatiblePath) -> bool {
    path.steps.last().is_some_and(|step| {
        step.action == STALE
            && atom(&step.destination, "cursor", "Empty")
            && atom(&step.destination, "lastAck", "Rejected")
            && state_field(&step.destination, "recovered") == Some(&Value::Bool(true))
            && state_field(&step.destination, "earlyStale") == Some(&Value::Bool(true))
    })
}

fn generate(instance: &SessionInstance<'_>, seed: u64) -> Result<Vec<&'static str>, SessionError> {
    let mut random = seed;
    let mut commands = Vec::new();
    let mut frontier = instance
        .observation_frontier(LIMIT, 8, |_| Ok(Some(())))
        .map_err(|failure| failure.error)?;
    for _ in 0..MAX_STEPS {
        let mut enabled = Vec::new();
        for command in MENU {
            if frontier.command_enabled(&[call(command)])? {
                enabled.push(*command);
            }
        }
        if enabled.is_empty() {
            break;
        }
        let selected = enabled[choices::position(
            &mut random,
            enabled.len().try_into().expect("nonempty enabled menu"),
        )];
        commands.push(selected);
        let status = frontier.advance(&[call(selected)], |_, _, _, _| Ok(Some(())))?;
        match status {
            FrontierStatus::Compatible { .. } => {}
            FrontierStatus::Mismatch { .. } => {
                return Err(SessionError::Diagnostic(model_workbench::Diagnostic {
                    kind: DiagnosticKind::InvalidReplay,
                    message: "An enabled Replay Identity command had no compatible transition"
                        .into(),
                    span: None,
                }));
            }
            FrontierStatus::Unresolved { .. } => return Err(work_limit()),
        }
        if frontier.example_path().as_ref().is_some_and(target) {
            return Ok(commands);
        }
    }
    Ok(Vec::new())
}

fn work_limit() -> SessionError {
    SessionError::Diagnostic(model_workbench::Diagnostic {
        kind: DiagnosticKind::Cutoff,
        message: "Replay Identity campaign exhausted its work allowance".into(),
        span: None,
    })
}

fn rebuild(
    instance: &SessionInstance<'_>,
    commands: &[&str],
) -> Result<Option<CompatiblePath>, SessionError> {
    let mut frontier = instance
        .observation_frontier(LIMIT, 8, |_| Ok(Some(())))
        .map_err(|failure| failure.error)?;
    for command in commands {
        let calls = [call(command)];
        match frontier.plan_command(&calls)? {
            CommandPlan::Advanced => {}
            CommandPlan::Disabled => return Ok(None),
            CommandPlan::Cutoff => return Err(work_limit()),
        }
    }
    let path = frontier.example_path().filter(target);
    if let Some(path) = &path {
        instance.verify_compatible_path(path, LIMIT)?;
    }
    Ok(path)
}

fn schedule(path: &CompatiblePath) -> Result<Json, serde_json::Error> {
    serde_json::to_value(Schedule {
        initial: &path.initial,
        steps: path
            .steps
            .iter()
            .map(|step| Checkpoint {
                action: &step.action,
                state: &step.destination,
            })
            .collect(),
    })
}

fn expected_state(bindings: &Json) -> Option<Json> {
    let mut fields = serde_json::Map::new();
    for binding in bindings.as_array()? {
        let name = binding["name"].as_str()?;
        let data = &binding["value"];
        let value = match data["kind"].as_str()? {
            "bool" => Json::Bool(data["value"].as_bool()?),
            "atom" => Json::String(data["value"]["name"].as_str()?.to_owned()),
            _ => return None,
        };
        if fields.insert(name.to_owned(), value).is_some() {
            return None;
        }
    }
    Some(Json::Object(fields))
}

fn matches_capture(recording: &Json, schedule: &Json, faulty: bool) -> bool {
    let (Some(rows), Some(steps)) = (
        recording["history"].as_array(),
        schedule["steps"].as_array(),
    ) else {
        return false;
    };
    let (variant, disposition) = if faulty {
        ("unbound", "accepted")
    } else {
        ("bound", "rejected")
    };
    if recording["variant"] != variant
        || recording["matched"].as_bool() != Some(!faulty)
        || rows.len() != steps.len() + 1
        || steps.is_empty()
        || !saved::matches_lifecycle(recording)
    {
        return false;
    }
    for (index, row) in rows.iter().enumerate() {
        let step = index.checked_sub(1).and_then(|step| steps.get(step));
        let bindings = step.map_or(&schedule["initial"], |step| &step["state"]);
        let action = step.map_or(&Json::Null, |step| &step["action"]);
        let Some(mut observed) = expected_state(bindings) else {
            return false;
        };
        if row["position"].as_u64() != Some(index as u64)
            || row.get("action") != Some(action)
            || row["expected"] != observed
        {
            return false;
        }
        if index == steps.len() {
            let ack = &row["acknowledgment"];
            if action != STALE
                || observed["cursor"] != "Empty"
                || observed["lastAck"] != "Rejected"
                || ack["generation"] != "Original"
                || ack["position"] != "Second"
                || ack["disposition"] != disposition
            {
                return false;
            }
            if faulty {
                observed["cursor"] = Json::from("Second");
                observed["lastAck"] = Json::from("AcceptedStale");
            }
        }
        if row["observed"] != observed {
            return false;
        }
    }
    true
}

fn without_pids(mut recording: Json) -> Json {
    if let Some(rows) = recording["history"].as_array_mut() {
        for row in rows {
            if let Some(row) = row.as_object_mut() {
                row.remove("pid");
            }
        }
    }
    recording
}

fn trial(
    instance: &SessionInstance<'_>,
    commands: &[&str],
) -> Result<deletions::Trial<TrialReceipt, &'static str>, Box<dyn Error>> {
    use deletions::Trial;
    let path = match rebuild(instance, commands) {
        Ok(Some(path)) => path,
        Ok(None) => return Ok(Trial::Rejected),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff => {
            return Ok(Trial::Unresolved("work_limit"));
        }
        Err(error) => return Err(error.into()),
    };
    let schedule = schedule(&path)?;
    let faulty = match capture(&schedule, "unbound") {
        Ok(capture) => capture,
        Err(error) if error.is::<UnresolvedCampaign>() => {
            return Ok(Trial::Unresolved("process_limit"));
        }
        Err(error) => return Err(error),
    };
    if !matches_capture(&faulty, &schedule, true) {
        return Err(
            "faulty receiver evidence differs from the stale acknowledgment schedule".into(),
        );
    }
    let repeated = match capture(&schedule, "unbound") {
        Ok(capture) => capture,
        Err(error) if error.is::<UnresolvedCampaign>() => {
            return Ok(Trial::Unresolved("process_limit"));
        }
        Err(error) => return Err(error),
    };
    if !matches_capture(&repeated, &schedule, true)
        || without_pids(repeated) != without_pids(faulty.clone())
    {
        return Ok(Trial::Unresolved("not_reproducible"));
    }
    Ok(Trial::SameFailure(TrialReceipt {
        schedule,
        model_source_sha256: path.source_sha256,
        scenario: path.scenario,
        property: path.property,
        instance: path.instance,
        faulty,
    }))
}

pub(crate) fn run(revision: &str) -> Result<(), Box<dyn Error>> {
    let document = prepare(SOURCE)?;
    let model = SessionModel::prepare(&document, "Bound", "CursorWithinReplay")?;
    let instance = model.bind(None, LIMIT)?;
    for seed in 0..SEED_LIMIT {
        let commands = generate(&instance, seed)?;
        if !commands.contains(&READ) {
            continue;
        }
        let original = match trial(&instance, &commands)? {
            deletions::Trial::SameFailure(original) => original,
            deletions::Trial::Rejected => {
                return Err("generated stale acknowledgment did not reproduce".into());
            }
            deletions::Trial::Unresolved(reason) => {
                return Err(UnresolvedCampaign(reason).into());
            }
        };
        let reduced = deletions::reduce(&commands, ATTEMPT_LIMIT, |candidate| {
            trial(&instance, candidate)
        })?;
        match reduced.stop {
            deletions::Stop::NoFurtherDeletion => {}
            deletions::Stop::AttemptLimit => return Err(UnresolvedCampaign("attempt_limit").into()),
            deletions::Stop::Unresolved(reason) => return Err(UnresolvedCampaign(reason).into()),
        }
        let (minimal, reduced_receipt) = reduced.reduced.ok_or("no stale failure reduction")?;
        if minimal.len() != REDUCED_STEPS || minimal.contains(&READ) {
            return Err("unexpected reduced stale-acknowledgment schedule".into());
        }
        let original_repair = capture(&original.schedule, "bound")?;
        let reduced_repair = capture(&reduced_receipt.schedule, "bound")?;
        if !matches_capture(&original_repair, &original.schedule, false)
            || !matches_capture(&reduced_repair, &reduced_receipt.schedule, false)
        {
            return Err("the repaired receiver evidence differs from the model schedule".into());
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema": FORMAT,
                "revision": revision,
                "seed": seed,
                "attempts": reduced.attempts,
                "original_commands": commands,
                "minimized_commands": minimal,
                "original": original,
                "minimized": reduced_receipt,
                "original_repair": original_repair,
                "minimized_repair": reduced_repair,
            }))?
        );
        return Ok(());
    }
    Err("no seeded campaign reproduced a reducible stale acknowledgment".into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn seed_three_reproduces_the_model_schedule_and_reduction() {
        let document = prepare(SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Bound", "CursorWithinReplay").unwrap();
        let instance = model.bind(None, LIMIT).unwrap();
        let expected = [
            "sendOriginalSecond",
            READ,
            READ,
            READ,
            "requestReset",
            READ,
            "acceptReset",
            "crash",
            "restart",
            "reconnect",
            "replayFirst",
            STALE,
        ];
        let commands = generate(&instance, 3).unwrap();
        assert_eq!(commands, expected);
        assert_eq!(generate(&instance, 3).unwrap(), expected);
        let original = rebuild(&instance, &commands).unwrap().unwrap();
        assert_eq!(original.steps.len(), 12);

        let result = deletions::reduce(&commands, ATTEMPT_LIMIT, |candidate| {
            let trial = rebuild(&instance, candidate)?.map_or(
                deletions::Trial::<_, ()>::Rejected,
                deletions::Trial::SameFailure,
            );
            Ok::<_, SessionError>(trial)
        })
        .unwrap();
        assert_eq!(result.stop, deletions::Stop::NoFurtherDeletion);
        assert_eq!(result.attempts, 122);
        let (reduced, path) = result.reduced.unwrap();
        assert_eq!(
            reduced,
            expected
                .into_iter()
                .filter(|command| *command != READ)
                .collect::<Vec<_>>()
        );
        assert_eq!(path.steps.len(), 8);
        assert!(target(&path));

        // Search the original order, including candidates the deletion pass skipped.
        // The process-backed campaign separately verifies this command list on
        // both receivers. The certificate is scoped to the selected model path.
        use model_workbench_conformance::subsequences::{Outcome, shortest};
        let checked = shortest(&commands, 1 << commands.len(), |candidate| {
            let trial = rebuild(&instance, candidate)?.map_or(
                deletions::Trial::<_, ()>::Rejected,
                deletions::Trial::SameFailure,
            );
            Ok::<_, SessionError>(trial)
        })
        .unwrap();
        assert_eq!(checked.attempts, 3_631);
        let Outcome::Shortest {
            commands: shortest,
            positions,
            evidence,
        } = checked.outcome
        else {
            panic!("the source schedule did not certify a shortest stale acknowledgment");
        };
        assert_eq!(positions, [0, 4, 6, 7, 8, 9, 10, 11]);
        assert_eq!(shortest, reduced);
        assert_eq!(schedule(&evidence).unwrap(), schedule(&path).unwrap());
    }

    #[test]
    fn rejects_incomplete_or_reordered_repair_evidence() {
        let state = json!({"cursor": "Empty", "lastAck": "Rejected"});
        let bindings = json!([
            {"name":"cursor","value":{"kind":"atom","value":{"sort":"Position","name":"Empty"}}},
            {"name":"lastAck","value":{"kind":"atom","value":{"sort":"Ack","name":"Rejected"}}},
        ]);
        let schedule = json!({
            "initial": bindings,
            "steps": [{"action": STALE, "state": bindings}],
        });
        let repaired = json!({
            "variant": "bound", "matched": true, "next_after_case": null,
            "history": [
                {"position":0,"action":null,"expected":state,"observed":state,
                 "pid":101,"exitcode":null,"acknowledgment":null},
                {"position":1,"action":STALE,"expected":state,"observed":state,"pid":101,"exitcode":null,
                "acknowledgment":{"generation":"Original","position":"Second","disposition":"rejected"}},
            ],
        });
        assert!(matches_capture(&repaired, &schedule, false));
        assert!(!matches_capture(
            &json!({"matched": true}),
            &schedule,
            false
        ));
        let mut missing_pid = repaired.clone();
        missing_pid["history"][0]
            .as_object_mut()
            .unwrap()
            .remove("pid");
        assert_eq!(
            without_pids(missing_pid.clone()),
            without_pids(repaired.clone())
        );
        assert!(!matches_capture(&missing_pid, &schedule, false));
        let mut reordered = repaired.clone();
        reordered["history"].as_array_mut().unwrap().swap(0, 1);
        assert!(!matches_capture(&reordered, &schedule, false));
        let mut changed = repaired;
        changed["history"][0]["expected"]["cursor"] = json!("First");
        changed["history"][0]["observed"]["cursor"] = json!("First");
        assert!(!matches_capture(&changed, &schedule, false));
    }
}
