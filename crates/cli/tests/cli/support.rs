use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

pub(super) const LOCK: &str = "examples/fair-lock/fair_lock.model";
pub(super) const PACKAGES: &str = "examples/pip/packages.model";
pub(super) const ROLLBACK: &str = "examples/rollback/rollback.model";

pub(super) fn run(args: &[&str]) -> Output {
    command().args(args).output().unwrap()
}

pub(super) fn assert_run(args: &[&str], code: i32, evidence: &[&str]) {
    let output = run(args);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}\n{stdout}\n{stderr}"
    );
    for part in evidence {
        assert!(
            stdout.contains(part) || stderr.contains(part),
            "missing {part:?}\n{stdout}\n{stderr}"
        );
    }
}

pub(super) fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub(super) fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
    command.current_dir(repo_root());
    command
}

pub(super) const EXPECTING: &str = "model E {
  var x: Bool
  init { not x }
  action flip() when true { x := not x }
  invariant AlwaysFalse = not x
  predicate IsTrue = x
  scenario S {}
  check AlwaysFalse in S expect violation
  find reachable IsTrue in S EXPECT_REACH
}";

pub(super) fn expecting(reach: &str) -> (tempfile::TempDir, String) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("e.model");
    fs::write(&path, EXPECTING.replace("EXPECT_REACH", reach)).unwrap();
    let path = path.to_str().unwrap().to_owned();
    (temp, path)
}

pub(super) fn json_check(args: &[&str], expected_exit: i32) -> serde_json::Value {
    use std::str;

    let result = run(args);
    assert_eq!(
        result.status.code(),
        Some(expected_exit),
        "{args:?}: {} / {}",
        str::from_utf8(&result.stdout).unwrap(),
        str::from_utf8(&result.stderr).unwrap()
    );
    let parsed: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(parsed["schema"], "model-workbench/check/v1");
    parsed
}

pub(super) fn batch_json(args: &[&str], expected: i32) -> serde_json::Value {
    let text = run(args);
    let output = run(&[args, &["--json-v1"]].concat());
    assert_eq!(text.status.code(), Some(expected));
    assert_eq!(output.status.code(), text.status.code());
    assert_eq!(output.stderr, text.stderr);
    serde_json::from_slice(&output.stdout).unwrap()
}
