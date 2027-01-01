use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use model_workbench_protocol::check::v2::Envelope;

const SOURCE: &str = r"
model Delivery {
    const enabled: Bool
    fact Enabled = enabled
    var ready: Bool
    init { not ready }
    action deliver() when enabled { ready := true }
    action wait() when true { ready := ready }
    invariant BooleanReady = ready or not ready
    invariant NeverReady = not ready
    predicate CanDeliver = enabled
    temporal EventuallyReady = always(not ready implies eventually(ready))
    scenario S { bind enabled = true }
    scenario Blocked { bind enabled = false }
    check BooleanReady in S expect holds
    find instance CanDeliver in S expect found
    check NeverReady in S expect violation
    check EventuallyReady in S expect violation
    check BooleanReady in Blocked
}
";

fn command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
}

fn batch(model: &Path, trace_dir: &Path, jobs: Option<&str>, extra: &[&str]) -> Output {
    let mut check = command();
    check
        .arg("check")
        .arg(model)
        .args(["--all", "--json", "--trace-dir"])
        .arg(trace_dir)
        .args(extra);
    if let Some(jobs) = jobs {
        check.args(["--jobs", jobs]);
    }
    check.output().unwrap()
}

fn traces(directory: &Path) -> Vec<(String, Vec<u8>)> {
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
    traces.sort();
    traces
}

#[test]
fn jobs_preserve_mixed_reports_traces_and_cutoffs() {
    let temporary = tempfile::tempdir().unwrap();
    let model = temporary.path().join("delivery.model");
    fs::write(&model, SOURCE).unwrap();
    for (index, extra) in [
        &[][..],
        &["--work-limit", "0"],
        &["--work-limit", "15"],
        &["--solver", "exhaustive"],
        &[
            "--scenario",
            "S",
            "--property",
            "NeverReady",
            "--property",
            "BooleanReady",
        ],
    ]
    .into_iter()
    .enumerate()
    {
        let baseline_dir = temporary.path().join(format!("{index}-sequential"));
        let baseline = batch(&model, &baseline_dir, None, extra);
        let envelope = Envelope::decode(&baseline.stdout).unwrap();
        let expected_traces = traces(&baseline_dir);
        if index == 0 {
            assert_eq!(envelope.totals.completed.0, 5);
            assert_eq!(envelope.totals.passed.0, 4);
            assert_eq!(envelope.totals.no_admissible_configuration.0, 1);
            assert_eq!(expected_traces.len(), 2);
        }
        if index == 1 {
            assert!(envelope.totals.cutoffs.0 > 0);
            assert!(expected_traces.is_empty());
        }
        for workers in ["1", "2", "4", "8"] {
            let directory = temporary.path().join(format!("{index}-jobs-{workers}"));
            let parallel = batch(&model, &directory, Some(workers), extra);
            assert_eq!(parallel.status.code(), baseline.status.code(), "{extra:?}");
            assert_eq!(parallel.stdout, baseline.stdout, "{extra:?}");
            assert_eq!(parallel.stderr, baseline.stderr, "{extra:?}");
            let written = traces(&directory);
            assert_eq!(written, expected_traces, "{extra:?}");
            if workers == "4" {
                for (path, _) in written {
                    let replay = command()
                        .arg("replay")
                        .arg(&model)
                        .arg(directory.join(path))
                        .output()
                        .unwrap();
                    assert!(replay.status.success(), "{replay:?}");
                }
            }
        }
    }
}

#[test]
fn jobs_reject_invalid_counts_and_incompatible_requests() {
    for (extra, message) in [
        (&["--all", "--jobs", "0"][..], "integer from 1 to 8"),
        (&["--all", "--jobs", "9"], "integer from 1 to 8"),
        (&["--jobs", "2"], "requires --all"),
        (&["--all", "--jobs", "2", "--json-v1"], "requires --all"),
        (
            &["--all", "--jobs", "2", "--progress"],
            "cannot be combined with --progress",
        ),
        (
            &["--all", "--jobs", "2", "--jobs", "2"],
            "cannot be used multiple times",
        ),
    ] {
        let result = command()
            .args(["check", "missing.model"])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(
            String::from_utf8(result.stderr).unwrap().contains(message),
            "{extra:?}"
        );
    }
}
