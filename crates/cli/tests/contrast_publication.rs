use std::{fmt::Write as _, fs, path::Path, process::Command};

use model_workbench::{assess_fairness_contrast, check, encode_trace, prepare, replay};
use serde_json::Value;
use sha2::{Digest, Sha256};

const LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
const PROPERTY: &str = "NoStarvation";
const BASELINE: &str = "01-baseline.trace.json";
const ALTERNATIVE: &str = "02-alternative.trace.json";

fn invoke(model: &Path, baseline: &str, directory: &Path, options: &[&str], exit: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("contrast")
        .arg(model)
        .args([
            "--property",
            PROPERTY,
            "--baseline",
            baseline,
            "--alternative",
            "Weak",
        ])
        .arg("--trace-dir")
        .arg(directory)
        .arg("--json")
        .args(options)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn assert_saved(report: &Value, directory: &Path, side: &str, name: &str) -> Vec<u8> {
    let evidence = &report[side]["replay"]["publication"];
    assert_eq!(evidence["status"], "saved");
    assert_eq!(evidence["name"], name);
    let bytes = fs::read(directory.join(name)).unwrap();
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(&bytes) {
        write!(digest, "{byte:02x}").unwrap();
    }
    assert_eq!(evidence["sha256"], digest);
    replay(&prepare(LOCK).unwrap(), &bytes, None).unwrap();
    bytes
}

#[test]
fn publication_preserves_exact_supplied_bytes_and_reproduces_generated_artifacts() {
    let root = tempfile::tempdir().unwrap();
    let document = prepare(LOCK).unwrap();
    let model = root.path().join("lock.model");
    fs::write(&model, LOCK).unwrap();
    let input = root.path().join("padded.trace.json");
    let canonical = encode_trace(&check(&document, "Weak", PROPERTY, None).unwrap()).unwrap();
    let mut supplied = b"\r\n ".to_vec();
    supplied.extend_from_slice(&canonical);
    supplied.extend_from_slice(b" \n");
    fs::write(&input, &supplied).unwrap();

    for label in ["first", "second"] {
        let dir = root.path().join(label);
        let report = invoke(
            &model,
            "Weak",
            &dir,
            &["--baseline-trace", input.to_str().unwrap()],
            0,
        );
        assert_eq!(report["status"], "complete");
        assert_eq!(assert_saved(&report, &dir, "baseline", BASELINE), supplied);
        assert_eq!(
            assert_saved(&report, &dir, "alternative", ALTERNATIVE),
            canonical
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }
}

#[test]
fn a_second_file_collision_keeps_the_saved_baseline_and_the_existing_file() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("lock.model");
    fs::write(&model, LOCK).unwrap();
    let dir = root.path().join("evidence");
    fs::create_dir(&dir).unwrap();
    let alternative = dir.join(ALTERNATIVE);
    fs::write(&alternative, b"existing").unwrap();

    let report = invoke(&model, "Weak", &dir, &[], 2);
    assert_eq!(report["status"], "complete");
    let baseline = assert_saved(&report, &dir, "baseline", BASELINE);
    assert_eq!(report["alternative"]["result"]["verdict"], "violation");
    assert_eq!(
        report["alternative"]["replay"]["publication"]["status"],
        "failed"
    );
    assert_eq!(fs::read(&alternative).unwrap(), b"existing");

    let retry = invoke(&model, "Weak", &dir, &[], 2);
    assert_eq!(
        retry["baseline"]["replay"]["publication"]["status"],
        "failed"
    );
    assert_eq!(fs::read(dir.join(BASELINE)).unwrap(), baseline);
    assert_eq!(fs::read(&alternative).unwrap(), b"existing");
}

#[test]
fn cutoff_publishes_only_the_verified_side_and_publication_errors_take_precedence() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("lock.model");
    fs::write(&model, LOCK).unwrap();
    let dir = root.path().join("evidence");
    let full =
        assess_fairness_contrast(&prepare(LOCK).unwrap(), PROPERTY, "Weak", "Weak", None).unwrap();
    let limit = (full.work - 1).to_string();

    let report = invoke(&model, "Weak", &dir, &["--work-limit", &limit], 3);
    assert_eq!(report["status"], "cutoff");
    assert_saved(&report, &dir, "baseline", BASELINE);
    assert_eq!(report["alternative"]["result"]["verdict"], "violation");
    assert_eq!(report["alternative"]["replay"]["status"], "cutoff");
    assert_eq!(
        report["alternative"]["replay"]["publication"]["status"],
        "unavailable"
    );
    assert!(!dir.join(ALTERNATIVE).exists());

    let retry = invoke(&model, "Weak", &dir, &["--work-limit", &limit], 2);
    assert_eq!(retry["status"], "cutoff");
    assert_eq!(
        retry["baseline"]["replay"]["publication"]["status"],
        "failed"
    );
    assert!(!dir.join(ALTERNATIVE).exists());
}

#[test]
fn alt_only_and_preflight_failures_have_the_expected_files() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("lock.model");
    fs::write(&model, LOCK).unwrap();
    let dir = root.path().join("alt-only");
    let report = invoke(&model, "Strong", &dir, &[], 0);
    assert_eq!(report["baseline"]["result"]["verdict"], "holds");
    assert_eq!(
        report["baseline"]["replay"]["publication"]["status"],
        "unavailable"
    );
    assert!(!dir.join(BASELINE).exists());
    assert_saved(&report, &dir, "alternative", ALTERNATIVE);

    let invalid = root.path().join("invalid.json");
    fs::write(&invalid, b"{}").unwrap();
    let rejected = root.path().join("rejected");
    let report = invoke(
        &model,
        "Weak",
        &rejected,
        &["--baseline-trace", invalid.to_str().unwrap()],
        2,
    );
    assert_eq!(report["status"], "error");
    assert_eq!(report["diagnostic"]["kind"], "invalid_replay");
    assert!(!rejected.exists());
}
