use serde_json::Value;
use std::{
    fs,
    process::{Command, Output},
};

fn invoke(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench-lab"))
        .args(args)
        .output()
        .unwrap()
}

fn json_output(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn scoped_help_and_syntax_errors_write_the_target_status() {
    let directory =
        std::env::temp_dir().join(format!("model-workbench-lab-cli-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("target.status");
    for (args, code) in [
        (&["--help"][..], 0),
        (&["sample", "--help"][..], 0),
        (&["list", "--duration", "1"][..], 2),
        (&["sample", "set-toggle4", "--out", "ignored"][..], 2),
        (&["sample", "set-toggle4", "--duration", "NaN"][..], 2),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench-lab"))
            .args(args)
            .env("WORKBENCH_TARGET_STATUS", &path)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code));
        assert_eq!(fs::read_to_string(&path).unwrap(), code.to_string());
        if code == 0 {
            let help = String::from_utf8(output.stdout).unwrap();
            assert!(help.contains("Usage:"));
            assert_eq!(help.contains("--duration"), args[0] == "sample");
            assert!(output.stderr.is_empty());
        } else {
            assert!(output.stdout.is_empty());
            assert!(!output.stderr.is_empty());
        }
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn default_route_lists_workloads_and_identity_is_machine_readable() {
    let implicit = json_output(invoke(&[]));
    assert_eq!(implicit, json_output(invoke(&["list"])));
    assert!(
        implicit["workloads"]
            .as_array()
            .unwrap()
            .contains(&Value::from("set-toggle4"))
    );
    let identity = json_output(invoke(&["identity"]));
    assert!(identity.is_object());
}

#[cfg(all(
    any(target_os = "linux", target_os = "macos"),
    not(any(feature = "dhat-heap-profiler", feature = "jemalloc-heap-profiler"))
))]
#[test]
#[ignore = "requires the external /usr/bin/time adapter on a profiling host"]
fn run_keeps_a_fresh_child_and_prepared_measurement_separate() {
    let measured = json_output(invoke(&[
        "run",
        "set-toggle4",
        "--repeat",
        "2",
        "--work-limit",
        "10000",
        "--execution",
        "enumerate",
        "--storage",
        "generic",
        "--prepare-each",
    ]));
    let fresh = &measured["fresh_process_samples"][0];
    let warm = &measured["prepared_document_sample"];
    assert_ne!(fresh["pid"], warm["pid"]);
    assert_eq!(fresh["iterations"], "1");
    assert_eq!(warm["iterations"], "2");
    assert_eq!(fresh["semantic"], warm["semantic"]);
    assert_eq!(warm["workload"], "set-toggle4");
    assert_eq!(warm["work_limit"], "10000");
    assert_eq!(warm["storage"], "Generic");
    assert_eq!(warm["prepare_each_iteration"], true);
    assert_eq!(
        fresh["peak_rss_scope"],
        "fresh_child_process_including_preparation"
    );
}
