use std::{path::Path, process::Command};

fn check(dir: &Path, property: &str, options: &[&str]) -> std::process::Output {
    let model =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/fair-lock/fair_lock.model");
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(dir)
        .arg("check")
        .arg(model)
        .args(["--scenario", "Weak", "--property", property])
        .args(options)
        .output()
        .unwrap()
}

#[test]
fn missing_trace_path_does_not_consume_json_flag_or_write_a_file() {
    let dir = tempfile::tempdir().unwrap();
    for property in ["BothWaiting", "MutualExclusion"] {
        let output = check(dir.path(), property, &["--trace", "--json"]);
        assert_eq!(output.status.code(), Some(2), "{property}: {output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("a value is required for '--trace ")
        );
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
    let output = check(
        dir.path(),
        "BothWaiting",
        &["--trace", "./--json", "--json"],
    );
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
    assert!(dir.path().join("--json").is_file());
}

#[test]
fn a_flag_like_caption_can_be_passed_as_literal_text() {
    let dir = tempfile::tempdir().unwrap();
    let output = check(
        dir.path(),
        "BothWaiting",
        &["--mermaid", "witness.mmd", "--caption=--json"],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(
        std::fs::read_to_string(dir.path().join("witness.mmd"))
            .unwrap()
            .contains("--json")
    );
}

#[cfg(unix)]
#[test]
fn trace_paths_keep_native_bytes() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let dir = tempfile::tempdir().unwrap();
    let model =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/fair-lock/fair_lock.model");
    let path = OsStr::from_bytes(b"\xff.trace");
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(dir.path())
        .arg("check")
        .arg(model)
        .args(["--scenario", "Weak", "--property", "BothWaiting", "--trace"])
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(dir.path().join(path).is_file());
}

#[test]
fn review_rejects_each_missing_attachment_operand() {
    let dir = tempfile::tempdir().unwrap();
    for attachment in ["--recording", "--operation-recording"] {
        let values = ["Weak", "mapping.json", "recording.json"];
        for (index, operand) in ["SCENARIO", "MAPPING", "RECORDING"].into_iter().enumerate() {
            let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .current_dir(dir.path())
                .args(["review", "inventory", "absent.model", attachment])
                .args(&values[..index])
                .args(["--property", "BothWaiting"])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert!(output.stdout.is_empty(), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr)
                    .contains(&format!("missing value for {operand}"))
            );
        }
    }
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(12))]
    #[test]
    fn removing_an_operand_fails_before_file_access(
        operand in 0usize..3,
        following in proptest::sample::select(vec!["--json", "--unknown", "--trace", "-h"]),
        value in "[a-z]{1,12}",
    ) {
        let dir = tempfile::tempdir().unwrap();
        let flag = ["--trace", "--instance", "--work-limit"][operand];
        let value = if flag == "--work-limit" { "10" } else { &value };
        let good = check(dir.path(), "MutualExclusion", &[flag, value, "--json"]);
        // An instance value can pass parsing and then fail when the file is absent.
        if flag == "--instance" {
            proptest::prop_assert!(!String::from_utf8_lossy(&good.stderr).contains("a value is required"));
        } else {
            proptest::prop_assert!(serde_json::from_slice::<serde_json::Value>(&good.stdout).is_ok());
        }
        let output = check(dir.path(), "MutualExclusion", &[flag, following]);
        proptest::prop_assert_eq!(output.status.code(), Some(2));
        proptest::prop_assert!(output.stdout.is_empty());
        let diagnostic = if following == "--unknown" {
            "unexpected argument '--unknown'".to_owned()
        } else {
            format!("a value is required for '{flag} ")
        };
        proptest::prop_assert!(String::from_utf8_lossy(&output.stderr).contains(&diagnostic));
        proptest::prop_assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}
