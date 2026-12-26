use std::{fs, process::Command};

use serde_json::Value;

#[test]
fn enumerate_writes_source_bound_files_and_resumes_the_page() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("pages.model");
    fs::write(
        &model,
        "model Pages { const x: Bool const y: Bool predicate P = true scenario S {} find instance P in S }",
    ).unwrap();
    let invoke = |extra: &[&std::ffi::OsStr]| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("enumerate")
            .arg(&model)
            .args(["--scenario", "S", "--property", "P", "--limit", "2"])
            .args(extra)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let first_dir = directory.path().join("first");
    let first = invoke(&["--out-dir".as_ref(), first_dir.as_os_str()]);
    assert_eq!(first["schema"], "model-workbench/enumeration/v1");
    assert_eq!(first["coverage"], "labeled");
    assert_eq!(first["status"], "more");
    assert_eq!(first["configurations"].as_array().unwrap().len(), 2);
    let last = first_dir.join("instance-002.json");
    let cursor: Value = serde_json::from_slice(&fs::read(&last).unwrap()).unwrap();
    assert_eq!(cursor, first["configurations"][1]["artifact"]);
    let next = invoke(&["--after".as_ref(), last.as_os_str()]);
    assert_eq!(next["status"], "exhausted");
    assert_eq!(next["configurations"].as_array().unwrap().len(), 2);
    assert_ne!(next["configurations"][0]["artifact"], cursor);
}
