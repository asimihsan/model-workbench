use std::{path::Path, process::Command};

const CLI: &str = env!("CARGO_BIN_EXE_model-workbench");

#[test]
fn compare_example_printed_by_clap_runs() {
    let help = Command::new(CLI)
        .args(["compare", "absent.model", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(help.stderr.is_empty());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(text.contains("Usage: model-workbench compare "));
    let (invocation, remainder) = text
        .split_once("Examples:\n")
        .unwrap()
        .1
        .trim()
        .split_once(' ')
        .unwrap();
    assert_eq!(invocation, "model-workbench");
    let output = Command::new(CLI)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(remainder.split_whitespace())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.find("Weak").unwrap() < stdout.find("Strong").unwrap(),
        "{stdout}"
    );
}

#[test]
fn compare_accepts_options_before_the_model_and_rejects_missing_values() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(CLI)
        .current_dir(&root)
        .args([
            "compare",
            "--property=MutualExclusion",
            "--scenario=Weak",
            "--scenario=Strong",
            "examples/fair-lock/fair_lock.model",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    for args in [
        &["--trace-dir", "--work-limit", "10"][..],
        &["--property", "Other"][..],
        &["--scenario", "Weak"][..],
    ] {
        let output = Command::new(CLI)
            .current_dir(&root)
            .args([
                "compare",
                "examples/fair-lock/fair_lock.model",
                "--property",
                "MutualExclusion",
                "--scenario",
                "Weak",
                "--scenario",
                "Strong",
            ])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(!output.stderr.is_empty(), "{output:?}");
    }
}

#[test]
fn root_help_lists_compare_once() {
    let help = Command::new(CLI).arg("--help").output().unwrap();
    assert!(help.status.success());
    let stdout = String::from_utf8(help.stdout).unwrap();
    let entries = stdout.lines().filter(|line| {
        let line = line.strip_prefix("Usage: ").unwrap_or(line);
        let line = line.strip_prefix("model-workbench ").unwrap_or(line);
        line.split_whitespace().next() == Some("compare")
    });
    assert_eq!(entries.count(), 1, "{stdout}");
}

#[test]
fn compare_does_not_clobber_a_saved_trace() {
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("02-TwoOfThreeLostPage.trace.json");
    std::fs::write(&destination, b"existing trace").unwrap();
    let output = Command::new(CLI)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args([
            "compare",
            "examples/copied-logbook/copied_logbook.model",
            "--property",
            "NoPageSkipped",
            "--scenario",
            "TwoOfThree",
            "--scenario",
            "TwoOfThreeLostPage",
            "--trace-dir",
        ])
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("trace_error="));
    assert_eq!(std::fs::read(destination).unwrap(), b"existing trace");
}
