use std::{path::PathBuf, process::Command};

use model_workbench_protocol::check::v2::{Envelope, Report};
use serde_json::{Value, to_vec};

#[test]
fn v2_reports_initialization_fallback_and_reads_historical_reports() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/map-initialization/map_initialization.model");
    for (selection, batch) in [
        (
            ["--scenario", "Initial", "--property", "ReadyA"].as_slice(),
            false,
        ),
        (&["--all"], true),
    ] {
        let schema: Value = serde_json::from_str(if batch {
            include_str!("../../../schemas/check-all-v2.json")
        } else {
            include_str!("../../../schemas/check-v2.json")
        })
        .unwrap();
        let validator = jsonschema::draft202012::new(&schema).unwrap();
        for flag in ["--json", "--json-v1"] {
            let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("check")
                .arg(&path)
                .args(selection)
                .args(["--execution", "enumerate", flag, "--work-limit", "10000"])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(3), "{output:?}");
            let mut document: Value = serde_json::from_slice(&output.stdout).unwrap();
            if flag == "--json" {
                validator.validate(&document).unwrap();
            }
            let row = if batch {
                &mut document["rows"][0]
            } else {
                &mut document
            };
            if flag == "--json-v1" {
                assert!(row["result"]["execution"].is_object());
                assert!(
                    row["result"]["execution"]
                        .get("initialization_fallback")
                        .is_none()
                );
                continue;
            }
            let execution = &mut row["result"]["evidence"]["execution"];
            assert_eq!(
                execution["initialization_fallback"],
                "requested_enumeration"
            );
            assert_eq!(execution["direct_initialization"], false);
            decode(&output.stdout, batch).unwrap();
            let mut inconsistent_request: Value = serde_json::from_slice(&output.stdout).unwrap();
            inconsistent_request["request"]["execution"] = Value::from("auto");
            assert!(decode(&to_vec(&inconsistent_request).unwrap(), batch).is_err());

            execution["direct_initialization"] = Value::Bool(true);
            assert!(decode(&to_vec(&document).unwrap(), batch).is_err());
            let row = if batch {
                &mut document["rows"][0]
            } else {
                &mut document
            };
            let execution = row["result"]["evidence"]["execution"]
                .as_object_mut()
                .unwrap();
            execution.insert("direct_initialization".into(), Value::Bool(false));
            execution.remove("initialization_fallback").unwrap();
            decode(&to_vec(&document).unwrap(), batch).unwrap();
        }
    }
}

fn decode(bytes: &[u8], batch: bool) -> Result<(), serde_json::Error> {
    if batch {
        Envelope::decode(bytes).map(|_| ())
    } else {
        Report::decode(bytes).map(|_| ())
    }
}
