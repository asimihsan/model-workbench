use model_workbench_protocol::contrast::v1::Report;

use super::{Command, Value, execute, fs};

const SOURCE: &str = include_str!("../../../../examples/delivery-policy/delivery.model");

#[test]
fn the_delivery_walkthrough_replays_the_original_and_different_failure() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("delivery.model");
    fs::write(&model, SOURCE).unwrap();
    let original = root.path().join("fifo.trace.json");
    let checked = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args(["--scenario", "Fifo", "--property", "Delivered", "--trace"])
        .arg(&original)
        .output()
        .unwrap();
    assert_eq!(checked.status.code(), Some(1), "{checked:?}");
    strict_replay(&model, &original);
    let original_bytes = fs::read(&original).unwrap();

    for (policy, verdict) in [("Bypass", "holds"), ("BypassAndLoss", "violation")] {
        let traces = root.path().join(policy);
        let output = execute(
            &model,
            "Delivered",
            "Fifo",
            policy,
            &[
                "--baseline-trace",
                original.to_str().unwrap(),
                "--trace-dir",
                traces.to_str().unwrap(),
            ],
        );
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let decoded = Report::decode(&output.stdout).unwrap();
        assert_eq!(serde_json::to_value(decoded).unwrap(), report);
        let mut hidden_changes = report.clone();
        hidden_changes["input_changes"]["bindings"] = serde_json::json!([]);
        hidden_changes["input_changes"]["transition_system"] = serde_json::json!("identical");
        assert!(Report::decode(&serde_json::to_vec(&hidden_changes).unwrap()).is_err());
        assert_eq!(report["baseline"]["origin"], "supplied");
        assert_eq!(report["baseline"]["replay"]["status"], "verified");
        assert!(report["baseline"]["result"].is_null());
        assert_eq!(
            fs::read(traces.join("01-baseline.trace.json")).unwrap(),
            original_bytes
        );
        assert_eq!(
            report["input_changes"]["fairness"],
            serde_json::json!({"added": [], "removed": []})
        );
        let assessment = &report["assessment"];
        assert_eq!(assessment["disposition"], "excluded_by_fairness");
        let mut false_disposition = report.clone();
        false_disposition["assessment"]["disposition"] = serde_json::json!("survives");
        assert!(Report::decode(&serde_json::to_vec(&false_disposition).unwrap()).is_err());
        let mut truncated = report.clone();
        truncated["assessment"]["path"]["completed_steps"] = serde_json::json!(0);
        assert!(Report::decode(&serde_json::to_vec(&truncated).unwrap()).is_err());
        assert_eq!(assessment["loop"]["closed"], true);
        assert_eq!(assessment["fairness"]["rejected"][0]["action"], "deliver");
        assert_eq!(assessment["fairness"]["rejected"][0]["occurrence_count"], 0);
        assert_eq!(report["alternative"]["result"]["verdict"], verdict);
        let alternative = traces.join("02-alternative.trace.json");
        if verdict == "violation" {
            strict_replay(&model, &alternative);
            let bytes = fs::read(alternative).unwrap();
            assert_ne!(bytes, original_bytes);
            let artifact: Value = serde_json::from_slice(&bytes).unwrap();
            let payload = &artifact["payload"];
            assert_eq!(payload["scenario"], policy);
            assert!(
                payload["witness"]["steps"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|step| { step["action"] == "lose" })
            );
        } else {
            assert!(!alternative.exists());
        }
    }
}

fn strict_replay(model: &std::path::Path, trace: &std::path::Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(model)
        .arg(trace)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("verdict=valid-replay"));
}
