#[path = "operations/path_limits.rs"]
mod path_limits;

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
        let submit = &mapping["observations"]["commands"][0];
        recording["steps"][0]["command"] = submit["command"].clone();
        recording["steps"][0]["arguments"][0]["name"] = submit["parameters"][0].clone();
        recording["steps"][0]["reply"] = submit["alternatives"][0]["reply"]["value"].clone();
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

    let summary = execute(&mapping, RecordingCompletion::Complete, &[]);
    assert!(summary.status.success(), "{summary:?}");
    assert!(!String::from_utf8_lossy(&summary.stdout).contains("Command 1"));
    let explained = execute(&mapping, RecordingCompletion::Complete, &["--explain-path"]);
    assert!(explained.status.success(), "{explained:?}");
    let text = String::from_utf8(explained.stdout).unwrap();
    assert!(
        text.contains(
            "Command 1 \"submit\"(request=Second) replied \"submitted\"\n    1. submit(r=Second)"
        ),
        "{text}"
    );
    assert!(
        text.contains("Command 2 \"deliver\"(request=Second) replied \"applied\"\n    2. apply(r=Second)\n    3. recordMarker(r=Second)"),
        "{text}"
    );
    let mut escaped = mapping.clone();
    let submit = &mut escaped["observations"]["commands"][0];
    submit["command"] = json!("submit\n");
    submit["parameters"][0] = json!("request\t");
    submit["alternatives"][0]["arguments"][0]["input"] = json!("request\t");
    submit["alternatives"][0]["reply"]["value"] = json!("submitted\u{1b}");
    let escaped = execute(&escaped, RecordingCompletion::Complete, &["--explain-path"]);
    assert!(escaped.status.success(), "{escaped:?}");
    let text = String::from_utf8(escaped.stdout).unwrap();
    assert!(text.contains(r#"Command 1 "submit\n"(request\t=Second) replied "submitted\u{1b}""#));
    assert!(!text.contains(['\t', '\u{1b}']));
    let invalid = execute(
        &mapping,
        RecordingCompletion::Complete,
        &["--explain-path", "--json"],
    );
    assert_eq!(invalid.status.code(), Some(2), "{invalid:?}");
    let partial_text = execute(
        &mapping,
        RecordingCompletion::Interrupted,
        &["--explain-path"],
    );
    assert_eq!(partial_text.status.code(), Some(3), "{partial_text:?}");
    assert!(!String::from_utf8_lossy(&partial_text.stdout).contains("Command 1"));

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

#[test]
fn review_reproduces_a_recording_and_rejects_stale_mapping_or_claim() {
    use model_workbench_protocol::review::conformance::{
        ConformanceInventory, ConformanceOutcome, MappingKind,
    };

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = SOURCE
        .lines()
        .filter(|line| {
            let line = line.trim();
            !(line.starts_with("check ") || line.starts_with("find "))
                || line == "check AtMostOnce in Split"
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut split_mapping = split_operation_mapping();
    split_mapping["observations"]["fields"][2]["required"] = json!(true);
    let mapping = bytes(&split_mapping);
    let mut recording = split_recording(&mapping);
    recording["source_sha256"] = json!(digest(source.as_bytes()));
    let no_marker = arg("inbox", json!({"kind":"set","value":[]}));
    recording["initial"]
        .as_array_mut()
        .unwrap()
        .push(no_marker.clone());
    for step in recording["steps"].as_array_mut().unwrap() {
        step["destination"]
            .as_array_mut()
            .unwrap()
            .push(no_marker.clone());
    }
    write_inputs(root, &source, &mapping, &bytes(&recording));
    let ordinary_mapping = bytes(&super::mapping());
    let mut ordinary = split_recording(&ordinary_mapping);
    ordinary["source_sha256"] = recording["source_sha256"].clone();
    ordinary["steps"].as_array_mut().unwrap().truncate(1);
    fs::write(root.join("observation-mapping.json"), ordinary_mapping).unwrap();
    fs::write(root.join("observation.json"), bytes(&ordinary)).unwrap();
    let run = |action: &str, extra: &[&str], limit: &str| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .current_dir(root)
            .args(["review", action, "inbox.model"])
            .args(extra)
            .args([
                "--operation-recording",
                "Split",
                "mapping.json",
                "recording.json",
                "--recording",
                "Split",
                "observation-mapping.json",
                "observation.json",
                "--work-limit",
                limit,
            ])
            .output()
            .unwrap()
    };
    let inventory = run("inventory", &[], "100000");
    assert_eq!(inventory.status.code(), Some(0), "{inventory:?}");
    let parsed = ConformanceInventory::decode(&inventory.stdout).unwrap();
    let [receipt, observation] = parsed.recordings.as_slice() else {
        panic!("expected both recording formats")
    };
    assert_eq!(receipt.id, 2);
    assert_eq!(receipt.mapping_kind, MappingKind::Operation);
    assert_eq!(observation.id, 3);
    assert_eq!(observation.mapping_kind, MappingKind::Observation);
    assert!(matches!(
        observation.outcome,
        ConformanceOutcome::Matched { commands: 1 }
    ));
    assert_eq!(receipt.mapping_sha256, digest(&mapping));
    assert_eq!(receipt.recording_sha256, digest(&bytes(&recording)));
    assert!(matches!(
        receipt.outcome,
        ConformanceOutcome::Mismatch { step: 2 }
    ));
    let standalone = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(root)
        .args([
            "check-recording",
            "inbox.model",
            "--scenario",
            "Split",
            "--operation-mapping",
            "mapping.json",
            "--recording",
            "recording.json",
            "--work-limit",
            "100000",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(standalone.status.code(), Some(1));
    assert_eq!(receipt.report_sha256, digest(&standalone.stdout));
    assert!(model_workbench_protocol::review::Inventory::decode(&inventory.stdout).is_err());
    let schema = SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<ConformanceInventory<'static>>();
    let json: Value = serde_json::from_slice(&inventory.stdout).unwrap();
    assert!(
        jsonschema::validator_for(&serde_json::to_value(schema).unwrap())
            .unwrap()
            .is_valid(&json)
    );
    fs::write(root.join("inventory.json"), &inventory.stdout).unwrap();

    let draft = run("draft", &["inventory.json"], "100000");
    assert_eq!(draft.status.code(), Some(0), "{draft:?}");
    let draft = String::from_utf8(draft.stdout).unwrap();
    assert!(draft.contains("## Recording 2"));
    let verification = || run("verify", &["inventory.json", "review.md"], "100000");
    let prose = draft
        .replace("workbench-pending: 1", "workbench-cite: 1")
        .replace("workbench-pending: 3", "workbench-cite: 3");
    fs::write(root.join("review.md"), &prose).unwrap();
    assert_eq!(verification().status.code(), Some(2));
    fs::write(
        root.join("review.md"),
        prose.replace("workbench-pending: 2", "workbench-cite: 2"),
    )
    .unwrap();
    let verified = verification();
    assert_eq!(verified.status.code(), Some(0), "{verified:?}");
    assert!(String::from_utf8_lossy(&verified.stdout).contains("2 recordings (3 cited)"));
    let reversed = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(root)
        .args([
            "review",
            "verify",
            "inbox.model",
            "inventory.json",
            "review.md",
            "--recording",
            "Split",
            "observation-mapping.json",
            "observation.json",
            "--operation-recording",
            "Split",
            "mapping.json",
            "recording.json",
            "--work-limit",
            "100000",
        ])
        .output()
        .unwrap();
    assert_eq!(reversed.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&reversed.stderr).contains("same recordings and mappings in order")
    );

    let mut changed = mapping.clone();
    changed.push(b'\n');
    fs::write(root.join("mapping.json"), changed).unwrap();
    let stale = verification();
    assert_eq!(stale.status.code(), Some(2), "{stale:?}");
    assert!(
        String::from_utf8_lossy(&stale.stderr).contains("same recordings and mappings in order")
    );
    fs::write(root.join("mapping.json"), mapping).unwrap();

    let mut forged = json;
    forged["recordings"][0]["report_sha256"] = json!("a".repeat(64));
    fs::write(root.join("inventory.json"), bytes(&forged)).unwrap();
    let altered = run("draft", &["inventory.json"], "100000");
    assert_eq!(altered.status.code(), Some(2), "{altered:?}");
    assert!(
        String::from_utf8_lossy(&altered.stderr)
            .contains("differs from the independently reproduced evidence")
    );

    let cutoff = run("inventory", &[], "0");
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    let cutoff = ConformanceInventory::decode(&cutoff.stdout).unwrap();
    assert!(matches!(
        cutoff.recordings[0].outcome,
        ConformanceOutcome::Unresolved { .. }
    ));
}
