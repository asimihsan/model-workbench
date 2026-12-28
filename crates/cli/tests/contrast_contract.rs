use std::{path::Path, process::Command};

use model_workbench_protocol::contrast::v1::{self, Mode, Report, ReportStatus, StageStatus};
use serde_json::Value;

#[test]
fn native_contrast_reports_match_the_portable_reader_and_schema() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let schema = serde_json::to_value(v1::schema()).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    for (budget, code, status) in [
        ("100000", 0, ReportStatus::Complete),
        ("0", 3, ReportStatus::Cutoff),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .current_dir(&root)
            .args([
                "contrast",
                "examples/fair-lock/fair_lock.model",
                "--mode",
                "fairness",
                "--property",
                "NoStarvation",
                "--baseline",
                "Weak",
                "--alternative",
                "Strong",
                "--work-limit",
                budget,
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        let raw: Value = serde_json::from_slice(&output.stdout).unwrap();
        validator.validate(&raw).unwrap();
        let report = Report::decode(&output.stdout).unwrap();
        assert_eq!(report.request.mode, Mode::Fairness);
        assert_eq!(report.status, status);
        if status == ReportStatus::Complete {
            assert_eq!(report.stages[1].status, StageStatus::Verified);
            let mut unsound = raw.clone();
            unsound["baseline"]["replay"]["sha256"] = Value::Null;
            assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            for verdict in ["violation", "unknown"] {
                let mut unsound = raw.clone();
                unsound["alternative"]["result"]["verdict"] = serde_json::json!(verdict);
                assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            }
        } else {
            let mut unsound = raw.clone();
            unsound["status"] = serde_json::json!("complete");
            assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
        }
        assert_eq!(serde_json::to_value(report).unwrap(), raw);
    }
}
