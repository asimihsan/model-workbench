#![cfg(feature = "model-session-study")]

use serde_json::{Value, json};

const SOURCE: &str = include_str!("../../../examples/durable-inbox/durable_inbox.model");
const MAPPING: &str = include_str!("../../../examples/durable-inbox/recordings/mapping.json");
const ATOMIC: &str =
    include_str!("../../../examples/durable-inbox/recordings/atomic.recording.json");
const VOLATILE: &str = include_str!(
    "../../../examples/durable-inbox/recordings/volatile_after_restart.recording.json"
);
const TIMEOUT: &str =
    include_str!("../../../examples/durable-inbox/recordings/observation_timeout.recording.json");

fn request(recording: &str, limit: u64) -> Value {
    json!({"operation":"check_recording","source":SOURCE,"scenario":"Safe",
        "mapping_kind":"observation","mapping":MAPPING,"recording":recording,
        "work_limit":limit.to_string()})
}

fn run(input: &Value) -> Value {
    use sha2::{Digest, Sha256};
    let mut session = model_workbench::wire::Session::default();
    let bytes = session.execute_json(&input.to_string());
    let answer: Value = serde_json::from_str(&bytes).unwrap();
    let expected = (answer["ok"] == true).then(|| {
        assert_eq!(bytes, answer.to_string());
        Sha256::digest(bytes.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    });
    assert_eq!(session.presentation_sha256(), expected);
    answer
}

#[test]
fn sqlite_observations_survive_the_wire_at_the_exact_native_boundary() {
    for (recording, cost, status) in [
        (ATOMIC, 2559, "matched"),
        (VOLATILE, 799, "mismatch"),
        (TIMEOUT, 484, "unresolved"),
    ] {
        for limit in [cost - 1, cost, cost + 1, 5_000_000] {
            let answer = run(&request(recording, limit));
            assert_eq!(answer["ok"], true, "{answer}");
            let report = &answer["report"];
            assert_eq!(report["work_limit"], limit.to_string());
            let result = &report["result"];
            if limit < cost {
                assert_eq!(result["status"], "unresolved");
                assert_ne!(result["reason"], "interrupted");
                continue;
            }
            assert_eq!(report["work"], cost.to_string());
            assert_eq!(result["status"], status);
            match status {
                "matched" => assert_eq!(result["steps"], 7),
                "mismatch" => {
                    assert_eq!(result["step"], 2);
                    assert_eq!(result["observed"]["command"], "deliver");
                    assert_eq!(result["observed"]["fields"][1]["name"], "inbox");
                    assert_eq!(result["observed"]["fields"][1]["value"]["value"], json!([]));
                }
                _ => assert_eq!(result["reason"], "interrupted"),
            }
        }
    }
}

#[test]
fn reject_misbound_oversize_and_duplicate_input_before_reporting_conformance() {
    for (key, value) in [
        ("mapping_kind", "operation".into()),
        ("mapping_kind", "unknown".into()),
        ("scenario", "Other".into()),
        ("source", format!("{SOURCE}\n")),
        ("mapping", format!("{MAPPING} ")),
        (
            "recording",
            ATOMIC.replacen('{', r#"{"scenario":"Safe","#, 1),
        ),
        (
            "mapping",
            MAPPING.replacen('{', r#"{"revision":"other","#, 1),
        ),
        ("recording", format!("{ATOMIC}{}", " ".repeat(256 * 1024))),
        ("mapping", format!("{MAPPING}{}", " ".repeat(64 * 1024))),
    ] {
        let mut input = request(ATOMIC, 5000000);
        input[key] = json!(value);
        let answer = run(&input);
        assert_eq!(answer["ok"], false, "{key}");
        assert!(answer.get("report").is_none());
    }
}

#[test]
fn mapping_size_and_duplicate_checks_are_independent_of_the_digest() {
    use sha2::{Digest, Sha256};
    let valid = format!("{MAPPING}{}", " ".repeat(65536 - MAPPING.len()));
    for (mapping, accepted) in [
        (format!("{valid} "), false),
        (MAPPING.replacen('{', r#"{"revision":"other","#, 1), false),
        (valid, true),
    ] {
        let mut recording: Value = serde_json::from_str(ATOMIC).unwrap();
        recording["mapping_sha256"] = json!(
            Sha256::digest(mapping.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let mut input = request(&recording.to_string(), 5_000_000);
        input["mapping"] = json!(mapping);
        let answer = run(&input);
        assert_eq!(answer["ok"], accepted, "{answer}");
        if accepted {
            assert_eq!(answer["report"]["result"]["status"], "matched");
        }
    }
}
