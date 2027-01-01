use std::fs;

use super::support::{LOCK, PACKAGES, ROLLBACK, assert_run, command, repo_root, run};

#[test]
fn all_fixed_queries_render_verdict_and_evidence() {
    for (file, scenario, property, exit, evidence) in [
        (
            LOCK,
            "Weak",
            "BothWaiting",
            0,
            &["verdict=found", "request(c=alice)", "request(c=bob)"][..],
        ),
        (
            LOCK,
            "Weak",
            "MutualExclusion",
            0,
            &["verdict=holds", "states=8"],
        ),
        (
            LOCK,
            "Strong",
            "MutualExclusion",
            0,
            &["verdict=holds", "states=8"],
        ),
        (
            ROLLBACK,
            "fifo",
            "Quiescent",
            0,
            &["verdict=found", "deliver("],
        ),
        (
            ROLLBACK,
            "reorderable",
            "Quiescent",
            0,
            &["verdict=found", "deliver("],
        ),
        (
            ROLLBACK,
            "fifo",
            "ConvergedWhenQuiescent",
            0,
            &["verdict=holds", "states=6"],
        ),
        (
            ROLLBACK,
            "reorderable",
            "ConvergedWhenQuiescent",
            1,
            &["verdict=violation", "intent={bus: V1}", "running={bus: V2}"],
        ),
        (
            PACKAGES,
            "fixture",
            "InstalledDependencies",
            1,
            &[
                "verdict=violation",
                "install(p=app)",
                "install(p=lib2)",
                "installed={app, lib2}",
            ],
        ),
    ] {
        assert_run(
            &[
                "check",
                file,
                "--scenario",
                scenario,
                "--property",
                property,
            ],
            exit,
            evidence,
        );
    }
}

#[test]
fn cli_uses_separate_input_and_cutoff_exit_codes() {
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--work-limit",
            "0",
        ],
        3,
        &["verdict=cutoff", "work=0"],
    );
    assert_run(
        &["check", LOCK, "--scenario", "Weak"],
        2,
        &["missing --property"],
    );
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("invalid.model");
    fs::write(&path, [0xff]).unwrap();
    assert_run(
        &[
            "check",
            path.to_str().unwrap(),
            "--scenario",
            "S",
            "--property",
            "P",
        ],
        2,
        &["not UTF-8"],
    );
}

#[test]
fn closed_output_pipe_is_an_io_error() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("closed-pipe.json");
    let output = command()
        .args([
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--trace",
        ])
        .arg(&trace)
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("cannot write report")
    );
    assert_run(
        &["replay", LOCK, trace.to_str().unwrap()],
        0,
        &["verdict=valid-replay"],
    );
}

#[test]
fn bounded_invariant_progress_is_opt_in_for_one_check() {
    const MODEL: &str = "examples/two-phase-commit/two_phase_commit.model";
    let path = repo_root().join(MODEL);
    let document = model_workbench::prepare(&fs::read_to_string(path).unwrap()).unwrap();
    let complete = model_workbench::check(&document, "Safe", "Consistent", None).unwrap();
    assert_eq!(complete.outcome, model_workbench::Outcome::Holds);
    let limit = (complete.stats.work / 2).to_string();
    let mut args = vec![
        "check",
        MODEL,
        "--scenario",
        "Safe",
        "--property",
        "Consistent",
        "--work-limit",
        &limit,
    ];
    let ordinary = run(&args);
    assert_eq!(ordinary.status.code(), Some(3));
    args.push("--progress");
    let observed = run(&args);
    assert_eq!(observed.status.code(), Some(3));
    assert_eq!(observed.stderr, ordinary.stderr);
    let ordinary = String::from_utf8(ordinary.stdout).unwrap();
    let observed = String::from_utf8(observed.stdout).unwrap();
    assert!(observed.starts_with(&ordinary), "{observed}");
    assert!(observed.contains("verdict=cutoff"), "{observed}");
    assert!(observed.contains("progress=invariant-cutoff"), "{observed}");
    assert!(observed.contains("predicate_checked="), "{observed}");
    assert!(
        observed.contains("active_instance_checked_through_depth="),
        "{observed}"
    );

    assert_run(
        &["check", MODEL, "--all", "--progress"],
        2,
        &["--all cannot be combined with --progress"],
    );
    let complete = run(&[
        "check",
        MODEL,
        "--scenario",
        "Safe",
        "--property",
        "Consistent",
        "--progress",
    ]);
    assert_eq!(complete.status.code(), Some(0));
    assert!(
        !String::from_utf8(complete.stdout)
            .unwrap()
            .contains("progress=")
    );
}
