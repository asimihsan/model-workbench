use std::{path::PathBuf, process::Command};

const MODEL: &str = "examples/rack-failover/rack_failover.model";

fn run(args: &[&str], code: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}\n{stdout}\n{stderr}"
    );
    stdout
}

#[test]
fn cli_finds_and_replays_a_single_rack_a_outage() {
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("rack-failover.json");
    let trace = trace.to_str().unwrap();
    let output = run(
        &[
            "check",
            MODEL,
            "--scenario",
            "permissive",
            "--property",
            "Available",
            "--trace",
            trace,
        ],
        1,
    );
    assert!(output.contains("verdict=violation"), "{output}");
    assert!(output.contains("1. outage(r=A)"), "{output}");
    assert!(!output.contains("2. outage"), "{output}");
    let output = run(&["replay", MODEL, trace], 0);
    assert!(output.contains("verdict=valid-replay"), "{output}");

    let output = run(
        &[
            "check",
            MODEL,
            "--scenario",
            "guarded",
            "--property",
            "Available",
        ],
        0,
    );
    assert!(output.contains("verdict=holds"), "{output}");
}
