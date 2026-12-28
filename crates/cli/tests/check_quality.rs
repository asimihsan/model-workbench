use std::{fs, process::Command};

#[test]
fn ordinary_batch_can_explain_a_holding_property_with_an_absent_trigger() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("quiet.model");
    fs::write(
        &model,
        include_str!("../../workbench/tests/fixtures/quiet_check.model"),
    )
    .unwrap();
    let invoke = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .arg("--all")
            .args(flags)
            .output()
            .unwrap()
    };
    let ordinary = invoke(&["--solver", "exhaustive"]);
    let observed = invoke(&["--quality"]);
    assert!(ordinary.status.success());
    assert!(
        observed.status.success(),
        "{:?}",
        String::from_utf8_lossy(&observed.stderr)
    );
    let ordinary = String::from_utf8(ordinary.stdout).unwrap();
    let observed = String::from_utf8(observed.stdout).unwrap();
    let verdicts: Vec<_> = observed
        .lines()
        .filter(|line| {
            !line.starts_with("quality")
                && !line.starts_with("  response")
                && !line.starts_with("  action")
        })
        .collect();
    assert_eq!(verdicts, ordinary.lines().collect::<Vec<_>>());
    assert!(observed.lines().any(|row| row.starts_with("quality")
        && row.contains(" in NeverStarts trigger=absent exhaustive=true")));
    assert!(
        observed.lines().any(|row| row.starts_with("quality")
            && row.contains(" in StartsWithoutRule trigger=observed"))
    );

    assert_eq!(invoke(&["--quality", "--json"]).status.code(), Some(2));
    let cutoff = invoke(&["--quality", "--work-limit", "0"]);
    assert_eq!(cutoff.status.code(), Some(3));
    let cutoff = String::from_utf8(cutoff.stdout).unwrap();
    assert!(
        cutoff
            .lines()
            .any(|line| line.starts_with("quality") && line.contains("trigger=unknown"))
    );
    assert!(!cutoff.contains("trigger=absent"));
}

#[test]
fn ordinary_batch_identifies_the_unexercised_rollback_guarantee() {
    let source = include_str!("../../../examples/rollback/rollback.model");
    let broken = source.replacen("when queueCanTake", "when false and queueCanTake", 1);
    assert_ne!(broken, source);
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("rollback.model");
    let invoke = |source: &str, flags: &[&str]| {
        fs::write(&path, source).unwrap();
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .args(["check"])
            .arg(&path)
            .args(["--all", "--quality"])
            .args(flags)
            .output()
            .unwrap()
    };
    let render = |output: std::process::Output| String::from_utf8(output.stdout).unwrap();
    let broken_report = render(invoke(&broken, &[]));
    assert!(
        broken_report.lines().any(|row| {
            !row.starts_with("quality")
                && row.contains("ConvergedWhenQuiescent in fifo")
                && row.contains("holds")
        }),
        "{broken_report}"
    );
    if cfg!(not(feature = "branch-coverage")) {
        assert!(
            broken_report.contains("branches=unsupported"),
            "{broken_report}"
        );
        return;
    }
    let normal = render(invoke(source, &[]));
    assert!(
        normal.contains("action deliver status=changing"),
        "{normal}"
    );
    assert!(
        broken_report.contains("action deliver status=disabled named=0 changing=0"),
        "{broken_report}"
    );

    assert!(
        normal.contains("antecedent_false=observed antecedent_true=observed"),
        "{normal}"
    );
    assert!(
        broken_report.contains("antecedent_false=observed antecedent_true=absent"),
        "{broken_report}"
    );
    let cutoff = invoke(&broken, &["--work-limit", "0"]);
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    let cutoff = render(cutoff);
    assert!(
        cutoff.contains("antecedent_false=unknown antecedent_true=unknown"),
        "{cutoff}"
    );
    assert!(!cutoff.contains("=absent"), "{cutoff}");
    assert!(
        cutoff.contains("action deliver status=unknown named=0 changing=0"),
        "{cutoff}"
    );
    assert!(!cutoff.contains("status=disabled"), "{cutoff}");
}
