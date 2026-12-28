use std::{fs, process::Command};

use model_workbench::{check, encode_trace, prepare};
use serde_json::{Value, json};

const PRINT_SHOP: &str = include_str!("../../../examples/print-shop/print_shop.model");

#[test]
fn quality_distinguishes_an_absent_trigger_unreachable_fault_and_missing_witness_event() {
    let source = PRINT_SHOP
        .replace("  temporal AllOrdersPrinted =", "  temporal AfterRecovery = always(Recovered implies eventually(outage))\n  temporal AllOrdersPrinted =")
        .trim_end().trim_end_matches('}').to_owned()
        + "  check AfterRecovery in ReadThrough\n  check AfterRecovery in RoutineInspection\n  find reachable Recovered in ReadThrough\n}\n";
    let document = prepare(&source).unwrap();
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("print.model");
    let manifest = root.path().join("quality.json");
    let bytes =
        encode_trace(&check(&document, "RoutineInspection", "Recovered", None).unwrap()).unwrap();
    fs::write(&model, source).unwrap();
    fs::write(root.path().join("recovery.trace.json"), bytes).unwrap();
    fs::write(&manifest, serde_json::to_vec(&json!({
        "schema": "model-workbench/quality-probes/v1",
        "probes": [
            {"id": "absent", "scenario": "ReadThrough", "property": "AfterRecovery", "probe": {"kind": "trigger"}},
            {"id": "present", "scenario": "RoutineInspection", "property": "AfterRecovery", "probe": {"kind": "trigger"}},
            {"id": "fault", "scenario": "ReadThrough", "property": "Recovered", "probe": {"kind": "fault"}},
            {"id": "witness", "scenario": "RoutineInspection", "property": "Recovered", "probe": {
                "kind": "witness", "trace": "recovery.trace.json", "required": [
                    {"name": "powerCut", "arguments": []},
                    {"name": "inspect", "arguments": []},
                    {"name": "hearBell", "arguments": [{"name": "j", "value": {"kind": "atom", "value": {"sort": "Job", "name": "Map"}}}]},
                ],
            }},
        ],
    })).unwrap()).unwrap();

    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("quality")
            .arg(&model)
            .arg(&manifest)
            .args(extra)
            .output()
            .unwrap()
    };
    let output = run(&[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    model_workbench_protocol::quality::v3::QualityReport::decode(&output.stdout)
        .expect("CLI must emit a valid portable quality report");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/quality/v1");
    assert_eq!(report["status"], "complete");
    assert_eq!(report["source_sha256"], document.source_sha256());
    let rows = report["probes"].as_array().unwrap();
    assert_eq!(rows[0]["evidence"]["finding"], "trigger_absent");
    assert_eq!(rows[0]["evidence"]["trigger_coverage"]["exhaustive"], true);
    assert_eq!(rows[1]["evidence"]["finding"], "trigger_present");
    assert_eq!(rows[2]["evidence"]["finding"], "fault_unreachable");
    assert_eq!(rows[3]["evidence"]["finding"], "witness_events_missing");
    let witness = &rows[3]["evidence"]["verified_witness"];
    assert_eq!(witness["complete"], true);
    assert!(witness["events"][0]["first_call"].is_number());
    assert!(witness["events"][1]["first_call"].is_number());
    assert!(witness["events"][2]["first_call"].is_null());

    let limited = run(&["--work-limit", "0"]);
    assert_eq!(limited.status.code(), Some(3), "{limited:?}");
    let report: Value = serde_json::from_slice(&limited.stdout).unwrap();
    assert_eq!(report["work"], "0");
    assert!(
        report["probes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["status"] == "unstarted" && row["evidence"].is_null())
    );
}

#[test]
fn quality_rejects_options_under_the_wrong_probe_kind() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("print.model");
    let manifest = root.path().join("quality.json");
    fs::write(&model, PRINT_SHOP).unwrap();
    fs::write(
        &manifest,
        serde_json::to_vec(&json!({
            "schema": "model-workbench/quality-probes/v1",
            "probes": [
                {"id": "fault", "scenario": "RoutineInspection", "property": "Recovered",
                 "probe": {"kind": "fault", "instance": "misplaced.json"}},
            ],
        }))
        .unwrap(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("quality")
        .arg(model)
        .arg(manifest)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown field"));
}

#[test]
fn a_failed_replay_with_an_unknown_charge_leaves_later_probes_unstarted() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("print.model");
    let manifest = root.path().join("quality.json");
    fs::write(&model, PRINT_SHOP).unwrap();
    fs::write(root.path().join("invalid.json"), b"{}").unwrap();
    fs::write(&manifest, serde_json::to_vec(&json!({
        "schema": "model-workbench/quality-probes/v1",
        "probes": [
            {"id": "witness", "scenario": "RoutineInspection", "property": "Recovered",
             "probe": {"kind": "witness", "trace": "invalid.json", "required": [
                 {"name": "inspect", "arguments": []},
             ]}},
            {"id": "fault", "scenario": "RoutineInspection", "property": "Recovered", "probe": {"kind": "fault"}},
        ],
    })).unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("quality")
        .arg(model)
        .arg(manifest)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    model_workbench_protocol::quality::v3::QualityReport::decode(&output.stdout)
        .expect("CLI must emit a valid portable quality report");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["status"], "error");
    assert_eq!(report["work_is_lower_bound"], true);
    assert_eq!(report["probes"][0]["diagnostic"]["kind"], "invalid_replay");
    assert_eq!(report["probes"][0]["evidence"]["finding"], "unknown");
    assert_eq!(report["probes"][1]["status"], "unstarted");
    assert!(report["probes"][1]["evidence"].is_null());
}

#[test]
fn quality_reports_named_no_ops_and_disabled_actions_separately() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("actions.model");
    let manifest = root.path().join("quality.json");
    fs::write(
        &model,
        r"
model Activity {
  var bit: Bool
  init { not bit }
  action noop() when true { bit := bit }
  action disabled() when false { bit := bit }
  action flip() when true { bit := not bit }
  invariant Valid = true
  scenario S {}
  check Valid in S
}
",
    )
    .unwrap();
    fs::write(
        &manifest,
        serde_json::to_vec(&json!({
            "schema": "model-workbench/quality-probes/v1",
            "probes": [{
                "id": "calls", "scenario": "S", "property": "Valid", "probe": {"kind": "actions"},
            }],
        }))
        .unwrap(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("quality")
        .arg(model)
        .arg(manifest)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    model_workbench_protocol::quality::v3::QualityReport::decode(&output.stdout)
        .expect("CLI must emit a valid portable quality report");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    {
        use model_workbench_protocol::quality::v3::ActionActivity;
        use schemars::generate::{SchemaGenerator, SchemaSettings};
        let value = &report["probes"][0]["evidence"]["action_activity"];
        let schema: SchemaGenerator = SchemaSettings::draft2020_12().into_generator();
        let schema = serde_json::to_value(schema.into_root_schema_for::<ActionActivity>()).unwrap();
        assert!(jsonschema::validator_for(&schema).unwrap().is_valid(value));
        let parsed = ActionActivity::decode(value.to_string().as_bytes()).unwrap();
        assert!(parsed.exhaustive());
        assert_eq!(parsed.initialized_instances().0, 1);
    }
    assert_eq!(
        report["probes"][0]["evidence"]["action_activity"],
        json!({
            "exhaustive": true,
            "initialized_instances": "1",
            "rows": [
                {"action": "noop", "named": "2", "changing": "0", "finding": "enabled_no_change"},
                {"action": "disabled", "named": "0", "changing": "0", "finding": "disabled"},
                {"action": "flip", "named": "2", "changing": "2", "finding": "changing"},
            ],
        })
    );
}

#[test]
fn manifest_schema_keeps_legacy_omission_and_rejects_null_expectations() {
    use model_workbench_protocol::quality::manifest::Manifest;
    use schemars::generate::SchemaSettings;

    let mut request = json!({
        "schema": "model-workbench/quality-probes/v1",
        "probes": [{"id": "calls", "scenario": "S", "property": "Valid", "probe": {"kind": "actions"}}],
    });
    let schema = serde_json::to_value(
        SchemaSettings::draft2020_12()
            .into_generator()
            .into_root_schema_for::<Manifest>(),
    )
    .unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(validator.is_valid(&request));
    assert!(Manifest::decode(request.to_string().as_bytes()).is_ok());
    request["probes"][0]["expect"] = Value::Null;
    assert!(!validator.is_valid(&request));
    assert!(Manifest::decode(request.to_string().as_bytes()).is_err());
}
