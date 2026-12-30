use super::response::run_wire;
use super::*;

#[test]
fn recording_command_can_complete_across_split_writes() {
    use model_workbench_protocol::recording::operations::{
        OperationRecordingCheck, OperationRecordingOutcome,
    };
    use model_workbench_protocol::recording::{RecordingCompletion, RecordingStop};

    let dir = tempfile::tempdir().unwrap();
    let mut mapping = split_operation_mapping();
    let execute = |mapping: &Value, completion: RecordingCompletion, extra: &[&str]| {
        let bytes = serde_json::to_vec(mapping).unwrap();
        let mut recording = split_recording(&bytes);
        recording["completion"] = json!(completion);
        write_inputs(
            dir.path(),
            SOURCE,
            &bytes,
            &serde_json::to_vec(&recording).unwrap(),
        );
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .current_dir(dir.path())
            .args([
                "check-recording",
                "inbox.model",
                "--scenario",
                "Split",
                "--operation-mapping",
                "mapping.json",
                "--recording",
                "recording.json",
            ])
            .args(extra)
            .output()
            .unwrap()
    };
    let output = execute(&mapping, RecordingCompletion::Complete, &["--json"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let generator: SchemaGenerator = SchemaSettings::draft2020_12().into_generator();
    let mapping_schema = serde_json::to_value(
        generator.into_root_schema_for::<model_workbench_protocol::recording::operations::OperationMapping>(),
    ).unwrap();
    assert!(
        jsonschema::validator_for(&mapping_schema)
            .unwrap()
            .is_valid(&mapping)
    );
    let generator: SchemaGenerator = SchemaSettings::draft2020_12().into_generator();
    let report_schema =
        serde_json::to_value(generator.into_root_schema_for::<OperationRecordingCheck>()).unwrap();
    let wire = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        jsonschema::validator_for(&report_schema)
            .unwrap()
            .is_valid(&wire)
    );
    let report = OperationRecordingCheck::decode(&output.stdout).unwrap();
    let OperationRecordingOutcome::Matched { path, command_ends } = report.result else {
        panic!("{report:?}");
    };
    assert_eq!(command_ends, [1, 3]);
    assert_eq!(
        path.steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        ["submit", "apply", "recordMarker"]
    );

    let interrupted = execute(&mapping, RecordingCompletion::Interrupted, &["--json"]);
    assert_eq!(interrupted.status.code(), Some(3), "{interrupted:?}");
    let report = OperationRecordingCheck::decode(&interrupted.stdout).unwrap();
    assert_eq!(report.completion, RecordingCompletion::Interrupted);
    assert!(matches!(
        report.result,
        OperationRecordingOutcome::Unresolved {
            step: 3,
            reason: RecordingStop::Interrupted,
        }
    ));

    mapping["operations"][0]["internal_steps"] = json!(0);
    let cutoff = execute(&mapping, RecordingCompletion::Interrupted, &["--json"]);
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    assert!(matches!(
        OperationRecordingCheck::decode(&cutoff.stdout)
            .unwrap()
            .result,
        OperationRecordingOutcome::Unresolved {
            step: 2,
            reason: RecordingStop::Budget,
        }
    ));
    let conflict = execute(
        &mapping,
        RecordingCompletion::Complete,
        &["--mapping", "mapping.json"],
    );
    assert_eq!(conflict.status.code(), Some(2), "{conflict:?}");
}

fn split_operation_mapping() -> Value {
    let mut base = mapping();
    base["commands"][1]["alternatives"] = json!([alternative("apply", "applied", true)]);
    json!({
        "schema": "model-workbench/operation-mapping/v1",
        "observations": base,
        "operations": [{
            "command": "deliver",
            "internal": [{"action": "recordMarker", "arguments": [{"parameter": "r", "input": "request"}]}],
            "internal_steps": 1,
            "complete_when": [arg("pending", atom("Write", "Idle"))]
        }]
    })
}

fn split_recording(mapping: &[u8]) -> Value {
    let mut recording = recording(mapping);
    recording["scenario"] = json!("Split");
    recording["instance"]["bindings"] = json!([arg("policy", atom("Policy", "EffectFirst"))]);
    recording["steps"].as_array_mut().unwrap().truncate(2);
    recording
}

#[test]
fn observes_internal_states_and_replays_a_pending_response_on_an_operation_path() {
    use model_workbench::{DEFAULT_WORK_LIMIT, ReplayOptions, check_operation_recording, prepare};

    let source = SOURCE.replacen(
        "  scenario Split",
        r#"  temporal MarkerAfterEffect = all r in Request:
    always((pending == AwaitingMarker(r)) implies eventually(r in inbox))
  temporal AcknowledgeAfterEffect = all r in Request:
    always((pending == AwaitingMarker(r)) implies eventually(r in acknowledged))
  check MarkerAfterEffect in Split
  check AcknowledgeAfterEffect in Split
  scenario Split"#,
        1,
    );
    let document = prepare(&source).unwrap();
    let mapping = bytes(&split_operation_mapping());
    let mut recording = split_recording(&mapping);
    recording["source_sha256"] = json!(digest(source.as_bytes()));
    let checked = check_operation_recording(
        &document,
        "Split",
        &mapping,
        &bytes(&recording),
        DEFAULT_WORK_LIMIT,
    )
    .unwrap();
    let saved = serde_json::to_string(&checked).unwrap();
    let mut request = json!({
        "operation":"recording_response",
        "source": source,
        "recording_report": saved,
        "property": "MarkerAfterEffect",
        "grounding": [arg("r", atom("Request", "Second"))],
        "work_limit": DEFAULT_WORK_LIMIT.to_string()
    });
    let observed = run_wire(&request);
    assert_eq!(observed["ok"], true, "{observed}");
    let report = &observed["report"];
    assert_eq!(report["recording_report_sha256"], digest(saved.as_bytes()));
    assert_eq!(report["observed_states"], 4);
    assert_eq!(
        report["obligations"],
        json!([{"triggered_at":2, "responded_at":3}])
    );
    let exact = total(report, &["setup_work", "replay_work", "observation_work"]);
    request["work_limit"] = json!(exact.to_string());
    assert_eq!(run_wire(&request), observed);
    request["work_limit"] = json!((exact - 1).to_string());
    let partial = run_wire(&request);
    assert_eq!(partial["report"]["cutoff"], true, "{partial}");
    assert_eq!(
        partial["report"]["obligations"],
        json!([{"triggered_at":2, "responded_at":null}])
    );

    request["operation"] = json!("recording_continuation");
    request["property"] = json!("AcknowledgeAfterEffect");
    request["trigger"] = json!(2);
    request["work_limit"] = json!(DEFAULT_WORK_LIMIT.to_string());
    let continued = run_wire(&request);
    assert_eq!(continued["ok"], true, "{continued}");
    let report = &continued["report"];
    assert_eq!(report["outcome"]["status"], "fair_failure");
    let trace = report["outcome"]["trace"].as_str().unwrap();
    let replay = model_workbench::replay_with_options(
        &document,
        trace.as_bytes(),
        &ReplayOptions::default(),
    )
    .unwrap();
    let model_workbench_protocol::recording::operations::OperationRecordingOutcome::Matched {
        path,
        ..
    } = &checked.result
    else {
        panic!("expected modeled operation path");
    };
    assert!(replay.witness.steps.starts_with(&path.steps));
    assert_eq!(replay.lasso.unwrap().trigger, 2);
    let exact = total(report, &["setup_work", "continuation_work"]);
    request["work_limit"] = json!(exact.to_string());
    assert_eq!(run_wire(&request), continued);
    request["work_limit"] = json!((exact - 1).to_string());
    assert_eq!(run_wire(&request)["report"]["outcome"]["status"], "cutoff");

    request["work_limit"] = json!(DEFAULT_WORK_LIMIT.to_string());
    let mut altered = serde_json::to_value(&checked).unwrap();
    altered["result"]["path"]["steps"][1]["destination"] =
        altered["result"]["path"]["steps"][0]["destination"].clone();
    request["recording_report"] = json!(altered.to_string());
    let rejected = run_wire(&request);
    assert_eq!(rejected["error"]["kind"], "invalid_replay", "{rejected}");
}

fn total(report: &Value, phases: &[&str]) -> u64 {
    phases
        .iter()
        .map(|phase| report[*phase].as_str().unwrap().parse::<u64>().unwrap())
        .sum()
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}
