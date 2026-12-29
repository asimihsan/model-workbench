// SPDX-License-Identifier: MPL-2.0

use super::{Command, Path, Value, atom, digest, fs, json};
use model_workbench_protocol::recording::{decode_recording, decode_recording_check};

#[test]
fn saved_receiver_reports_agree_with_current_observation_matching() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sample = root.join("site/docs/inbox-sample");
    let model = root.join("examples/durable-inbox/durable_inbox.model");
    let mapping = sample.join("mapping.json");
    let mut observed = Vec::new();
    for (label, scenario, exit, status, position) in [
        ("a", "Safe", 1, "mismatch", 2),
        ("b", "Safe", 0, "matched", 7),
        ("c", "Split", 0, "matched", 5),
    ] {
        let recording = sample.join(format!("{label}.recording.json"));
        let bytes = fs::read(&recording).unwrap();
        let saved = fs::read(sample.join(format!("{label}.check.json"))).unwrap();
        decode_recording(&bytes).unwrap();
        decode_recording_check(&saved).unwrap();
        let history: Value = serde_json::from_slice(&bytes).unwrap();
        let original: Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(original["recording_sha256"], digest(&bytes));
        assert_eq!(
            original["mapping_sha256"],
            digest(&fs::read(&mapping).unwrap())
        );
        assert_eq!(
            original["source_sha256"],
            digest(&fs::read(&model).unwrap())
        );
        assert_eq!(
            original["implementation_revision"],
            "14b2657a8f9f26082d1e61023cf5c0fce5162d46"
        );
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check-recording")
            .arg(&model)
            .args(["--scenario", scenario, "--mapping"])
            .arg(&mapping)
            .arg("--recording")
            .arg(recording)
            .arg("--json")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(exit), "{output:?}");
        let current: Value = serde_json::from_slice(&output.stdout).unwrap();
        for field in [
            "scenario",
            "property",
            "instance",
            "recording_sha256",
            "source_sha256",
            "mapping_sha256",
            "mapping_revision",
            "implementation_revision",
            "completion",
            "result",
        ] {
            assert_eq!(current[field], original[field], "{label}/{field}");
        }
        assert_eq!(current["result"]["status"], status);
        let count = if exit == 0 { "steps" } else { "step" };
        assert_eq!(current["result"][count], position);
        observed.push(history);
    }
    let [split, repaired, permissive] = observed.as_slice() else {
        unreachable!()
    };
    // The application count comes from the recorded database observation,
    // independently of both the receiver's reply and the saved verdict.
    for (history, marker, count) in [
        (split, json!([]), "Repeated"),
        (repaired, json!([atom("Request", "First")]), "Once"),
    ] {
        for (command, expected) in [(2, "Once"), (5, count)] {
            assert_eq!(field(history, command, "inbox"), &marker);
            let applications = field(history, command, "applications").as_array().unwrap();
            let first = applications
                .iter()
                .find(|entry| entry[0] == atom("Request", "First"))
                .unwrap();
            assert_eq!(first[1], atom("Count", expected));
        }
    }
    assert_eq!(split["initial"], permissive["initial"]);
    assert_eq!(split["steps"], permissive["steps"]);
    assert_eq!(split["steps"][1]["reply"], "effect_committed");
    assert_eq!(split["steps"][4]["reply"], "effect_committed");
    assert_eq!(repaired["steps"][4]["reply"], "deduplicated");
}

fn field<'a>(history: &'a Value, command: usize, name: &str) -> &'a Value {
    let fields = history["steps"][command - 1]["destination"]
        .as_array()
        .unwrap();
    let binding = fields.iter().find(|item| item["name"] == name).unwrap();
    &binding["value"]["value"]
}
