//! A local safety claim still depends on another order if it can clear the marker.
#![cfg(feature = "behavioral-reduction-study")]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const SOURCE: &str =
    include_str!("../../../examples/transactional-outbox/partitioned_outbox.model");

fn check(path: &Path, reduced: bool, trace: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
    command.arg("check").arg(path).args([
        "--scenario",
        "Deployment",
        "--property",
        "AtMostOnceForFirst",
        "--work-limit",
        "5000000",
    ]);
    if reduced {
        command.args(["--json", "--reduce-safety"]);
    } else {
        command.arg("--json-v1");
    }
    if let Some(trace) = trace {
        command.arg("--trace").arg(trace);
    }
    command.output().unwrap()
}

#[test]
fn reduced_check_keeps_cross_order_marker_updates() {
    let directory = tempfile::tempdir().unwrap();
    let isolated = directory.path().join("isolated.model");
    fs::write(&isolated, SOURCE).unwrap();
    let clearance = "second := Acknowledged";
    assert_eq!(SOURCE.matches(clearance).count(), 1);
    let defective = SOURCE
        .replace(
            clearance,
            "second := Acknowledged\n    firstMarker := false",
        )
        .replace("expect holds", "expect violation");
    let wrong_key = directory.path().join("wrong-key.model");
    fs::write(&wrong_key, &defective).unwrap();

    for reduced in [false, true] {
        let held = check(&isolated, reduced, None);
        assert!(held.status.success(), "{held:?}");
        let report: serde_json::Value = serde_json::from_slice(&held.stdout).unwrap();
        // Each independent order reaches New, Queued, Sent and Acknowledged.
        // Retries with a marker preserve Sent. The Cartesian product has 16
        // states. The first-order guarantee needs only the four local states.
        if reduced {
            let result = &report["check"]["result"];
            assert_eq!(result["verdict"]["kind"], "holds");
            assert_eq!(result["representatives"], "4");
        } else {
            let result = &report["result"];
            assert_eq!(result["verdict"], "holds");
            assert_eq!(result["stats"]["states"], "16");
        }

        let trace = directory.path().join(if reduced {
            "reduced.json"
        } else {
            "labeled.json"
        });
        let violated = check(&wrong_key, reduced, Some(&trace));
        assert!(violated.status.success(), "{violated:?}");
        let report: serde_json::Value = serde_json::from_slice(&violated.stdout).unwrap();
        if reduced {
            assert_eq!(report["check"]["result"]["verdict"]["kind"], "violation");
        } else {
            assert_eq!(report["result"]["verdict"], "violation");
        }

        let document = model_workbench::prepare(&defective).unwrap();
        let witness = model_workbench::replay(&document, &fs::read(&trace).unwrap(), None)
            .unwrap()
            .witness;
        let acknowledgement = witness
            .steps
            .iter()
            .position(|step| step.action == "acknowledgeSecond")
            .unwrap();
        let before = &witness.steps[acknowledgement - 1].destination;
        assert!(before.iter().any(|binding| {
            binding.name == "firstMarker"
                && binding.value == model_workbench_protocol::Value::Bool(true)
        }));
        let cleared_marker = witness.steps[acknowledgement]
            .changes(before)
            .find(|binding| binding.name == "firstMarker")
            .unwrap();
        assert_eq!(
            cleared_marker.value,
            model_workbench_protocol::Value::Bool(false)
        );

        let duplicate = witness.steps.last().unwrap();
        assert_eq!(duplicate.action, "deliverFirst");
        let effects = duplicate
            .destination
            .iter()
            .find(|binding| binding.name == "firstEffects")
            .unwrap();
        assert_eq!(effects.value.to_string(), "Twice");
    }
}
