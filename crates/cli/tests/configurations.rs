use std::{fs, path::PathBuf, process::Command};
fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(args)
        .output()
        .unwrap()
}
#[test]
fn save_load_check_replay_and_no_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let artifact = temp.path().join("instance.json");
    let trace = temp.path().join("trace.json");
    let artifact = artifact.to_str().unwrap();
    let trace = trace.to_str().unwrap();
    let model = "examples/pip/packages.model";
    let output = run(&[
        "check",
        model,
        "--scenario",
        "inferred",
        "--property",
        "VersionClash",
        "--instance-out",
        artifact,
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let saved = fs::read(artifact).unwrap();
    let output = run(&[
        "check",
        model,
        "--scenario",
        "inferred",
        "--property",
        "InstalledDependencies",
        "--instance",
        artifact,
        "--trace",
        trace,
    ]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(run(&["replay", model, trace]).status.success());
    let output = run(&[
        "check",
        model,
        "--scenario",
        "inferred",
        "--property",
        "VersionClash",
        "--instance-out",
        artifact,
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(fs::read(artifact).unwrap(), saved);
    assert_eq!(
        run(&[
            "check",
            model,
            "--scenario",
            "inferred",
            "--property",
            "VersionClash",
            "--generation",
            "invalid"
        ])
        .status
        .code(),
        Some(2)
    );
}

#[test]
fn startup_configuration_checks_both_policies_and_fairness_then_replays() {
    let temp = tempfile::tempdir().unwrap();
    let artifact = temp.path().join("startup.json");
    let artifact = artifact.to_str().unwrap();
    let model = "examples/startup/startup.model";
    let output = run(&[
        "check",
        model,
        "--scenario",
        "Fair",
        "--property",
        "HasDependency",
        "--instance-out",
        artifact,
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (scenario, property, exit) in [
        ("Fair", "RunningDependencies", 0),
        ("Fair", "AllStarted", 0),
        ("Fair", "EventuallyStarted", 0),
        ("Fair", "UnsafeRunningDependencies", 1),
        ("Unfair", "EventuallyStarted", 1),
    ] {
        let trace = temp.path().join(format!("{scenario}-{property}.trace"));
        let output = run(&[
            "check",
            model,
            "--scenario",
            scenario,
            "--property",
            property,
            "--instance",
            artifact,
            "--trace",
            trace.to_str().unwrap(),
        ]);
        assert_eq!(
            output.status.code(),
            Some(exit),
            "{property}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        if exit == 1 {
            let output = run(&["replay", model, trace.to_str().unwrap()]);
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn cutoff_preserves_exit_status_without_publishing_an_instance() {
    let temp = tempfile::tempdir().unwrap();
    let artifact = temp.path().join("absent.json");
    let output = run(&[
        "check",
        "examples/pip/packages.model",
        "--scenario",
        "inferred",
        "--property",
        "VersionClash",
        "--work-limit",
        "0",
        "--instance-out",
        artifact.to_str().unwrap(),
    ]);
    assert_eq!(
        output.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!artifact.exists());
}

#[test]
fn canonical_adapter_saves_concrete_representative_and_rejects_uncertified_keys() {
    let temp = tempfile::tempdir().unwrap();
    let artifact = temp.path().join("representative.json");
    let trace = temp.path().join("representative.trace");
    let model = "examples/pip/packages.model";
    let output = run(&[
        "check",
        model,
        "--scenario",
        "inferred",
        "--property",
        "VersionClash",
        "--canonical-keys",
        "name,version",
        "--generation",
        "structured",
        "--instance-out",
        artifact.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("generation=structured coverage=representatives"),
        "{stdout}"
    );
    let output = run(&[
        "check",
        model,
        "--scenario",
        "inferred",
        "--property",
        "InstalledDependencies",
        "--instance",
        artifact.to_str().unwrap(),
        "--trace",
        trace.to_str().unwrap(),
    ]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        run(&["replay", model, trace.to_str().unwrap()])
            .status
            .success()
    );
    for (name, source) in [
        (
            "named",
            "model C {sig V enum Color {A,B} const label: TotalMap<V,Color> fact Keys = allDistinct(label) predicate Pick = true scenario S {scope V = {a,b}} find instance Pick in S}",
        ),
        (
            "superset",
            "model C {sig V enum Color {A,B} const label: TotalMap<V,Color> const extra: TotalMap<V,Color> fact Keys = allDistinct(label,extra) predicate Pick = true scenario S {scope V = exactly 2} find instance Pick in S}",
        ),
    ] {
        let path = temp.path().join(format!("{name}.model"));
        fs::write(&path, source).unwrap();
        let output = run(&[
            "check",
            path.to_str().unwrap(),
            "--scenario",
            "S",
            "--property",
            "Pick",
            "--canonical-keys",
            "label",
        ]);
        assert_eq!(output.status.code(), Some(2));
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            diagnostic.contains("allDistinct"),
            name == "superset",
            "{diagnostic}"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("not certified"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
