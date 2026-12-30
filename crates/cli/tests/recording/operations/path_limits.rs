use super::*;

#[test]
fn recording_tail_at_the_modeled_step_limit_is_unresolved() {
    use model_workbench_protocol::recording::{
        RECORDING_STEP_LIMIT, RecordingStop, SavedRecordingCheck,
        operations::OperationRecordingOutcome,
    };

    let source = r#"model RepeatedDelivery {
  var pending: Bool
  init { not pending }
  action apply() when not pending { pending := true }
  action finish() when pending { pending := false }
  invariant Safe = true
  scenario S {}
  check Safe in S
}"#;
    let idle = json!([arg("pending", json!({"kind":"bool","value":false}))]);
    let mapping = bytes(&json!({
        "schema": "model-workbench/operation-mapping/v1",
        "observations": {
            "schema": "model-workbench/observation-mapping/v1",
            "revision": "repeated-delivery",
            "fields": [{"field":"pending","required":true}],
            "commands": [{
                "command": "deliver", "parameters": [],
                "alternatives": [alternative("apply", "done", false)]
            }]
        },
        "operations": [{
            "command":"deliver", "internal":[{"action":"finish","arguments":[]}],
            "internal_steps":1, "complete_when":idle
        }]
    }));
    let at_limit = RECORDING_STEP_LIMIT / 2;
    let directory = tempfile::tempdir().unwrap();
    for commands in [at_limit, at_limit + 1] {
        let capture = json!({
            "schema":"model-workbench/recording/v1",
            "source_sha256":digest(source.as_bytes()),
            "scenario":"S", "property":"Safe", "instance":{"scope":{},"bindings":[]},
            "implementation_revision":"test-delivery",
            "mapping_revision":"repeated-delivery", "mapping_sha256":digest(&mapping),
            "initial":idle, "completion":"complete",
            "steps":vec![json!({"command":"deliver","arguments":[],"reply":"done","destination":idle}); commands]
        });
        write_inputs(directory.path(), source, &mapping, &bytes(&capture));
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .current_dir(directory.path())
            .args([
                "check-recording",
                "inbox.model",
                "--scenario",
                "S",
                "--operation-mapping",
                "mapping.json",
                "--recording",
                "recording.json",
                "--json",
            ])
            .output()
            .unwrap();
        let report = SavedRecordingCheck::decode(&output.stdout).unwrap();
        if commands == at_limit {
            assert!(output.status.success(), "{output:?}");
            let OperationRecordingOutcome::Matched { path, command_ends } = report.result else {
                panic!("{report:?}");
            };
            assert_eq!(path.steps.len(), RECORDING_STEP_LIMIT);
            assert_eq!(
                command_ends,
                (1..=commands).map(|n| n * 2).collect::<Vec<_>>()
            );
        } else {
            assert_eq!(output.status.code(), Some(3), "{output:?}");
            assert!(report.work.0 < model_workbench::DEFAULT_WORK_LIMIT);
            assert!(matches!(
                report.result,
                OperationRecordingOutcome::Unresolved { step, reason: RecordingStop::Budget }
                    if step == commands
            ));
        }
    }
}
