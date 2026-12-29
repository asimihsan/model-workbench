//! Rebuild a saved failure before dispatching commands to two fresh receivers.
use std::error::Error;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::evidence::digest;
use model_workbench_protocol::strict_json::Strict;
use serde::{Deserialize, Serialize};

use super::{
    FORMAT, Json, LIMIT, MENU, READ, REDUCED_STEPS, SOURCE, STALE, SessionInstance, SessionModel,
    capture, matches_capture, prepare, rebuild, schedule, without_pids,
};

const MAX_BYTES: u64 = 256 * 1024;

#[derive(Deserialize)]
struct SavedCampaign {
    schema: String,
    revision: String,
    minimized_commands: Vec<String>,
    minimized: SavedTrial,
    minimized_repair: Json,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedTrial {
    schedule: Json,
    model_source_sha256: String,
    scenario: String,
    property: String,
    instance: model_workbench::Instance,
    faulty: Json,
}

#[derive(Serialize)]
struct Regression {
    schema: &'static str,
    campaign_sha256: String,
    campaign_revision: String,
    model_source_sha256: String,
    commands: Vec<String>,
    first_mismatch: usize,
    faulty: Json,
    repaired: Json,
}

pub(crate) fn replay(path: &Path) -> Result<(), Box<dyn Error>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    let document = prepare(SOURCE)?;
    let model = SessionModel::prepare(&document, "Bound", "CursorWithinReplay")?;
    let instance = model.bind(None, LIMIT)?;
    let result = verify_and_rerun(&instance, &bytes, capture)?;
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}

fn verify_and_rerun(
    instance: &SessionInstance<'_>,
    bytes: &[u8],
    mut receiver: impl FnMut(&Json, &str) -> Result<Json, Box<dyn Error>>,
) -> Result<Regression, Box<dyn Error>> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("saved campaign exceeds the input size limit".into());
    }
    let Strict(input) = serde_json::from_slice(bytes)?;
    let saved: SavedCampaign = serde_json::from_value(input)?;
    if saved.schema != FORMAT
        || saved.revision.len() != 40
        || !saved
            .revision
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || saved.minimized_commands.len() != REDUCED_STEPS
        || saved
            .minimized_commands
            .iter()
            .any(|command| command == READ || !MENU.contains(&command.as_str()))
    {
        return Err("unsupported campaign format, revision, or command list".into());
    }
    let commands: Vec<_> = saved
        .minimized_commands
        .iter()
        .map(String::as_str)
        .collect();
    let path = rebuild(instance, &commands)?
        .ok_or("saved commands do not reach the stale acknowledgment")?;
    let expected = schedule(&path)?;
    let trial = saved.minimized;
    if trial.model_source_sha256 != path.source_sha256
        || trial.scenario != path.scenario
        || trial.property != path.property
        || trial.instance != path.instance
        || trial.schedule != expected
    {
        return Err("saved model identity or schedule differs from the rebuilt path".into());
    }
    let check = |observations: &Json, faulty| matches_capture(observations, &expected, faulty);
    if !check(&trial.faulty, true) || !check(&saved.minimized_repair, false) {
        return Err("saved observations disagree with the selected failure or repair".into());
    }

    let faulty = receiver(&expected, "unbound")?;
    let repaired = receiver(&expected, "bound")?;
    if !check(&faulty, true)
        || !check(&repaired, false)
        || without_pids(faulty.clone()) != without_pids(trial.faulty)
        || without_pids(repaired.clone()) != without_pids(saved.minimized_repair)
    {
        return Err("fresh receiver observations differ from the saved regression".into());
    }
    Ok(Regression {
        schema: "model-workbench/replay-identity-regression/v1",
        campaign_sha256: digest(bytes),
        campaign_revision: saved.revision,
        model_source_sha256: path.source_sha256,
        first_mismatch: commands.len(),
        commands: saved.minimized_commands,
        faulty,
        repaired,
    })
}

