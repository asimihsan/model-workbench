use std::{path::PathBuf, process::Command};

use serde_json::Value;

#[test]
fn version_matches_both_check_report_build_identities() {
    let command = env!("CARGO_BIN_EXE_model-workbench");
    let version = Command::new(command).arg("--version").output().unwrap();
    assert!(version.status.success(), "{version:?}");
    assert!(version.stderr.is_empty());
    let text = String::from_utf8(version.stdout).unwrap();
    let model = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/map-initialization/map_initialization.model");
    for flag in ["--json", "--json-v1"] {
        let report = Command::new(command)
            .arg("check")
            .arg(&model)
            .args(["--scenario", "Initial", "--property", "ReadyA", flag])
            .output()
            .unwrap();
        assert!(report.status.success(), "{report:?}");
        let report: Value = serde_json::from_slice(&report.stdout).unwrap();
        assert_eq!(report["engine"]["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            report["engine"].get("revision"),
            Some(&serde_json::json!(option_env!("MODEL_WORKBENCH_REVISION"))),
        );
        assert_eq!(
            text,
            format!(
                "model-workbench {} (revision {})\n",
                env!("CARGO_PKG_VERSION"),
                option_env!("MODEL_WORKBENCH_REVISION").unwrap_or("unknown"),
            ),
        );
    }
}
