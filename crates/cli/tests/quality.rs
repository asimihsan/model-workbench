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
