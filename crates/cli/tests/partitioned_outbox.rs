//! A local safety claim still depends on another order if it can clear the marker.
#![cfg(feature = "behavioral-reduction-study")]

use model_workbench::Document;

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
        assert_duplicate(&document, &trace, "acknowledgeSecond", "first");
    }
}

fn assert_duplicate(document: &Document, trace: &Path, ack: &str, order: &str) {
    let witness = model_workbench::replay(document, &fs::read(trace).unwrap(), None)
        .unwrap()
        .witness;
    let acknowledgement = witness
        .steps
        .iter()
        .position(|step| step.action == ack)
        .unwrap();
    let before = &witness.steps[acknowledgement - 1].destination;
    let marker = format!("{order}Marker");
    assert!(before.iter().any(|binding| {
        binding.name == marker && binding.value == model_workbench_protocol::Value::Bool(true)
    }));
    let cleared_marker = witness.steps[acknowledgement]
        .changes(before)
        .find(|binding| binding.name == marker)
        .unwrap();
    assert_eq!(
        cleared_marker.value,
        model_workbench_protocol::Value::Bool(false)
    );

    let duplicate = witness.steps.last().unwrap();
    let delivery = match order {
        "first" => "deliverFirst",
        "second" => "deliverSecond",
        _ => unreachable!(),
    };
    assert_eq!(duplicate.action, delivery);
    let effects = duplicate
        .destination
        .iter()
        .find(|binding| binding.name == format!("{order}Effects"))
        .unwrap();
    assert_eq!(effects.value.to_string(), "Twice");
}

#[cfg(feature = "shared-safety-study")]
#[test]
fn reduced_batch_keeps_cross_order_violations_in_their_own_queries() {
    use model_workbench_protocol::reduced_safety_batch::Envelope;
    use serde_json::{Value, json};

    let directory = tempfile::tempdir().unwrap();
    let source_path = directory.path().join("partitioned.model");
    let original = "  check AtMostOnceForFirst in Deployment expect holds";

    for affected in [None, Some("First"), Some("Second")] {
        let (first_expected, second_expected, source) = match affected {
            Some("First") => (
                "violation",
                "holds",
                SOURCE.replace(
                    "second := Acknowledged",
                    "second := Acknowledged\n    firstMarker := false",
                ),
            ),
            Some("Second") => (
                "holds",
                "violation",
                SOURCE.replace(
                    "first := Acknowledged",
                    "first := Acknowledged\n    secondMarker := false",
                ),
            ),
            _ => ("holds", "holds", SOURCE.to_owned()),
        };
        let first = ("AtMostOnceForFirst", first_expected);
        let second = ("AtMostOnceForSecond", second_expected);

        for properties in [[first, second], [second, first]] {
            let checks = properties
                .map(|(property, expected)| {
                    format!("  check {property} in Deployment expect {expected}")
                })
                .join("\n");
            let source = source.replace(
                original,
                &format!("  invariant AtMostOnceForSecond = secondEffects != Twice\n{checks}"),
            );
            fs::write(&source_path, &source).unwrap();
            let document = model_workbench::prepare(&source).unwrap();
            let selections = properties.map(|(property, _)| property);
            let completed = model_workbench::try_check_shared_reduced_safety(
                &document,
                "Deployment",
                &selections,
                5_000_000,
                true,
            )
            .unwrap();
            assert_eq!(completed.traversals.len(), 2);
            assert!(
                completed
                    .traversals
                    .iter()
                    .any(|traversal| traversal.requests == [0])
            );
            assert!(
                completed
                    .traversals
                    .iter()
                    .any(|traversal| traversal.requests == [1])
            );

            let violating = properties
                .iter()
                .position(|(_, expected)| *expected == "violation");
            let limits = if let Some(i) = violating {
                let exact = model_workbench::check_reduced_safety(
                    &document,
                    "Deployment",
                    properties[i].0,
                    &[],
                    5_000_000,
                    true,
                )
                .unwrap()
                .projection
                .stats
                .work;
                vec![(exact - 1, true), (exact, false)]
            } else {
                vec![(5_000_000, false)]
            };

            for (limit, cutoff) in limits {
                let allowance = limit.to_string();
                let isolated_dir = tempfile::tempdir_in(directory.path()).unwrap();
                let shared_dir = tempfile::tempdir_in(directory.path()).unwrap();
                let read_batch = |traces: &Path, shared| {
                    let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
                    command
                        .arg("check")
                        .arg(&source_path)
                        .args([
                            "--all",
                            "--json",
                            "--reduce-safety",
                            "--work-limit",
                            &allowance,
                            "--trace-dir",
                        ])
                        .arg(traces);
                    if shared {
                        command.arg("--share-safety");
                    }
                    let output = command.output().unwrap();
                    assert_eq!(
                        output.status.code(),
                        Some(if cutoff { 3 } else { 0 }),
                        "{output:?}"
                    );
                    Envelope::decode(&output.stdout).unwrap();
                    serde_json::from_slice::<Value>(&output.stdout).unwrap()
                };
                let isolated = read_batch(isolated_dir.path(), false);
                let shared = read_batch(shared_dir.path(), true);
                assert_eq!(shared["rows"], isolated["rows"]);
                assert_eq!(shared["totals"], isolated["totals"]);

                for (index, (property, expected)) in properties.iter().enumerate() {
                    let row = &shared["rows"][index];
                    assert_eq!(row["query"]["property"], *property);
                    let verdict = &row["check"]["result"]["verdict"];
                    if cutoff && violating == Some(index) {
                        assert_eq!(*verdict, json!({"kind": "cutoff", "reason": "replay"}));
                    } else {
                        assert_eq!(verdict["kind"], *expected);
                    }

                    let file = format!("Deployment-{property}.trace.json");
                    let shared_trace = shared_dir.path().join(&file);
                    let isolated_trace = isolated_dir.path().join(&file);
                    if !cutoff && violating == Some(index) {
                        assert_eq!(
                            fs::read(&shared_trace).unwrap(),
                            fs::read(&isolated_trace).unwrap()
                        );
                        let (ack, order) = if affected == Some("First") {
                            ("acknowledgeSecond", "first")
                        } else {
                            ("acknowledgeFirst", "second")
                        };
                        assert_duplicate(&document, &shared_trace, ack, order);
                    } else {
                        assert!(!shared_trace.exists());
                        assert!(!isolated_trace.exists());
                    }
                }
            }
        }
    }
}
