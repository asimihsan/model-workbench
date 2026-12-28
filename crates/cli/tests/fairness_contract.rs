use std::{path::Path, process::Command};

use model_workbench_protocol::fairness::v1::{self, Completion, Mode, Report};
use serde_json::Value;

#[test]
fn native_fairness_reports_match_the_portable_reader_and_schema() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let schema = serde_json::to_value(v1::schema()).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    for (selectors, mode, work, expected_exit) in [
        (
            ["--scenario", "Weak", "--scenario", "Strong"],
            Mode::Scenarios,
            "100000",
            0,
        ),
        (
            ["--setting", "Weak=0", "--setting", "Strong=1"],
            Mode::Settings,
            "0",
            3,
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .current_dir(&root)
            .args([
                "fairness",
                "examples/fair-lock/fair_lock.model",
                "--property",
                "NoStarvation",
            ])
            .args(selectors)
            .args(["--work-limit", work, "--json"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected_exit), "{output:?}");
        let raw: Value = serde_json::from_slice(&output.stdout).unwrap();
        validator.validate(&raw).unwrap();
        let decoded = Report::decode(&output.stdout).unwrap();
        assert_eq!(decoded.header.request.mode, mode);
        assert_eq!(decoded.rows.len(), 2);
        let summary = decoded.summary.as_ref().unwrap();
        if expected_exit == 0 {
            assert_eq!(summary.comparison, Completion::Complete);
            assert_eq!(summary.sufficient.as_ref().unwrap().scenario, "Strong");
        } else {
            assert_eq!(summary.comparison, Completion::Partial);
            assert!(summary.sufficient.is_none());
        }
        assert_eq!(serde_json::to_value(decoded).unwrap(), raw);
    }
}
