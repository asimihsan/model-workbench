use super::*;
use serde_json::{Value, json};

fn pair(source: &str, completion: &str, outcome: Value) -> (String, Value) {
    let mut identity = json!({
        "source_sha256": sha256(source.as_bytes()),
        "scenario": "S",
        "property": "Safe",
        "instance": {"scope": {}, "bindings": []},
        "implementation_revision": "example-v1",
        "mapping_revision": "inbox-v1",
        "mapping_sha256": "a".repeat(64),
        "completion": completion,
    });
    let mut recording = identity.clone();
    recording["schema"] = json!("model-workbench/recording/v1");
    recording["initial"] = json!([]);
    recording["steps"] = json!([{
        "command": "deliver",
        "arguments": [],
        "reply": "applied",
        "destination": [],
    }]);
    let recording = recording.to_string();
    identity["schema"] = json!("model-workbench/recording-check/v1");
    identity["recording_sha256"] = json!(sha256(recording.as_bytes()));
    identity["work"] = json!("7");
    identity["work_limit"] = json!("10");
    identity["result"] = outcome;
    (recording, identity)
}

#[test]
fn mismatch_binds_exact_source_recording_and_observed_step() {
    let source = "// résumé\r\n";
    let (recording, mut report) = pair(
        source,
        "complete",
        json!({
            "status": "mismatch",
            "step": 1,
            "observed": {"command": "deliver", "arguments": [], "reply": "applied", "fields": []},
            "expected_examples": [{"action": "deliver", "reply": "duplicate", "fields": []}],
        }),
    );
    let view = RecordingInvestigation::read(source, &recording, &report.to_string()).unwrap();
    assert!(view.matches_source(source));
    assert!(!view.matches_source("// résumé\n"));
    assert_eq!(view.recording.scenario, "S");
    assert_eq!(view.recording.property, "Safe");
    assert_eq!(view.recording.implementation_revision, "example-v1");
    assert_eq!(view.recording.mapping_revision, "inbox-v1");
    assert_eq!(view.recording.mapping_sha256, "a".repeat(64));
    assert_eq!(view.recording.initial, Some(vec![]));
    let Outcome::Mismatch {
        step,
        expected_examples,
        ..
    } = view.outcome
    else {
        panic!("expected mismatch");
    };
    assert_eq!(step, 1);
    assert_eq!(expected_examples[0].action.as_deref(), Some("deliver"));
    assert_eq!(expected_examples[0].reply.as_deref(), Some("duplicate"));
    assert_eq!(expected_examples[0].fields, []);

    assert!(
        RecordingInvestigation::read(source, &format!("{recording}\n"), &report.to_string())
            .is_err()
    );
    report["result"]["observed"]["reply"] = json!("duplicate");
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
    report["result"]["observed"]["reply"] = json!("applied");
    report["result"]["step"] = json!(2);
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
}

#[test]
fn mismatch_prefixes_preserve_observations_and_require_a_new_report() {
    let source = "model X {}";
    let (original, mut report) = pair(
        source,
        "interrupted",
        json!({
            "status": "mismatch",
            "step": 1,
            "observed": {"command": "deliver", "arguments": [], "reply": "applied", "fields": []},
            "expected_examples": [],
        }),
    );
    let mut original: Value = serde_json::from_str(&original).unwrap();
    original["steps"].as_array_mut().unwrap().push(json!({
        "command": "recover", "arguments": [], "reply": null, "destination": null,
    }));
    let original = original.to_string();
    report["recording_sha256"] = json!(sha256(original.as_bytes()));
    let report = report.to_string();
    let view = RecordingInvestigation::read(source, &original, &report).unwrap();
    for (before, steps) in [(true, 0), (false, 1)] {
        let (name, bytes) = view.mismatch_prefix(before).unwrap();
        assert!(name.ends_with(&format!("-through-{steps}.json")));
        let mut expected = view.recording.clone();
        expected.steps.truncate(steps);
        expected.completion = RecordingCompletion::Complete;
        assert_eq!(
            serde_json::from_str::<Value>(&bytes).unwrap(),
            serde_json::to_value(expected).unwrap(),
        );
        assert!(RecordingInvestigation::read(source, &bytes, &report).is_err());
    }
    assert!(view.observed_prefix(2).is_err());
    assert!(view.observed_prefix(3).is_err());
    assert_eq!(view.recording.steps.len(), 2);
    assert_eq!(view.recording.completion, RecordingCompletion::Interrupted);
}

#[test]
fn recording_pin_requires_a_current_source_and_declared_check() {
    use crate::state::{AppState, Description, Inputs, Query};
    use model_workbench_protocol::configuration::ConfigurationArtifact;

    let source = "model X {}";
    let (recording, report) = pair(
        source,
        "complete",
        json!({"status":"mismatch","step":1,
            "observed":{"command":"deliver","arguments":[],"reply":"applied","fields":[]},
            "expected_examples":[]}),
    );
    let view = RecordingInvestigation::read(source, &recording, &report.to_string()).unwrap();
    let mut state = AppState {
        inputs: Inputs {
            source: source.into(),
            ..Inputs::default()
        },
        ..AppState::default()
    };
    assert!(view.configuration_for(&state).is_err());
    state.description = Some(Description {
        variables: Vec::new(),
        fairness_groups: vec![],
        model: "X".into(),
        queries: vec![Query {
            expectation: None,
            scenario: "S".into(),
            property: "Safe".into(),
            kind: "invariant".into(),
        }],
    });
    let artifact = view.configuration_for(&state).unwrap();
    let config: ConfigurationArtifact = serde_json::from_str(&artifact.text).unwrap();
    assert_eq!(config.version, 1);
    assert_eq!(config.payload.model, "X");
    assert_eq!(config.payload.source_sha256, sha256(source.as_bytes()));
    assert_eq!(config.payload.origin_scenario, "S");
    assert_eq!(config.payload.instance, view.recording.instance);
    assert_eq!(
        config.sha256,
        sha256(&serde_json::to_vec(&config.payload).unwrap())
    );
    state.description.as_mut().unwrap().queries[0].kind = "reachable".into();
    assert!(view.configuration_for(&state).is_err());
    state.description.as_mut().unwrap().queries[0].kind = "invariant".into();
    state.busy = true;
    assert!(view.configuration_for(&state).is_err());
    state.busy = false;
    state.inputs.source.push('\n');
    assert!(view.configuration_for(&state).is_err());
}

