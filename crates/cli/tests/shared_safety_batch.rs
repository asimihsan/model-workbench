#![cfg(feature = "shared-safety-study")]

use std::{fs, path::Path, process::Command};

const SOURCE: &str = r"
model Delivery {
    enum Vertex { A, B }
    const routes: Rel<Vertex, Vertex>
    fact RoutesAcyclic = acyclic(routes)
    var ready: Bool
    init { not ready }
    action set() when true { ready := true }
    invariant NeverReady = not ready
    action invariant OnlyChanges = ready != ready'
    invariant AlwaysBoolean = ready or not ready
    predicate Structural = acyclic(routes)
    scenario S { bind routes = {(A, B)} }
    scenario Contradiction { bind routes = {(A, A)} }
    scenario Free {}
    check NeverReady in S expect violation
    check OnlyChanges in S expect violation
    check AlwaysBoolean in S expect holds
    find instance Structural in S expect found
    check NeverReady in Contradiction
    check AlwaysBoolean in Contradiction
    check NeverReady in Free expect violation
    check AlwaysBoolean in Free expect holds
}
";

fn trace_bytes(directory: &Path) -> Vec<(String, Vec<u8>)> {
    let mut traces: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().into_string().unwrap(),
                fs::read(entry.path()).unwrap(),
            )
        })
        .collect();
    traces.sort_by(|left, right| left.0.cmp(&right.0));
    traces
}

#[test]
fn shared_cli_preserves_versioned_rows_traces_fallback_and_cutoff_evidence() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("delivery.model");
    fs::write(&source, SOURCE).unwrap();

    for (index, extra) in [
        &[][..],
        &["--solver", "exhaustive"],
        &["--scenario", "S"],
        &["--scenario", "Free"],
        &[
            "--scenario",
            "S",
            "--property",
            "OnlyChanges",
            "--property",
            "NeverReady",
        ],
        &["--work-limit", "0"],
        &["--work-limit", "31"],
        &["--execution", "enumerate", "--generation", "generic"],
    ]
    .into_iter()
    .enumerate()
    {
        let run = |shared: bool, jobs: &str, directory: &Path| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
            command
                .args(["check"])
                .arg(&source)
                .args(["--all", "--json", "--trace-dir"])
                .arg(directory)
                .args(extra)
                .args(["--jobs", jobs]);
            if shared {
                command.arg("--share-safety");
            }
            command
                .env_remove("WORKBENCH_MEASURE_SHARING")
                .output()
                .unwrap()
        };
        let ordinary_dir = root.path().join(format!("ordinary-{index}"));
        let shared_dir = root.path().join(format!("shared-{index}"));
        let ordinary = run(false, "1", &ordinary_dir);
        let shared = run(true, "1", &shared_dir);
        assert_eq!(shared.status.code(), ordinary.status.code(), "{extra:?}");
        assert_eq!(shared.stdout, ordinary.stdout, "{extra:?}");
        assert_eq!(shared.stderr, ordinary.stderr, "{extra:?}");
        let report: serde_json::Value = serde_json::from_slice(&shared.stdout).unwrap();
        assert!(report["rows"].is_array(), "{report:?}");
        let traces = trace_bytes(&shared_dir);
        assert_eq!(traces, trace_bytes(&ordinary_dir), "{extra:?}");
        for jobs in ["2", "4", "8"] {
            let parallel_dir = root.path().join(format!("parallel-{index}-{jobs}"));
            let parallel = run(true, jobs, &parallel_dir);
            assert_eq!(parallel.status, shared.status, "{extra:?}, jobs={jobs}");
            assert_eq!(parallel.stdout, shared.stdout, "{extra:?}, jobs={jobs}");
            assert_eq!(parallel.stderr, shared.stderr, "{extra:?}, jobs={jobs}");
            assert_eq!(traces, trace_bytes(&parallel_dir), "{extra:?}, jobs={jobs}");
        }
        if index == 0 {
            assert_eq!(report["rows"].as_array().unwrap().len(), 8);
            assert!(traces.len() >= 2);
            for (name, _) in traces {
                let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                    .arg("replay")
                    .arg(&source)
                    .arg(shared_dir.join(name))
                    .output()
                    .unwrap();
                assert!(replay.status.success(), "{replay:?}");
            }
        }
    }
}

#[test]
fn ordinary_automatic_text_keeps_its_output_when_the_traversal_is_shared() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("delivery.model");
    fs::write(&source, SOURCE).unwrap();

    for selection in [&[][..], &["--solver", "auto"]] {
        let run = |shared: bool, jobs: &str| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
            command
                .arg("check")
                .arg(&source)
                .arg("--all")
                .args(selection)
                .args(["--jobs", jobs]);
            if shared {
                command.arg("--share-safety");
            }
            command
                .env_remove("WORKBENCH_MEASURE_SHARING")
                .output()
                .unwrap()
        };
        let before = run(false, "1");
        let after = run(true, "4");
        assert_eq!(before.status, after.status);
        assert_eq!(before.stdout, after.stdout);
        assert_eq!(before.stderr, after.stderr);
        assert!(String::from_utf8_lossy(&after.stdout).contains("queries=8"));
    }
}

#[test]
fn the_opt_in_requires_a_supported_batch_format() {
    for flags in [
        &["--scenario", "S", "--property", "P"][..],
        &["--all", "--json-v1"],
        &["--all", "--quality"],
        &["--all", "--solver", "owned"],
        &["--all", "--solver", "exhaustive"],
    ] {
        let checked = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .args(["check", "unused.model", "--share-safety"])
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(checked.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&checked.stderr).contains("--share-safety"));
    }
}

#[test]
fn study_counts_physical_and_logical_edges_without_changing_reports() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("delivery.model");
    fs::write(&source, SOURCE).unwrap();
    for jobs in ["1", "2", "4"] {
        for (scenario, expected) in [
            // set changes ready once, then stutters. NeverReady retires
            // on the first edge. Both siblings reach the second.
            ("S", "groups=1 queries=3 generated_edges=2 query_edges=5"),
            (
                "Contradiction",
                "groups=1 queries=2 generated_edges=0 query_edges=0",
            ),
            ("Free", "groups=0 queries=0 generated_edges=0 query_edges=0"),
            ("", "groups=2 queries=5 generated_edges=2 query_edges=5"),
        ] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
            command
                .arg("check")
                .arg(&source)
                .args(["--all", "--json", "--jobs", jobs])
                .env_remove("WORKBENCH_MEASURE_SHARING");
            if !scenario.is_empty() {
                command.args(["--scenario", scenario]);
            }
            let independent = command
                .env("WORKBENCH_MEASURE_SHARING", "1")
                .output()
                .unwrap();
            assert_eq!(
                independent.stderr,
                b"sharing/v1 groups=0 queries=0 generated_edges=0 query_edges=0\n"
            );
            let quiet = command
                .env_remove("WORKBENCH_MEASURE_SHARING")
                .arg("--share-safety")
                .output()
                .unwrap();
            assert_eq!(independent.stdout, quiet.stdout);
            assert_eq!(independent.status, quiet.status);
            assert!(quiet.stderr.is_empty());
            let measured = command
                .env("WORKBENCH_MEASURE_SHARING", "1")
                .output()
                .unwrap();
            assert_eq!(measured.status, quiet.status);
            assert_eq!(measured.stdout, quiet.stdout);
            assert_eq!(
                String::from_utf8(measured.stderr).unwrap(),
                format!("sharing/v1 {expected}\n")
            );
        }
    }
}
