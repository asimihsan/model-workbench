use std::{fs, path::PathBuf, process::Command};

use serde_json::Value;

#[test]
fn sweep_publishes_child_sources_and_replayable_traces() {
    let model = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/packing-receipt/packing_receipt.model");
    let directory = tempfile::tempdir().unwrap();
    let run = |directory: &std::path::Path, jobs: &str| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("sensitivity")
            .arg(&model)
            .args([
                "--scenario",
                "MixedOne",
                "--sweep",
                "capacity",
                "--value",
                "Three",
                "--value",
                "One",
                "--value",
                "Two",
                "--property",
                "BatchReceiptAfterPacking",
                "--activation-invariant",
                "BatchNeverOpened",
                "--work-limit",
                "1000000",
                "--cell-work-limit",
                "100000",
                "--jobs",
                jobs,
                "--json",
                "--trace-dir",
            ])
            .arg(directory)
            .output()
            .unwrap()
    };
    let serial_dir = tempfile::tempdir().unwrap();
    let serial = run(serial_dir.path(), "1");
    let output = run(directory.path(), "4");
    assert_eq!(output.status, serial.status);
    assert_eq!(output.stdout, serial.stdout);
    assert_eq!(output.stderr, serial.stderr);
    let saved = |directory: &std::path::Path| {
        fs::read_dir(directory)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let published = saved(directory.path());
    assert!(!published.is_empty());
    assert_eq!(published, saved(serial_dir.path()));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/rule-sensitivity/v2");
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0]["identity"]["parameter"]["value"]["value"]["name"],
        "One"
    );
    assert_eq!(
        rows[1]["identity"]["parameter"]["value"]["value"]["name"],
        "Three"
    );
    let identity = &rows[2]["identity"];
    assert_eq!(identity["parameter"]["value"]["value"]["name"], "Two");
    let evidence = rows[2]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["property"] == "BatchReceiptAfterPacking")
        .unwrap();
    assert_eq!(evidence["status"], "violation");
    assert_eq!(evidence["evidence"]["status"], "verified");
    let derived = directory
        .path()
        .join(evidence["evidence"]["model_file"].as_str().unwrap());
    let trace = directory
        .path()
        .join(evidence["evidence"]["trace_file"].as_str().unwrap());
    assert!(
        fs::read_to_string(&derived)
            .unwrap()
            .contains("bind capacity = Two")
    );
    let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(&derived)
        .arg(&trace)
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");
    let wrong = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(&model)
        .arg(&trace)
        .output()
        .unwrap();
    assert_eq!(wrong.status.code(), Some(2), "{wrong:?}");
}

#[test]
fn sweep_workers_preserve_order_and_partial_evidence() {
    let model = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/packing-receipt/packing_receipt.model");
    let sweep = |total: &str, jobs: &str| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("sensitivity")
            .arg(&model)
            .args([
                "--scenario",
                "MixedOne",
                "--property",
                "BatchReceiptAfterPacking",
                "--activation-invariant",
                "BatchNeverOpened",
                "--sweep",
                "capacity",
                "--value",
                "Three",
                "--value",
                "Two",
                "--json",
                "--work-limit",
                total,
                "--cell-work-limit",
                "500",
                "--jobs",
                jobs,
            ])
            .output()
            .unwrap()
    };
    for total in ["999", "1000", "5000"] {
        let serial = sweep(total, "1");
        assert!(
            matches!(serial.status.code(), Some(0 | 1 | 3)),
            "{serial:?}"
        );
        let report: Value = serde_json::from_slice(&serial.stdout).unwrap();
        assert_eq!(report["rows"].as_array().unwrap().len(), 3);
        for jobs in ["2", "4", "8"] {
            let parallel = sweep(total, jobs);
            assert_eq!(parallel.status, serial.status, "{parallel:?}");
            assert_eq!(parallel.stdout, serial.stdout);
            assert_eq!(parallel.stderr, serial.stderr);
        }
    }
}

#[test]
fn sweep_rejects_legacy_json_and_combined_modes() {
    let model = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/packing-receipt/packing_receipt.model");
    for incompatible in [
        ["--rules", "allowStrayReceipt"].as_slice(),
        &["--pairs"],
        &["--json-v1"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("sensitivity")
            .arg(&model)
            .args([
                "--scenario",
                "MixedOne",
                "--property",
                "BatchReceiptAfterPacking",
                "--sweep",
                "capacity",
                "--value",
                "Two",
            ])
            .args(incompatible)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("--sweep requires"));
    }
}

#[test]
fn zero_work_sweep_presents_baseline_and_effective_bindings() {
    let model = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/packing-receipt/packing_receipt.model");
    for json in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
        command.arg("sensitivity").arg(&model).args([
            "--scenario",
            "MixedOne",
            "--property",
            "ReceiptAfterPacking",
            "--sweep",
            "capacity",
            "--value",
            "Three",
            "--work-limit",
            "0",
        ]);
        if json {
            command.arg("--json");
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        if json {
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            let rows = report["rows"].as_array().unwrap();
            assert_eq!(rows.len(), 2);
            for (row, capacity) in rows.iter().zip(["One", "Three"]) {
                assert_eq!(row["cells"][0]["status"], "unstarted");
                assert_eq!(
                    row["effective"]["scope"]["Capacity"],
                    serde_json::json!(["One", "Two", "Three"])
                );
                let bindings = row["effective"]["bindings"].as_array().unwrap();
                assert_eq!(bindings.len(), 2);
                let binding = |name: &str| {
                    &bindings.iter().find(|item| item["name"] == name).unwrap()["value"]
                };
                assert_eq!(binding("allowStrayReceipt")["value"], true);
                assert_eq!(binding("capacity")["value"]["name"], capacity);
            }
        } else {
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(
                text.starts_with("Scenario\tSetting\tReceiptAfterPacking\n"),
                "{text}"
            );
            assert!(
                text.contains("MixedOne\tcapacity=One (baseline)\tUnstarted"),
                "{text}"
            );
            assert!(
                text.contains("MixedOne\tcapacity=Three\tUnstarted"),
                "{text}"
            );
        }
    }
}
