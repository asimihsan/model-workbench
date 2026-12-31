use super::{Command, decode, execute, fs};

const MODEL: &str = include_str!("../../../../examples/session-reads/session_reads.model");
const LESSON: &str = include_str!("../../../../site/docs/session-reads.md");

#[test]
fn expected_failover_violations_pass_but_a_changed_expectation_fails() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("notice.model");
    let trace = dir.path().join("stale-read.json");
    fs::write(&model, MODEL).unwrap();
    let check = |scenario: &str, property: &str, save: bool| {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
        cli.arg("check")
            .arg(&model)
            .args(["--scenario", scenario, "--property", property]);
        if save {
            cli.arg("--trace").arg(&trace);
        }
        cli.output().unwrap()
    };
    for (scenario, property, save) in [
        ("Immediate", "ReadsOwnWrite", true),
        ("CopyPossible", "AuthorGetsReply", false),
    ] {
        let output = check(scenario, property, save);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("expect=violation met"));
    }
    let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(&model)
        .arg(&trace)
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");
    let output = execute(
        &model,
        "ReadsOwnWrite",
        "Immediate",
        "SessionOnly",
        &["--baseline-trace", trace.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
    let report = decode(&output.stdout);
    assert_eq!(report["baseline"]["replay"]["status"], "verified");
    assert_eq!(report["baseline"]["replay"]["calls"], 4);
    assert_eq!(report["assessment"]["path"]["blocked_step"]["call"], 4);
    assert_eq!(report["alternative"]["result"]["verdict"], "holds");

    let wrong = MODEL.replace("in Immediate expect violation", "in Immediate expect holds");
    fs::write(&model, wrong).unwrap();
    let unmet = check("Immediate", "ReadsOwnWrite", false);
    assert_eq!(unmet.status.code(), Some(1), "{unmet:?}");
    assert!(
        !LESSON.contains("|| test \"$?\" -eq 1"),
        "Do not mask an unmet expectation"
    );
}
