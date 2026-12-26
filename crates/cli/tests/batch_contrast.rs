use std::{fs, path::Path, process::Command};

use serde_json::Value;

const SOURCE: &str = "model Step {
    const repaired: Bool
    var broken: Bool
    init { not broken }
    action proceed() when not broken { broken := not repaired }
    invariant Safe = not broken
    scenario Original { bind repaired = false }
    scenario Repaired { bind repaired = true }
    scenario Unchanged extends Original {}
    check Safe in Original expect violation
}";

fn contrast(model: &Path, extra: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("contrast")
        .arg(model)
        .args([
            "--mode",
            "behavior",
            "--baseline",
            "Original",
            "--property",
            "Safe",
            "--json",
        ])
        .args(extra)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_batch_replays_one_baseline_and_keeps_independent_alternative_verdicts() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("original.model");
    let derived = root.path().join("derived.model");
    let traces = root.path().join("traces");
    fs::write(&source, SOURCE).unwrap();
    let batch = contrast(
        &source,
        &[
            "--alternative",
            "Repaired",
            "--alternative",
            "Unchanged",
            "--ad-hoc",
            "--derived-model",
            derived.to_str().unwrap(),
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        0,
    );
    assert_eq!(batch["schema"], "model-workbench/contrast-batch/v1");
    assert_eq!(batch["status"], "complete");
    assert_eq!(
        batch["rows"][0]["contrast"]["baseline"]["origin"],
        "generated"
    );
    assert_eq!(
        batch["rows"][1]["contrast"]["baseline"]["origin"],
        "supplied"
    );
    let first = traces.join("01/01-baseline.trace.json");
    let second = traces.join("02/01-baseline.trace.json");
    assert_eq!(fs::read(&first).unwrap(), fs::read(second).unwrap());
    for (index, (name, verdict)) in [("Repaired", "holds"), ("Unchanged", "violation")]
        .into_iter()
        .enumerate()
    {
        let single = contrast(
            &derived,
            &[
                "--alternative",
                name,
                "--baseline-trace",
                first.to_str().unwrap(),
            ],
            0,
        );
        let from_batch = &batch["rows"][index]["contrast"];
        assert_eq!(from_batch["assessment"], single["assessment"]);
        assert_eq!(from_batch["alternative"]["result"]["verdict"], verdict);
        assert_eq!(
            from_batch["alternative"]["result"],
            single["alternative"]["result"]
        );
    }

    let cutoff = contrast(
        &derived,
        &[
            "--alternative",
            "Repaired",
            "--alternative",
            "Unchanged",
            "--work-limit",
            "0",
        ],
        3,
    );
    assert_eq!(cutoff["status"], "cutoff");
    assert_eq!(cutoff["known_work"], "0");
    assert_eq!(cutoff["rows"][0]["status"], "unstarted");
    assert_eq!(cutoff["rows"][1]["status"], "unstarted");
}
