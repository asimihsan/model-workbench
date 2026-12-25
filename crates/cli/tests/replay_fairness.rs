use std::{
    path::PathBuf,
    process::{Command, Output},
};

const LOCK: &str = "examples/fair-lock/fair_lock.model";

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn explain_fairness_appends_facts_to_a_validated_temporal_replay() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("weak.trace");
    let path = trace.to_str().unwrap();
    assert_eq!(
        run(&[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "NoStarvation",
            "--trace",
            path
        ])
        .status
        .code(),
        Some(1),
    );

    let ordinary = run(&["replay", LOCK, path]);
    assert!(ordinary.status.success());
    let explained = run(&["replay", LOCK, path, "--explain-fairness"]);
    assert!(explained.status.success());
    let output = std::str::from_utf8(&explained.stdout).unwrap();
    assert!(explained.stdout.starts_with(&ordinary.stdout));
    assert!(output.contains("fairness-loop start-state="));
    assert!(output.contains("positions-truncated=false"));
    assert!(output.contains("rules-truncated=false"));
    assert!(output.contains("kind=weak action=acquire(c="));
    assert!(output.contains("reason=not-continuously-enabled"));
    assert!(output.contains("disabled-at=["));
    assert!(output.contains("disabling-edges="));
    assert!(output.contains("disabled-by source-state="));

    let guarded = run(&["replay", LOCK, path, "--explain-guards", "0"]);
    assert!(guarded.status.success());
    assert!(guarded.stdout.starts_with(&explained.stdout));
    let guard_output = std::str::from_utf8(&guarded.stdout[explained.stdout.len()..]).unwrap();
    assert!(guard_output.starts_with("fairness-guards work=0 exhausted=true"));
    assert!(guard_output.contains("status=cutoff"));

    let cutoff = run(&["replay", LOCK, path, "--work-limit", "0"]);
    let explained_cutoff = run(&[
        "replay",
        LOCK,
        path,
        "--work-limit",
        "0",
        "--explain-fairness",
    ]);
    assert_eq!(cutoff.status.code(), Some(3));
    assert_eq!(explained_cutoff.status, cutoff.status);
    assert_eq!(explained_cutoff.stdout, cutoff.stdout);
    assert_eq!(explained_cutoff.stderr, cutoff.stderr);
}

#[test]
fn explain_fairness_reports_that_finite_replay_has_no_loop() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("finite.trace");
    let path = trace.to_str().unwrap();
    assert!(
        run(&[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--trace",
            path
        ])
        .status
        .success()
    );
    let ordinary = run(&["replay", LOCK, path]);
    let explained = run(&["replay", LOCK, path, "--explain-fairness"]);
    assert!(ordinary.status.success());
    assert!(explained.status.success());
    assert_eq!(
        explained.stdout.strip_prefix(ordinary.stdout.as_slice()),
        Some(b"fairness=not-applicable\n".as_slice())
    );
}