pub(super) fn matches_lifecycle(capture: &Json) -> bool {
    let Some(rows) = capture["history"].as_array() else {
        return false;
    };
    if capture.get("next_after_case") != Some(&Json::Null) {
        return false;
    }
    let mut previous_pid = None;
    let mut down = false;
    for row in rows {
        let Some(pid) = row["pid"].as_u64().filter(|pid| *pid > 0) else {
            return false;
        };
        let action = row["action"].as_str();
        match action {
            Some("crash") if !down => down = true,
            Some("restart") if down => down = false,
            Some("crash" | "restart") => return false,
            _ => {}
        }
        let expected_exit = if down { Json::from(-9) } else { Json::Null };
        if previous_pid.is_some_and(|previous| (pid != previous) != (action == Some("restart")))
            || row.get("exitcode") != Some(&expected_exit)
            || (action != Some(STALE) && row.get("acknowledgment") != Some(&Json::Null))
        {
            return false;
        }
        previous_pid = Some(pid);
    }
    true
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::campaign::generate;

    #[test]
    fn reads_between_a_crash_and_restart_retain_the_terminal_status() {
        for reads in [1, 2] {
            let mut history = vec![
                json!({"action":null, "exitcode":null, "pid":13, "acknowledgment":null}),
                json!({"action":"crash", "exitcode":-9, "pid":13, "acknowledgment":null}),
            ];
            history.extend(
                (0..reads).map(
                    |_| json!({"action":READ, "exitcode":-9, "pid":13, "acknowledgment":null}),
                ),
            );
            history.push(
                json!({"action":"restart", "exitcode":null, "pid":21, "acknowledgment":null}),
            );
            let observed = json!({"next_after_case": null, "history": history});
            assert!(matches_lifecycle(&observed));
            let mut missing_status = observed.clone();
            missing_status["history"][2]["exitcode"] = Json::Null;
            assert!(!matches_lifecycle(&missing_status));
            let mut wrong_pid = observed;
            wrong_pid["history"][2]["pid"] = json!(21);
            assert!(!matches_lifecycle(&wrong_pid));
        }
    }

    #[test]
    fn rebinding_or_changing_saved_evidence_cannot_dispatch_the_receivers() {
        let document = prepare(SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Bound", "CursorWithinReplay").unwrap();
        let instance = model.bind(None, LIMIT).unwrap();
        let commands: Vec<_> = generate(&instance, 3)
            .unwrap()
            .into_iter()
            .filter(|command| *command != READ)
            .collect();
        let path = rebuild(&instance, &commands).unwrap().unwrap();
        let sample = json!({
            "schema": FORMAT,
            "revision": "a".repeat(40),
            "minimized_commands": commands,
            "minimized": {
                "schedule": schedule(&path).unwrap(),
                "model_source_sha256": path.source_sha256,
                "scenario": path.scenario,
                "property": path.property,
                "instance": path.instance,
                "faulty": {},
            },
            "minimized_repair": {},
        });
        for (pointer, replacement, message) in [
            (
                "/minimized/scenario",
                json!("Unbound"),
                "differs from the rebuilt path",
            ),
            (
                "/minimized/model_source_sha256",
                json!("b".repeat(64)),
                "differs from the rebuilt path",
            ),
            (
                "/minimized/schedule/steps/0/action",
                json!("restart"),
                "differs from the rebuilt path",
            ),
            (
                "/minimized_commands/0",
                json!("restart"),
                "do not reach the stale acknowledgment",
            ),
            (
                "/minimized_commands",
                json!(generate(&instance, 3).unwrap()),
                "unsupported campaign format",
            ),
            (
                "/minimized_commands/1",
                json!(READ),
                "unsupported campaign format",
            ),
            (
                "/minimized/faulty",
                json!({"matched": true}),
                "disagree with the selected failure",
            ),
        ] {
            let mut input = sample.clone();
            *input.pointer_mut(pointer).unwrap() = replacement;
            let error =
                verify_and_rerun(&instance, &serde_json::to_vec(&input).unwrap(), |_, _| {
                    panic!("invalid saved campaign dispatched a receiver")
                })
                .err()
                .expect("invalid saved campaign was accepted");
            assert!(error.to_string().contains(message), "{error}");
        }
    }

    #[test]
    fn lifecycle_must_preserve_the_crashed_and_restarted_processes() {
        let observed = json!({
            "next_after_case": null,
            "history": [
                {"action": null, "pid": 10, "exitcode": null, "acknowledgment": null},
                {"action": "crash", "pid": 10, "exitcode": -9, "acknowledgment": null},
                {"action": "restart", "pid": 11, "exitcode": null, "acknowledgment": null},
                {"action": STALE, "pid": 11, "exitcode": null, "acknowledgment": {"disposition": "rejected"}},
            ],
        });
        assert!(matches_lifecycle(&observed));
        for (pointer, replacement) in [
            ("/history/0/pid", Json::Null),
            ("/history/2/pid", json!(10)),
            ("/history/1/exitcode", json!(0)),
            (
                "/history/0/acknowledgment",
                json!({"disposition": "rejected"}),
            ),
            ("/next_after_case", json!(["end"])),
        ] {
            let mut altered = observed.clone();
            *altered.pointer_mut(pointer).unwrap() = replacement;
            assert!(!matches_lifecycle(&altered), "accepted {pointer}");
        }
    }
}
