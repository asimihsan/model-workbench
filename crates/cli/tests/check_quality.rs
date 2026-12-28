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
    let ordinary = invoke(&[]);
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
        .filter(|line| !line.starts_with("quality") && !line.starts_with("  response"))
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
