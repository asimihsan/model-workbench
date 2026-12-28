use std::{fs, process::Command};

use serde_json::Value;

#[test]
fn an_abstraction_can_match_every_step_and_still_lose_a_safety_fact() {
    let dir = tempfile::tempdir().unwrap();
    let concrete = dir.path().join("device.model");
    let abstraction = dir.path().join("short.model");
    let mapping = dir.path().join("mapping.json");
    fs::write(
        &concrete,
        include_str!("../../workbench/tests/fixtures/device_log.model"),
    )
    .unwrap();
    fs::write(
        &abstraction,
        include_str!("../../workbench/tests/fixtures/log_in_short.model"),
    )
    .unwrap();
    fs::write(
        &mapping,
        include_str!("../../workbench/tests/fixtures/log_refinement.json"),
    )
    .unwrap();
    let program = env!("CARGO_BIN_EXE_model-workbench");
    let executed = Command::new(program)
        .arg("refine")
        .arg(&concrete)
        .arg(&abstraction)
        .arg(&mapping)
        .args([
            "--scenario",
            "PositionFirst",
            "--property",
            "NothingSkipped",
            "--abstract-scenario",
            "Fair",
            "--abstract-property",
            "NeverAhead",
            "--work-limit",
            "100000000",
            "--json",
            "--evidence-dir",
        ])
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(
        executed.status.code(),
        Some(1),
        "{:?}",
        String::from_utf8_lossy(&executed.stderr)
    );
    let report: Value = serde_json::from_slice(&executed.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/refinement/v1");
    assert_eq!(report["transitions"]["count"], "0");
    assert_eq!(report["safety"]["count"], "37");
    let evidence = dir.path().join("safety.refinement.json");
    let replay = || {
        Command::new(program)
            .arg("replay-refinement")
            .arg(&concrete)
            .arg(&abstraction)
            .arg(&evidence)
            .output()
            .unwrap()
    };
    let verified = replay();
    assert!(
        verified.status.success(),
        "{:?}",
        String::from_utf8_lossy(&verified.stderr)
    );
    assert!(
        String::from_utf8_lossy(&verified.stdout).contains("Verified Safety failure after 5 steps")
    );

    let mut contents: Value = serde_json::from_slice(&fs::read(&evidence).unwrap()).unwrap();
    contents["obligation"] = "transition".into();
    fs::write(&evidence, serde_json::to_vec(&contents).unwrap()).unwrap();
    assert_eq!(replay().status.code(), Some(2));
}

#[cfg(unix)]
#[test]
fn replay_refinement_rejects_a_non_utf8_option() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args(["replay-refinement", "concrete", "abstract", "evidence"])
        .arg(OsString::from_vec(vec![0xff]))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("accepts --work-limit"));
}
