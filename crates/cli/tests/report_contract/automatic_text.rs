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