#[test]
fn matched_report_requires_a_complete_recording_and_well_shaped_path() {
    let source = "model X {}";
    let (original, mut report) = pair(
        source,
        "complete",
        json!({
            "status": "matched",
            "steps": 1,
            "path": {"initial": [], "steps": [{"action": "deliver", "arguments": [], "destination": []}]},
        }),
    );
    assert!(RecordingInvestigation::read(source, &original, &report.to_string()).is_ok());
    let mut changed: Value = serde_json::from_str(&original).unwrap();
    changed["steps"][0]["reply"] = Value::Null;
    let missing_reply = changed.to_string();
    report["recording_sha256"] = json!(sha256(missing_reply.as_bytes()));
    assert!(RecordingInvestigation::read(source, &missing_reply, &report.to_string()).is_err());

    let mut changed: Value = serde_json::from_str(&original).unwrap();
    changed["initial"] = Value::Null;
    let missing_initial = changed.to_string();
    report["recording_sha256"] = json!(sha256(missing_initial.as_bytes()));
    assert!(RecordingInvestigation::read(source, &missing_initial, &report.to_string()).is_err());

    report["recording_sha256"] = json!(sha256(original.as_bytes()));
    report["result"]["path"]["steps"][0] = Value::Null;
    assert!(RecordingInvestigation::read(source, &original, &report.to_string()).is_err());
}

#[test]
fn a_saved_model_path_must_agree_with_observed_fields() {
    let source = "model X {}";
    let (recording, mut report) = pair(
        source,
        "complete",
        json!({
            "status": "matched",
            "steps": 1,
            "path": {"initial": [], "steps": [
                {"action": "differentModeledName", "arguments": [], "destination": []}
            ]},
        }),
    );
    let mut recording: Value = serde_json::from_str(&recording).unwrap();
    let ready = json!([{"name": "ready", "value": {"kind": "bool", "value": true}}]);
    recording["steps"][0]["destination"] = ready.clone();
    let recording = recording.to_string();
    report["recording_sha256"] = json!(sha256(recording.as_bytes()));
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
    report["result"]["path"]["steps"][0]["destination"] = ready.clone();
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_ok());
    report["result"]["path"]["steps"][0]["destination"]
        .as_array_mut()
        .unwrap()
        .insert(
            0,
            json!({"name": "ready", "value": {"kind": "bool", "value": false}}),
        );
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
}

#[test]
fn interrupted_capture_has_no_command_at_its_final_position() {
    let source = "model X {}";
    let (recording, mut report) = pair(
        source,
        "interrupted",
        json!({
            "status": "unresolved", "step": 2, "reason": "interrupted",
        }),
    );
    let view = RecordingInvestigation::read(source, &recording, &report.to_string()).unwrap();
    assert!(matches!(
        view.outcome,
        Outcome::Unresolved {
            step: 2,
            reason: Stop::Interrupted
        }
    ));
    assert_eq!(view.recording.steps.len(), 1);

    report["result"]["reason"] = json!("budget");
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
    report["result"]["step"] = json!(1);
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_ok());
    report["work"] = json!("11");
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
}

#[test]
fn operation_recording_binds_observations_to_terminal_modeled_steps() {
    let source = "model X {}";
    let field = |value| json!({"name": "ready", "value": {"kind": "bool", "value": value}});
    let (recording, mut report) = pair(
        source,
        "complete",
        json!({
            "status": "matched",
            "command_ends": [2],
            "path": {
                "initial": [],
                "steps": [
                    {"action": "apply", "arguments": [], "destination": [field(false)]},
                    {"action": "recordMarker", "arguments": [], "destination": [field(true)]}
                ]
            }
        }),
    );
    let mut input: Value = serde_json::from_str(&recording).unwrap();
    input["steps"][0]["destination"] = json!([field(true)]);
    let recording = input.to_string();
    report["schema"] = json!("model-workbench/operation-recording-check/v1");
    report["recording_sha256"] = json!(sha256(recording.as_bytes()));
    let view = RecordingInvestigation::read(source, &recording, &report.to_string()).unwrap();
    assert!(view.uses_operation_mapping);
    assert!(view.modeled_steps(0).is_empty());
    assert!(view.modeled_steps(2).is_empty());
    let actions = view
        .modeled_steps(1)
        .iter()
        .map(|step| step.action.as_str())
        .collect::<Vec<_>>();
    assert_eq!(actions, ["apply", "recordMarker"]);
    // Both paths have valid structural boundaries. Ending the command after
    // apply would bind it to the wrong observation and invent a second command.
    report["result"]["command_ends"] = json!([1, 2]);
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
    report["result"]["command_ends"] = json!([2]);
    report["result"]["path"]["steps"][1]["destination"] = json!([field(false)]);
    assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
}
