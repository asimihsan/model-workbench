use std::{fs, path::Path, process::Command};

use serde_json::Value;

fn run(directory: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn retry_tutorial_checks_both_alternatives_against_the_replayed_trace() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let model = "retry_backlog.model";
    let trace = "retry.trace.json";
    fs::write(
        root.join(model),
        include_str!("../../../examples/retry-backlog/retry_backlog.model"),
    )
    .unwrap();

    let reachable = run(
        root,
        &[
            "check",
            model,
            "--scenario",
            "SharedCapacity",
            "--property",
            "FreshCompleted",
        ],
    );
    assert!(reachable.contains("found"), "{reachable}");
    let violation = run(
        root,
        &[
            "check",
            model,
            "--scenario",
            "SharedCapacity",
            "--property",
            "FreshCompletes",
            "--trace",
            trace,
        ],
    );
    assert!(violation.contains("violation"), "{violation}");
    run(root, &["replay", model, trace]);

    let fairness = run(
        root,
        &[
            "contrast",
            model,
            "--property",
            "FreshCompletes",
            "--baseline",
            "SharedCapacity",
            "--alternative",
            "StrongAdmission",
            "--baseline-trace",
            trace,
        ],
    );
    assert!(fairness.contains("assessment=excluded"), "{fairness}");
    assert!(fairness.contains("alternative verdict=holds"), "{fairness}");

    let behavior = run(
        root,
        &[
            "contrast",
            model,
            "--mode",
            "behavior",
            "--property",
            "FreshCompletes",
            "--baseline",
            "SharedCapacity",
            "--alternative",
            "ReservedCapacity",
            "--baseline-trace",
            trace,
            "--json",
        ],
    );
    let report: Value = serde_json::from_str(&behavior).unwrap();
    assert_eq!(
        report["assessment"]["path"]["blocked_step"]["action"],
        "enqueueRetry"
    );
    assert_eq!(report["alternative"]["result"]["verdict"], "holds");
}
