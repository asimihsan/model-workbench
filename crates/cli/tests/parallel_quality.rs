use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const SOURCE: &str = r"
model Mixed {
  var flag: Bool
  var queue: Seq<Bool, 1>
  const enable: Bool
  init { not flag and queue == [] }
  action flip() when enable and not flag { flag := true }
  invariant Safe = if flag then head(queue) else true
  invariant NotFlagged = not flag
  temporal EventuallyFlagged = always(not flag implies eventually(flag))
  scenario Quiet { bind enable = false }
  scenario Active { bind enable = true }
  check Safe in Quiet expect holds
  check Safe in Active
  check NotFlagged in Active expect violation
  check EventuallyFlagged in Quiet expect violation
}";

fn command(root: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(root)
        .args(["check", "model.model", "--all", "--quality"])
        .args(extra)
        .output()
        .unwrap()
}

fn traces(directory: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = fs::read_dir(directory)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().into_string().unwrap(),
                fs::read(entry.path()).unwrap(),
            )
        })
        .collect::<Vec<_>>();
    found.sort_unstable();
    found
}

#[test]
fn quality_workers_preserve_order_diagnostics_cutoffs_and_concrete_traces() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(root.join("model.model"), SOURCE).unwrap();
    let run = |jobs: &str, limit: &str| {
        let target = root.join("traces");
        if target.exists() {
            fs::remove_dir_all(&target).unwrap();
        }
        let result = command(
            root,
            &[
                "--jobs",
                jobs,
                "--work-limit",
                limit,
                "--trace-dir",
                "traces",
            ],
        );
        let paths = traces(&target);
        (result, paths)
    };
    for (limit, expected_code) in [("0", 3), ("100000", 2)] {
        let (serial, traces) = run("1", limit);
        assert_eq!(serial.status.code(), Some(expected_code), "{serial:?}");
        let text = String::from_utf8_lossy(&serial.stdout);
        assert!(text.contains("Safe in Quiet"), "{text}");
        if limit == "0" {
            assert!(text.contains("cutoff"), "{text}");
            assert!(traces.is_empty());
        } else {
            assert!(String::from_utf8_lossy(&serial.stderr).contains("EmptyHead"));
            assert!(
                text.find("Safe in Active").unwrap() < text.find("NotFlagged in Active").unwrap()
            );
            assert_eq!(traces.len(), 2);
        }
        for jobs in ["2", "4", "8"] {
            let (parallel, saved) = run(jobs, limit);
            assert_eq!(parallel.status, serial.status);
            assert_eq!(parallel.stdout, serial.stdout);
            assert_eq!(parallel.stderr, serial.stderr);
            assert_eq!(saved, traces);
        }
        for (name, _) in traces {
            let result = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .current_dir(root)
                .args(["replay", "model.model", &format!("traces/{name}")])
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
        }
    }
    fs::write(
        root.join("model.model"),
        format!("{SOURCE}\n// Edited source"),
    )
    .unwrap();
    let stale = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(root)
        .args([
            "replay",
            "model.model",
            "traces/Active-NotFlagged.trace.json",
        ])
        .output()
        .unwrap();
    assert_eq!(stale.status.code(), Some(2), "{stale:?}");
    assert!(
        String::from_utf8_lossy(&stale.stderr).contains("source"),
        "{stale:?}"
    );
}

#[test]
fn quality_workers_keep_passing_scenario_and_pending_obligation_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(
        root.join("model.model"),
        include_str!("../../../examples/outcome-inventory/garden.model"),
    )
    .unwrap();
    let run = |jobs| {
        command(
            root,
            &[
                "--jobs",
                jobs,
                "--property",
                "BedIsWatered",
                "--scenario",
                "Shed",
                "--scenario",
                "HailWithShed",
            ],
        )
    };
    // Reuse precisely the declared scenarios selected by the ordinary check.
    let serial = run("1");
    assert!(serial.status.success(), "{serial:?}");
    let text = String::from_utf8_lossy(&serial.stdout);
    assert!(text.contains("selected=2"), "{text}");
    if cfg!(feature = "branch-coverage") {
        assert!(
            text.contains("action hailFalls while_pending=observed"),
            "{text}"
        );
        assert!(text.contains("only_failing"), "{text}");
    }
    for jobs in ["2", "4", "8"] {
        let parallel = run(jobs);
        assert_eq!(parallel.status, serial.status);
        assert_eq!(parallel.stdout, serial.stdout);
        assert_eq!(parallel.stderr, serial.stderr);
    }
}
