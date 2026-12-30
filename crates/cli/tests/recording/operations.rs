use super::*;

#[test]
fn recording_command_can_complete_across_split_writes() {
    use model_workbench_protocol::recording::operations::{
        OperationRecordingCheck, OperationRecordingOutcome,
    };
    use model_workbench_protocol::recording::{RecordingCompletion, RecordingStop};

    let dir = tempfile::tempdir().unwrap();
    let mut base = mapping();
    base["commands"][1]["alternatives"] = json!([alternative("apply", "applied", true)]);
    let mut mapping = json!({
        "schema": "model-workbench/operation-mapping/v1",
        "observations": base,
        "operations": [{
            "command": "deliver",
            "internal": [{"action": "recordMarker", "arguments": [{"parameter": "r", "input": "request"}]}],
            "internal_steps": 1,
            "complete_when": [arg("pending", atom("Write", "Idle"))]
        }]
    });
    let execute = |mapping: &Value, completion: RecordingCompletion, extra: &[&str]| {
        let bytes = serde_json::to_vec(mapping).unwrap();
        let mut recording = recording(&bytes);
        recording["scenario"] = json!("Split");
        recording["instance"]["bindings"] = json!([arg("policy", atom("Policy", "EffectFirst"))]);
        recording["steps"].as_array_mut().unwrap().truncate(2);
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
