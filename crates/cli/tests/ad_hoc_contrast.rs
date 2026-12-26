use std::{fs, path::Path, process::Command};

use serde_json::Value;

const SOURCE: &str = "model Step {
    const repaired: Bool
    var broken: Bool
    init { not broken }
    action proceed() when not broken { broken := not repaired }
    invariant Safe = not broken
    scenario Original { bind repaired = false }
    scenario Repaired { bind repaired = true }
    check Safe in Original expect violation
}";

fn contrast(model: &Path, extra: &[&str]) -> (i32, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("contrast")
        .arg(model)
        .args([
            "--mode",
            "behavior",
            "--property",
            "Safe",
            "--baseline",
            "Original",
            "--alternative",
            "Repaired",
            "--json",
        ])
        .args(extra)
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        serde_json::from_slice(&output.stdout).unwrap(),
    )
}

#[test]
fn one_missing_check_uses_the_same_evidence_as_an_explicit_derived_model() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("original.model");
    let derived = root.path().join("derived.model");
    let traces = root.path().join("traces");
    fs::write(&model, SOURCE).unwrap();

    let (status, before) = contrast(&model, &[]);
    assert_eq!(status, 2);
    assert_eq!(before["status"], "error");

    let (status, report) = contrast(
        &model,
        &[
            "--ad-hoc",
            "--derived-model",
            derived.to_str().unwrap(),
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
    );
    assert_eq!(status, 0, "{report}");
    assert_eq!(report["request"]["ad_hoc"], true);
    assert_eq!(
        report["request"]["baseline_source_sha256"],
        before["source_sha256"]
    );
    assert_ne!(report["source_sha256"], before["source_sha256"]);
    assert_eq!(report["baseline"]["result"]["verdict"], "violation");
    assert_eq!(report["alternative"]["result"]["verdict"], "holds");
    assert_eq!(report["assessment"]["disposition"], "no_violation_on_path");
    let (status, regular) = contrast(&derived, &[]);
    assert_eq!(status, 0, "{regular}");
    assert_eq!(report["source_sha256"], regular["source_sha256"]);
    assert_eq!(report["assessment"], regular["assessment"]);

    let trace = fs::read(traces.join("01-baseline.trace.json")).unwrap();
    let original = model_workbench::prepare(SOURCE).unwrap();
    let derived = model_workbench::prepare(&fs::read_to_string(derived).unwrap()).unwrap();
    assert!(model_workbench::replay(&original, &trace, None).is_err());
    model_workbench::replay(&derived, &trace, None).unwrap();
    assert_eq!(fs::read_to_string(model).unwrap(), SOURCE);
}
