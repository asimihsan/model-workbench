// SPDX-License-Identifier: MPL-2.0
//! Paired controls for behavioral selection. Eligibility alone predicts neither
//! a work saving nor the budget needed to produce a replayable counterexample.

use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

const OUTBOX: &str =
    include_str!("../../../../examples/transactional-outbox/inductive_outbox.model");

fn ordinary(model: &Path, scenario: &str, property: &str, flags: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(model)
        .args(["--scenario", scenario, "--property", property, "--json"])
        .args(flags)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"]["evidence"]["coverage"], "labeled");
    report["result"].clone()
}

#[test]
fn ordinary_check_preserves_the_early_failure_at_the_original_completion_budget() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("early.model");
    let trace = dir.path().join("early.json");
    fs::write(&model, OUTBOX).unwrap();
    let run = |limit, code| {
        ordinary(
            &model,
            "Speculative",
            "DurablePublication",
            &["--work-limit", limit, "--trace", trace.to_str().unwrap()],
            code,
        )
    };
    let stopped = run("183", 3);
    assert_eq!(stopped["evidence"]["stats"]["work"], "183");
    assert_eq!(stopped["verdict"], "cutoff");
    assert_eq!(stopped["judgement"], "unresolved");
    assert!(!trace.exists());

    let found = run("184", 0);
    assert_eq!(found["evidence"]["stats"]["work"], "184");
    assert_eq!(found["verdict"], "violation");
    let steps = found["evidence"]["witness"]["steps"].as_array().unwrap();
    assert_eq!(
        steps
            .iter()
            .map(|s| s["action"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["stage", "relay"]
    );
    let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(&model)
        .arg(trace)
        .arg("--work-limit")
        .arg("184")
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");

    let projected_trace = dir.path().join("projection.json");
    let projected = super::check(
        &model,
        "Speculative",
        "DurablePublication",
        &[
            "--json",
            "--work-limit",
            "184",
            "--trace",
            projected_trace.to_str().unwrap(),
        ],
    );
    assert_eq!(projected.status.code(), Some(3), "{projected:?}");
    let report: Value = serde_json::from_slice(&projected.stdout).unwrap();
    let result = &report["check"]["result"];
    assert_eq!(
        result["verdict"],
        json!({"kind":"cutoff","reason":"traversal"})
    );
    assert_eq!(result["work"]["used"], "184");
    assert_eq!(result["work"]["replay"], "0");
    assert_eq!(report["trace"]["status"], "unavailable");
    assert!(!projected_trace.exists());
}

#[test]
fn projection_completes_the_atomic_outbox_with_independent_status_bits() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("atomic.model");
    let mut declarations = String::new();
    let mut initialization = String::new();
    let mut actions = String::new();
    for i in 0..16 {
        use std::fmt::Write;
        writeln!(declarations, "  var status{i}: Bool").unwrap();
        write!(initialization, " and not status{i}").unwrap();
        writeln!(
            actions,
            "  action mark{i}() when not status{i} {{ status{i} := true }}"
        )
        .unwrap();
    }
    let source = OUTBOX
        .replace("  init {", &format!("{declarations}  init {{"))
        .replace("not sent }", &format!("not sent{initialization} }}"))
        .replace(
            "  invariant DurablePublication",
            &format!("{actions}  invariant DurablePublication"),
        );
    fs::write(&model, source).unwrap();
    let limit = ["--work-limit", "1000000", "--json"];
    let full = ordinary(&model, "Atomic", "DurableQueue", &limit[..2], 3);
    assert_eq!(full["evidence"]["stats"]["work"], "1000000");
    assert_eq!(full["verdict"], "cutoff");
    let reduced = super::check(&model, "Atomic", "DurableQueue", &limit);
    assert!(reduced.status.success(), "{reduced:?}");
    let report: Value = serde_json::from_slice(&reduced.stdout).unwrap();
    let result = &report["check"]["result"];
    assert_eq!(result["verdict"], json!({"kind":"holds"}));
    assert!(
        result["work"]["used"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            < 1_000_000
    );
    // Uncommitted, queued, sent. Each has 16 status writes and the first
    // two have one outgoing application transition each.
    assert_eq!(result["representatives"], "3");
    assert_eq!(result["generated_named_edges"], "50");
}
