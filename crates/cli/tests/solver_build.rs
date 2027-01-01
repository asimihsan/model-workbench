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
            .args(["--scenario", "S", "--property", "Valid"])
            .args(extra)
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
        (output.status.code(), report)
    };
    let (status, ordinary) = check(&["--json-v1"]);
    assert_eq!(status, Some(0));
    assert_eq!(ordinary["schema"], "model-workbench/check/v1");
    assert_eq!(ordinary["result"]["verdict"], "holds");

    let (status, owned) = check(&["--solver", "owned", "--json-v1"]);
    let (latest_status, latest) = check(&["--solver", "owned", "--json"]);
    assert_eq!(latest_status, status);
    assert_eq!(latest["schema"], "model-workbench/check/v2");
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
            .args(["--json-v1"])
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
            "cannot be used multiple times",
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

#[test]
fn json_and_legacy_formats_preserve_single_and_batch_status() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("flags.model");
    fs::write(&file, SOURCE).unwrap();
    let check = |selection: &[&str], extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&file)
            .args(selection)
            .args(extra)
            .output()
            .unwrap()
    };
    for selection in [
        ["--scenario", "S", "--property", "Valid"].as_slice(),
        &["--all"],
    ] {
        for (rest, code) in [([].as_slice(), 0), (&["--work-limit", "0"], 3)] {
            let args = |flag| {
                [flag]
                    .into_iter()
                    .chain(rest.iter().copied())
                    .collect::<Vec<_>>()
            };
            let latest = check(selection, &args("--json"));
            let legacy = check(selection, &args("--json-v1"));
            assert_eq!(latest.status.code(), Some(code));
            assert_eq!(legacy.status, latest.status);
            let versioned: serde_json::Value = serde_json::from_slice(&latest.stdout).unwrap();
            let pinned: serde_json::Value = serde_json::from_slice(&legacy.stdout).unwrap();
            let prefix = if selection == ["--all"] {
                "check-all"
            } else {
                "check"
            };
            assert_eq!(versioned["schema"], format!("model-workbench/{prefix}/v2"));
            assert_eq!(pinned["schema"], format!("model-workbench/{prefix}/v1"));
        }
        for incompatible in ["--json", "--json-v1"] {
            let failed = check(selection, &["--json-v1", incompatible]);
            assert_eq!(failed.status.code(), Some(2));
        }
    }
    let obsolete = check(&["--scenario", "S", "--property", "Valid"], &["--json-v2"]);
    assert_eq!(obsolete.status.code(), Some(2), "{obsolete:?}");
    assert!(obsolete.stdout.is_empty(), "{obsolete:?}");
    assert!(String::from_utf8_lossy(&obsolete.stderr).contains("unexpected argument '--json-v2'"));
    let artifact = directory.path().join("unsupported-v2-diagram.mmd");
    let failed = check(
        &["--scenario", "S", "--property", "Valid"],
        &["--json", "--mermaid", artifact.to_str().unwrap()],
    );
    assert_eq!(failed.status.code(), Some(2));
    assert!(
        String::from_utf8(failed.stderr)
            .unwrap()
            .contains("Use --json-v1")
    );
    assert!(!artifact.exists());
}
