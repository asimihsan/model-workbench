#![cfg(feature = "shared-safety-study")]

use std::{fs, process::Command};

use model_workbench::wire::Session;
use model_workbench_protocol::check::v2::{Envelope, Report, StudyBatchReport};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
const SHARED: &str = "model Counter {
    var done: Bool
    init { not done }
    action finish() when not done { done := true }
    invariant Pending = not done
    invariant WellTyped = done or not done
    scenario S {}
    check Pending in S
    check WellTyped in S
}";

fn emit(root: &str, producer_case: &str, text: &str, expected: bool) {
    println!(
        "SCHEMA_CASE {}",
        json!({ "root": root, "producer_case": producer_case, "text": text, "expected": expected })
    );
}

fn sha256(bytes: &[u8]) -> String {
    use std::fmt::Write;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut out, byte| {
            write!(out, "{byte:02x}").unwrap();
            out
        })
}

#[test]
fn actual_check_producers_emit_check_binding_cases() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("fair-lock.model");
    let trace = directory.path().join("witness.trace");
    fs::write(&model, FAIR_LOCK).unwrap();
    let run = |arguments: &[&str], exit| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .args(["--solver", "exhaustive"])
            .args(arguments)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(exit), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    let witness = run(
        &[
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--json-v2",
            "--trace",
            trace.to_str().unwrap(),
        ],
        0,
    );
    let checked = Report::decode(witness.as_bytes()).unwrap();
    let digest = sha256(&fs::read(trace).unwrap());
    let mut absent_witness = serde_json::to_value(checked).unwrap();
    assert_eq!(absent_witness["trace"]["status"], "saved");
    assert_eq!(absent_witness["trace"]["sha256"], digest);
    emit("check-v2", "saved-cli-witness", &witness, true);

    assert!(absent_witness["result"]["evidence"]["witness"].is_object());
    absent_witness["result"]["evidence"]["witness"] = Value::Null;
    let invalid = absent_witness.to_string();
    assert!(Report::decode(invalid.as_bytes()).is_err());
    emit("check-v2", "saved-trace-without-witness", &invalid, false);

    let batch = run(&["--all", "--json-v2"], 1);
    let envelope = Envelope::decode(batch.as_bytes()).unwrap();
    assert_eq!(envelope.rows.len(), 5);
    emit("check-all-v2", "unfiltered-cli-batch", &batch, true);

    let selected = run(
        &[
            "--all",
            "--scenario",
            "Strong",
            "--json",
            "--work-limit",
            "0",
        ],
        3,
    );
    let envelope = Envelope::decode(selected.as_bytes()).unwrap();
    assert_eq!(envelope.rows.len(), 2);
    assert_eq!(envelope.totals.cutoffs.0, 2);
    emit("check-all-v2", "selected-cli-cutoff", &selected, true);
}

#[test]
fn actual_study_producer_emits_check_binding_cases() {
    let mut session = Session::default();
    for (name, limit, verdicts) in [
        ("native-shared-study", "5000", ["violation", "holds"]),
        ("native-study-cutoff", "0", ["cutoff", "cutoff"]),
    ] {
        let request = json!({
            "operation": "study_safety_batch", "source": SHARED,
            "filters": {"scenarios": ["S"], "properties": ["Pending", "WellTyped"]},
            "share_safety": true, "solver": "exhaustive", "work_limit": limit,
        });
        let bytes = session.execute_json(&request.to_string());
        assert_eq!(
            session.presentation_sha256().unwrap(),
            sha256(bytes.as_bytes()),
        );
        let mut reply: Value = serde_json::from_str(&bytes).unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        let report = reply["report"].take();
        let text = report.to_string();
        let typed: StudyBatchReport<'_> = serde_json::from_str(&text).unwrap();
        assert_eq!(typed.rows.len(), 2);
        assert_eq!(typed.work_limit_per_query.0, limit.parse::<u64>().unwrap());
        assert_eq!(typed.shared_groups.0, 1);
        for (row, verdict) in report["rows"].as_array().unwrap().iter().zip(verdicts) {
            assert_eq!(row["check"]["result"]["verdict"], verdict);
        }
        assert_eq!(
            report["rows"][0]["trace"]
                .get("status")
                .and_then(Value::as_str),
            (limit != "0").then_some("encoded"),
        );
        emit("study-safety-batch-v1", name, &text, true);
    }
}
