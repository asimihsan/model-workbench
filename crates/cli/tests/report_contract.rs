use std::{fs, process::Command};

use serde_json::Value;
use sha2::{Digest, Sha256};

const SOURCE: &str = "model Flags {
    const flag: Bool
    fact Legal = flag
    invariant Valid = flag
    scenario S {}
    check Valid in S expect holds
}";

fn check_decimal_fields(stats: &Value, fields: &[&str]) {
    for field in fields {
        let text = stats[*field]
            .as_str()
            .unwrap_or_else(|| panic!("{field} must be a decimal string"));
        let parsed = text.parse::<u64>().expect("valid u64");
        assert_eq!(parsed.to_string(), text, "{field} must be canonical");
    }
}

#[test]
fn legacy_check_reports_keep_their_required_fields_and_exact_integers() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.model");
    fs::write(&path, SOURCE).unwrap();
    let digest: String = Sha256::digest(SOURCE.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    for (limit, exit, verdict, judgement) in [
        ("9007199254740993", 0, "holds", "met"),
        ("18446744073709551615", 0, "holds", "met"),
        ("0", 3, "cutoff", "unresolved"),
    ] {
        for (selection, batch, schema) in [
            (
                ["--scenario", "S", "--property", "Valid"].as_slice(),
                false,
                "model-workbench/check/v1",
            ),
            (&["--all"], true, "model-workbench/check-all/v1"),
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("check")
                .arg(&path)
                .args(selection)
                .args(["--json", "--work-limit", limit])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(exit), "{output:?}");
            let document: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(document["schema"], schema);
            assert_eq!(document["source_sha256"].as_str(), Some(digest.as_str()));
            assert_eq!(document.get("diagnostic"), Some(&Value::Null));
            assert_eq!(document["request"]["options"]["work_limit"], limit);
            let result = if batch {
                assert_eq!(document["request"]["work_limit_scope"], "per_query");
                let rows = document["rows"].as_array().unwrap();
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0]["query"]["property"], "Valid");
                assert_eq!(rows[0]["status"], "checked");
                assert_eq!(document["totals"]["queries"], "1");
                &rows[0]["result"]
            } else {
                assert_eq!(document["request"]["property"], "Valid");
                assert!(document["evidence"].is_object());
                &document["result"]
            };
            assert_eq!(result["selection"]["scenario"], "S");
            assert_eq!(result["selection"]["property"], "Valid");
            assert!(result["selection"]["scope"].is_object());
            assert_eq!(result["verdict"], verdict);
            assert_eq!(result["expectation"], "holds");
            assert_eq!(result["judgement"], judgement);
            assert_eq!(result["has_witness"], false);
            check_decimal_fields(
                &result["stats"],
                &[
                    "work",
                    "structural_work",
                    "transition_work",
                    "candidates_started",
                    "admissible_instances",
                    "states",
                    "named_edges",
                ],
            );
        }
    }
}
