use std::{fs, path::Path, process::Command};

fn check(path: &Path, scenario: &str, property: &str, options: &[&str], code: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(path)
        .args([
            "--scenario",
            scenario,
            "--property",
            property,
            "--solver",
            "auto",
        ])
        .args(options)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn automatic_text_reports_the_exhaustive_path_and_its_cutoff() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("flags.model");
    fs::write(&model, super::SOURCE).unwrap();
    let report = check(&model, "S", "Valid", &[], 0);
    assert!(report.lines().any(|line| line == "solver=exhaustive"));
    let reason = if cfg!(feature = "owned-structural-solver") {
        "selection=small search space"
    } else {
        "selection=owned solver unavailable"
    };
    assert!(report.lines().any(|line| line == reason));
    assert!(
        report
            .lines()
            .any(|line| line.starts_with("verdict=holds "))
    );
    assert!(report.lines().any(|line| line == "expect=holds met"));
    let cutoff = check(&model, "S", "Valid", &["--work-limit", "0"], 3);
    assert!(
        cutoff
            .lines()
            .any(|line| line.starts_with("verdict=cutoff "))
    );
    assert!(cutoff.lines().any(|line| line == "expect=holds unresolved"));
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn automatic_text_reports_checked_evidence_even_if_publication_fails() {
    let model = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/structural-proof/publishing.model");
    let directory = tempfile::tempdir().unwrap();
    let proof = directory.path().join("proof.json");
    let options = ["--proof-out", proof.to_str().unwrap()];
    let report = check(&model, "S", "Valid", &options, 0);
    assert!(report.lines().any(|line| line == "solver=owned"));
    assert!(
        report
            .lines()
            .any(|line| line.starts_with("verdict=holds "))
    );
    assert!(
        report
            .lines()
            .any(|line| line == "evidence=checked-contradiction phase=target")
    );
    assert!(
        report
            .lines()
            .any(|line| line.starts_with("proof=saved sha256="))
    );
    assert!(proof.is_file());
    let collision = check(&model, "S", "Valid", &options, 2);
    assert!(
        collision
            .lines()
            .any(|line| line.starts_with("verdict=holds "))
    );
    assert!(
        collision
            .lines()
            .any(|line| line.starts_with("proof=failed "))
    );
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn automatic_text_reports_a_checked_facts_contradiction_as_inconsistent() {
    let source = include_str!("../../../../examples/structural-proof/publishing.model")
        .replace("scenario S {}", "fact Impossible = false\n  scenario S {}");
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("inconsistent.model");
    let proof = directory.path().join("facts.proof.json");
    fs::write(&model, source).unwrap();
    let report = check(
        &model,
        "S",
        "Valid",
        &["--proof-out", proof.to_str().unwrap()],
        2,
    );
    assert!(report.lines().any(|line| line == "solver=owned"));
    assert!(
        report
            .lines()
            .any(|line| line.starts_with("verdict=no-admissible-configuration "))
    );
    assert!(
        report
            .lines()
            .any(|line| line == "evidence=checked-contradiction phase=facts")
    );
    assert!(!report.lines().any(|line| line.starts_with("instance ")));
    let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay-proof")
        .arg(&model)
        .arg(&proof)
        .args(["--scenario", "S", "--property", "Valid", "--phase", "facts"])
        .output()
        .unwrap();
    assert_eq!(replay.status.code(), Some(0), "{replay:?}");
}

#[test]
fn default_v2_selects_before_search_and_preserves_implicit_request_identity() {
    let model = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/structural-proof/publishing.model");
    let run = |flags: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .args(["--scenario", "S", "--property", "Valid", "--json-v2"])
            .args(flags)
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), report)
    };
    let (cutoff_status, cutoff) = run(&["--work-limit", "0"]);
    assert_eq!(cutoff_status, Some(3));
    assert_eq!(cutoff["result"]["verdict"], "cutoff");
    assert!(cutoff["request"]["solver"].is_null());
    assert!(cutoff["result"]["solver"]["requested"].is_null());
    let (engine, reason) = if cfg!(feature = "owned-structural-solver") {
        ("owned", "supported_structural_query")
    } else {
        ("exhaustive", "solver_unavailable")
    };
    assert_eq!(cutoff["result"]["solver"]["selected"], engine);
    assert_eq!(cutoff["result"]["solver"]["reason"], reason);

    let (status, fallback) = run(&["--generation", "generic", "--work-limit", "0"]);
    assert_eq!(status, Some(3));
    assert_eq!(fallback["result"]["solver"]["selected"], "exhaustive");
    assert_eq!(fallback["request"]["generation"], "generic");
    if cfg!(feature = "owned-structural-solver") {
        assert_eq!(
            fallback["result"]["solver"]["reason"],
            "existing_check_options"
        );
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn default_text_can_publish_the_checked_target_proof() {
    let model = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/structural-proof/publishing.model");
    let directory = tempfile::tempdir().unwrap();
    let proof = directory.path().join("target.proof.json");
    let result = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args(["--scenario", "S", "--property", "Valid", "--proof-out"])
        .arg(&proof)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let report = String::from_utf8(result.stdout).unwrap();
    assert!(report.lines().any(|line| line == "solver=owned"));
    assert!(report.contains("evidence=checked-contradiction phase=target"));
    let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay-proof")
        .args([&model, &proof])
        .args([
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--phase",
            "target",
        ])
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");
}

#[test]
fn default_text_keeps_the_verdict_and_stderr_when_a_trace_cannot_be_exported() {
    let model =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/fair-lock/fair_lock.model");
    let directory = tempfile::tempdir().unwrap();
    let trace = directory.path().join("blocked.trace.json");
    fs::write(&trace, "existing").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args([
            "--scenario",
            "Weak",
            "--property",
            "NoStarvation",
            "--trace",
        ])
        .arg(&trace)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("verdict=violation"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("blocked.trace.json"));
    assert_eq!(fs::read_to_string(&trace).unwrap(), "existing");
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn owned_expectation_miss_keeps_the_query_diagnostic_in_text() {
    let source = include_str!("../../../../examples/structural-proof/publishing.model")
        .replace("check Valid in S", "check Valid in S expect violation");
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("wrong-expectation.model");
    fs::write(&model, source).unwrap();
    for options in [
        ["--scenario", "S", "--property", "Valid"].as_slice(),
        &["--all"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .args(options)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("solver=owned"));
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("expectation failed: check Valid in S expects violation, got holds")
        );
    }
}
