use std::{path::Path, process::Command};

use model_workbench_protocol::contrast::v1::{self, Mode, Report, ReportStatus, StageStatus};
use serde_json::{Value, json};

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
            let assumptions = &raw["alternative"]["assumptions"];
            let strong = assumptions["groups"]
                .as_array()
                .unwrap()
                .iter()
                .position(|group| group["strength"] == "strong")
                .expect("strong acquire directive");
            for (field, replacement) in [
                ("obligation_indices", json!([99999])),
                ("obligation_indices", json!([])),
                ("strength", json!("weak")),
                ("span", json!({"start": "10", "end": "9"})),
            ] {
                let mut unsound = raw.clone();
                unsound["alternative"]["assumptions"]["groups"][strong][field] = replacement;
                assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            }
            let mut unsound = raw.clone();
            unsound["alternative"]["assumptions"]["work"] = json!("0");
            assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            let mut unsound = raw.clone();
            unsound["alternative"]["assumptions"] = Value::Null;
            unsound["stages"][3]["status"] = json!("verified");
            assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            let mut unsound = raw.clone();
            unsound["input_changes"]["fairness"]["added"] = json!([]);
            assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            let mut unsound = raw.clone();
            unsound["input_changes"]["transition_system"] = json!("may_differ");
            assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            let mut duplicate = raw.clone();
            let assumptions = &mut duplicate["alternative"]["assumptions"];
            let weak = assumptions["groups"]
                .as_array()
                .unwrap()
                .iter()
                .position(|group| group["strength"] == "weak")
                .expect("release directive shared by both scenarios");
            let index = assumptions["groups"][weak]["obligation_indices"][0]
                .as_u64()
                .unwrap() as usize;
            let repeated = assumptions["obligations"][index].clone();
            let obligations = assumptions["obligations"].as_array_mut().unwrap();
            let new_index = obligations.len();
            obligations.push(repeated);
            assumptions["groups"][weak]["obligation_indices"]
                .as_array_mut()
                .unwrap()
                .push(json!(new_index));
            assert!(Report::decode(&serde_json::to_vec(&duplicate).unwrap()).is_err());
            for (field, replacement) in [
                ("status", json!("unstarted")),
                ("disposition", json!("survives")),
                ("disposition", json!("unknown")),
            ] {
                let mut unsound = raw.clone();
                unsound["assessment"][field] = replacement;
                assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            }
            let mut unsound = raw.clone();
            unsound["assessment"]["property"]["trigger_truth"] = json!(false);
            assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            let mut unsound = raw.clone();
            let rule = &mut unsound["assessment"]["fairness"]["rejected"][0];
            let enabled = rule["enabled_at"].take();
            rule["enabled_at"] = rule["disabled_at"].take();
            rule["disabled_at"] = enabled;
            assert!(Report::decode(&serde_json::to_vec(&unsound).unwrap()).is_err());
            let mut unsound = raw.clone();
            unsound["assessment"]["fairness"]["rejected"][0]["occurrence_count"] = json!(1);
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
