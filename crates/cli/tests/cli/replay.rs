use std::fs;

use super::support::{LOCK, PACKAGES, ROLLBACK, assert_run};

#[test]
fn trace_is_replayable_and_existing_file_is_preserved() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("trace.json");
    let trace = path.to_str().unwrap();
    let check = [
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "BothWaiting",
        "--trace",
        trace,
    ];
    assert_run(&check, 0, &["verdict=found"]);
    let before = fs::read(&path).unwrap();
    assert_run(&["replay", LOCK, trace], 0, &["verdict=valid-replay"]);
    assert_run(
        &["replay", LOCK, trace, "--work-limit", "0"],
        3,
        &["cutoff"],
    );
    assert_run(&["replay", ROLLBACK, trace], 2, &["source digest"]);
    assert_run(&check, 2, &["cannot publish"]);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn discovers_an_instance_and_replays_a_generated_path() {
    assert_run(
        &[
            "check",
            PACKAGES,
            "--scenario",
            "inferred",
            "--property",
            "VersionClash",
            "--work-limit",
            "100000000",
        ],
        0,
        &[
            "verdict=instance-found",
            "transition_work=0",
            "instance name=",
            "@Package#0",
        ],
    );
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("generated.json");
    let path = trace.to_str().unwrap();
    assert_run(
        &[
            "check",
            PACKAGES,
            "--scenario",
            "inferred",
            "--property",
            "InstalledDependencies",
            "--work-limit",
            "100000000",
            "--trace",
            path,
        ],
        1,
        &["verdict=violation", "instance name=", "install("],
    );
    assert_run(
        &["replay", PACKAGES, path],
        0,
        &["verdict=valid-replay", "instance name="],
    );
}

#[test]
fn temporal_lasso_uses_the_same_check_and_replay_commands() {
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("fair.json");
    let path = trace.to_str().unwrap();
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "NoStarvation",
            "--trace",
            path,
        ],
        1,
        &[
            "verdict=violation",
            "states=8",
            "trigger at state",
            "loop starts at state",
        ],
    );
    assert_run(
        &["replay", LOCK, path],
        0,
        &["verdict=valid-replay", "loop starts at state"],
    );
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Strong",
            "--property",
            "NoStarvation",
        ],
        0,
        &["verdict=holds", "states=8"],
    );
}

#[test]
fn retry_exchange_replays_success_double_apply_and_starvation() {
    let model = "examples/retry-ack/retry_ack.model";
    let temp = tempfile::tempdir().unwrap();
    for (scenario, property, exit, verdict, action) in [
        ("Strong", "Completed", 0, "verdict=found", "receiveAck()"),
        (
            "Broken",
            "AtMostOnce",
            1,
            "verdict=violation",
            "effect=Repeated",
        ),
        (
            "Weak",
            "EventuallyAcked",
            1,
            "verdict=violation",
            "loop starts at state",
        ),
    ] {
        let trace = temp.path().join(format!("{scenario}.json"));
        let path = trace.to_str().unwrap();
        assert_run(
            &[
                "check",
                model,
                "--scenario",
                scenario,
                "--property",
                property,
                "--trace",
                path,
            ],
            exit,
            &[verdict, action],
        );
        assert_run(
            &["replay", model, path],
            0,
            &["verdict=valid-replay", action],
        );
    }
    assert_run(
        &[
            "check",
            model,
            "--scenario",
            "Strong",
            "--property",
            "EventuallyAcked",
        ],
        0,
        &["verdict=holds", "states=15", "named_edges=22"],
    );
}
