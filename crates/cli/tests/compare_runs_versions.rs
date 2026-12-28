// SPDX-License-Identifier: MPL-2.0

use std::{fs, path::Path, process::Command};

use serde_json::Value;

const MODEL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/fair-lock/fair_lock.model"
);

fn check(path: &Path, selection: &[&str], options: &[&str], exit: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(path)
        .args(selection)
        .args(options)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{:?}", output.stderr);
    serde_json::from_slice(&output.stdout).unwrap()
}

fn compare(before: &Value, after: &Value, exit: i32) -> String {
    let directory = tempfile::tempdir().unwrap();
    let before_path = directory.path().join("before.json");
    let after_path = directory.path().join("after.json");
    fs::write(&before_path, serde_json::to_vec(before).unwrap()).unwrap();
    fs::write(&after_path, serde_json::to_vec(after).unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("compare-runs")
        .args([before_path, after_path])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{:?}", output.stderr);
    String::from_utf8(if exit == 0 {
        output.stdout
    } else {
        output.stderr
    })
    .unwrap()
}

#[test]
fn the_latest_json_compares_with_legacy_single_checks_and_batches() {
    let model = Path::new(MODEL);
    let selection = ["--scenario", "Strong", "--property", "NoStarvation"];
    for (selection, exit) in [(selection.as_slice(), 0), (&["--all"][..], 1)] {
        let latest = check(model, selection, &["--json"], exit);
        let legacy = check(model, selection, &["--json-v1"], exit);
        let comparison = compare(&legacy, &latest, 0);
        assert!(comparison.contains("comparison=matching_completed"));
        assert!(!comparison.contains("changed="), "{comparison}");
    }

    let legacy = check(
        model,
        &selection,
        &["--json-v1", "--solver", "exhaustive"],
        0,
    );
    let explicit = check(
        model,
        &selection,
        &["--json-v2", "--solver", "exhaustive"],
        0,
    );
    let comparison = compare(&legacy, &explicit, 0);
    assert!(comparison.contains("changed=options"));
    assert!(comparison.contains("comparison=matching_completed before=holds after=holds"));
}

#[test]
fn v2_cutoffs_and_unknown_inventories_keep_their_meaning() {
    let model = Path::new(MODEL);
    let selection = ["--scenario", "Strong", "--property", "NoStarvation"];
    let done = check(model, &selection, &["--json"], 0);
    let cutoff = check(model, &selection, &["--json", "--work-limit", "0"], 3);
    assert!(
        compare(&done, &cutoff, 0)
            .contains("comparison=cutoff_after_completion before=holds after=cutoff")
    );

    let directory = tempfile::tempdir().unwrap();
    let broken_model = directory.path().join("invalid.model");
    fs::write(&broken_model, "invalid model").unwrap();
    let unknown = check(&broken_model, &["--all"], &["--json"], 2);
    assert!(compare(&done, &unknown, 0).contains("comparison=unknown_after"));
    let mut impossible = unknown;
    impossible["totals"]["queries"] = Value::String("0".into());
    assert!(compare(&done, &impossible, 2).contains("setup diagnostic disagrees"));
}

#[test]
fn contradictory_v2_status_and_identity_are_rejected() {
    let model = Path::new(MODEL);
    let report = check(
        model,
        &["--scenario", "Strong", "--property", "NoStarvation"],
        &["--json"],
        0,
    );
    for (pointer, value, diagnostic) in [
        ("/status", "error", "v2 status disagrees"),
        ("/result/source_sha256", "different", "v2 result identity"),
        ("/result/work_limit", "0", "v2 result identity"),
        ("/result/solver/selected", "auto", "invalid result report"),
        ("/result/solver/selected", "owned", "v2 result identity"),
    ] {
        let mut invalid = report.clone();
        *invalid.pointer_mut(pointer).unwrap() = Value::String(value.into());
        assert!(compare(&report, &invalid, 2).contains(diagnostic));
    }

    let mut explicit_null = report.clone();
    explicit_null["diagnostic"] = Value::Null;
    assert!(compare(&report, &explicit_null, 2).contains("invalid result report"));

    let batch = check(model, &["--all"], &["--json"], 1);
    let mut impossible_row = batch.clone();
    impossible_row["rows"][0]["diagnostic"] = Value::Null;
    assert!(compare(&batch, &impossible_row, 2).contains("invalid result report"));

    let mut impossible_proof = report.clone();
    impossible_proof["proof"] = serde_json::json!({
        "status": "saved",
        "phase": "target",
        "sha256": "0".repeat(64)
    });
    assert!(
        compare(&report, &impossible_proof, 2)
            .contains("proof publication disagrees with the checked proof")
    );
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn proof_publication_failure_does_not_erase_the_checked_outcome() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural-proof");
    let model = examples.join("publishing.model");
    let selection = ["--scenario", "S", "--property", "Valid"];
    let directory = tempfile::tempdir().unwrap();
    let proof = directory.path().join("checked.proof.json");
    let options = [
        "--json",
        "--solver",
        "owned",
        "--proof-out",
        proof.to_str().unwrap(),
    ];
    let saved = check(&model, &selection, &options, 0);
    let collision = check(&model, &selection, &options, 2);
    let text = compare(&saved, &collision, 0);
    assert!(text.contains("comparison=matching_completed before=holds after=holds"));
    assert!(text.contains("after_diagnostic="));
    assert!(!text.contains("before_diagnostic="));

    let mut wrong_phase = saved.clone();
    wrong_phase["proof"]["phase"] = Value::String("facts".into());
    assert!(compare(&saved, &wrong_phase, 2).contains("proof publication disagrees"));
    let mut absent_digest = saved.clone();
    absent_digest["proof"]
        .as_object_mut()
        .unwrap()
        .remove("sha256");
    assert!(compare(&saved, &absent_digest, 2).contains("invalid result report"));
    let mut wrong_engine = saved.clone();
    wrong_engine["result"]["solver"]["selected"] = Value::String("exhaustive".into());
    assert!(compare(&saved, &wrong_engine, 2).contains("v2 result identity"));

    let mut wrong_basis = saved.clone();
    wrong_basis["result"]["verdict"] = Value::String("no_admissible_configuration".into());
    assert!(compare(&saved, &wrong_basis, 2).contains("evidence disagrees"));

    let mut cutoff = check(
        &model,
        &selection,
        &["--json", "--solver", "owned", "--work-limit", "0"],
        3,
    );
    cutoff["result"]["verdict"] = Value::String("holds".into());
    assert!(compare(&saved, &cutoff, 2).contains("evidence disagrees"));

    let inconsistent = check(
        &examples.join("inconsistent.model"),
        &selection,
        &["--json", "--solver", "owned"],
        2,
    );
    assert!(
        compare(&saved, &inconsistent, 0)
            .contains("comparison=changed_verdict before=holds after=no-admissible-configuration")
    );
}

#[test]
fn the_current_check_compares_with_a_report_from_a_published_binary() {
    // Public Forgejo run 750, two-phase-tlc artifact, two-phase-2-Broken-Consistent.check.json.
    let archived: Value =
        serde_json::from_str(include_str!("fixtures/two-phase-check-v1.json")).unwrap();
    let model =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/two-phase-check-v1.model");
    let current = check(
        &model,
        &["--scenario", "Broken", "--property", "Consistent"],
        &["--json-v2", "--work-limit", "5000000"],
        1,
    );
    assert_eq!(archived["source_sha256"], current["source_sha256"]);
    let comparison = compare(&archived, &current, 0);
    assert!(comparison.contains("comparison=matching_completed before=violation after=violation"));
    assert!(!comparison.contains("changed=source_sha256"));
    assert!(!comparison.contains("changed=options"));
}

#[test]
fn trace_publication_failure_preserves_the_verdict_and_failure_in_comparisons() {
    let model = Path::new(MODEL);
    let selection = ["--scenario", "Weak", "--property", "NoStarvation"];
    let directory = tempfile::tempdir().unwrap();
    let destination = directory.path().join("trace.json");
    let options = ["--json", "--trace", destination.to_str().unwrap()];
    let saved = check(model, &selection, &options, 1);
    let collision = check(model, &selection, &options, 2);
    let text = compare(&saved, &collision, 0);
    assert!(text.contains("comparison=matching_completed before=violation after=violation"));
    assert!(text.contains("after_diagnostic="));
    assert!(!text.contains("before_diagnostic="));

    let mut invalid = saved.clone();
    invalid["trace"] = Value::Null;
    assert!(compare(&saved, &invalid, 2).contains("invalid result report"));

    let mut invalid = saved.clone();
    invalid["trace"]["sha256"] = Value::String("Z".repeat(64));
    assert!(compare(&saved, &invalid, 2).contains("trace publication disagrees"));

    let mut invalid = saved.clone();
    invalid["result"]["evidence"]["witness"] = Value::Null;
    assert!(compare(&saved, &invalid, 2).contains("trace publication disagrees"));

    let mut invalid = saved.clone();
    invalid["result"]["verdict"] = Value::String("cutoff".to_owned());
    assert!(compare(&saved, &invalid, 2).contains("trace publication disagrees"));
}
