use std::{fs, process::Command};

const SOURCE: &str = "model Flags {
    const flag: Bool
    fact Legal = flag
    invariant Valid = flag
    scenario S {}
    check Valid in S expect holds
}";

#[test]
fn available_owned_solver_does_not_change_the_exhaustive_default() {
    let enabled = cfg!(feature = "owned-structural-solver");
    if let Ok(expected) = std::env::var("MODEL_WORKBENCH_EXPECT_OWNED") {
        assert_eq!(expected, if enabled { "1" } else { "0" });
    }
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("flags.model");
    fs::write(&file, SOURCE).unwrap();
    let check = |extra: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&file)
            .args(["--scenario", "S", "--property", "Valid", "--json"])
            .args(extra)
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
        (output.status.code(), report)
    };
    let (status, ordinary) = check(&[]);
    assert_eq!(status, Some(0));
    assert_eq!(ordinary["schema"], "model-workbench/check/v1");
    assert_eq!(ordinary["result"]["verdict"], "holds");

    let (status, owned) = check(&["--solver", "owned"]);
    assert_eq!(owned["schema"], "model-workbench/owned-structural-check/v1");
    if enabled {
        assert_eq!(status, Some(0));
        assert_eq!(owned["outcome"], "holds");
    } else {
        assert_eq!(status, Some(2));
        assert_eq!(owned["diagnostic"]["kind"], "unsupported");
    }
}

#[test]
fn explicit_exhaustive_uses_the_ordinary_check_contract() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("flags.model");
    fs::write(&file, SOURCE).unwrap();
    let check = |selection: &[&str], extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&file)
            .args(selection)
            .args(["--json"])
            .args(extra)
            .output()
            .unwrap()
    };
    for selection in [
        ["--scenario", "S", "--property", "Valid"].as_slice(),
        &["--all"],
    ] {
        let ordinary = check(selection, &[]);
        assert_eq!(ordinary.status.code(), Some(0));
        let explicit = check(selection, &["--solver", "exhaustive"]);
        assert_eq!(explicit.status, ordinary.status);
        assert_eq!(explicit.stdout, ordinary.stdout);

        let cutoff = check(selection, &["--work-limit", "0"]);
        assert_eq!(cutoff.status.code(), Some(3));
        let explicit_cutoff = check(selection, &["--solver", "exhaustive", "--work-limit", "0"]);
        assert_eq!(explicit_cutoff.status, cutoff.status);
        assert_eq!(explicit_cutoff.stdout, cutoff.stdout);
    }

    let selection = ["--scenario", "S", "--property", "Valid"];
    for (arguments, message) in [
        (
            ["--solver", "exhaustive", "--solver", "owned"],
            "unexpected or repeated argument",
        ),
        (
            ["--solver", "exhaustive", "--proof-out", "proof.json"],
            "--proof-out requires --solver owned",
        ),
    ] {
        let invalid = check(&selection, &arguments);
        assert_eq!(invalid.status.code(), Some(2));
        assert!(String::from_utf8(invalid.stderr).unwrap().contains(message));
    }
}
