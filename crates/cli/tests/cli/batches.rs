use std::fs;

use super::support::{EXPECTING, assert_run, batch_json, expecting, run};

#[test]
fn check_all_reports_discovered_states_per_query() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("states.model");
    fs::write(
        &model,
        "model Counts {
          var x: Bool
          init { not x }
          action flip() when true { x := not x }
          predicate BeforeFlip = not x
          predicate AfterFlip = x
          scenario S {}
          find reachable BeforeFlip in S expect found
          find reachable AfterFlip in S expect found
        }",
    )
    .unwrap();
    let model = model.to_str().unwrap();
    let all = run(&["check", model, "--all"]);
    let stdout = String::from_utf8(all.stdout).unwrap();
    assert_eq!(all.status.code(), Some(0), "{stdout}");
    let mut lines = stdout.lines();
    for (property, count) in [("BeforeFlip", "states=1"), ("AfterFlip", "states=2")] {
        let line = lines.next().unwrap();
        assert!(line.contains(property), "{line}");
        assert_eq!(line.split_whitespace().last(), Some(count), "{line}");
        let single = run(&["check", model, "--scenario", "S", "--property", property]);
        assert_eq!(single.status.code(), Some(0));
        let single_stdout = String::from_utf8(single.stdout).unwrap();
        assert!(single_stdout.split_whitespace().any(|word| word == count));
    }
    assert_eq!(
        lines.next(),
        Some("queries=2 ok=2 failed=0 cutoff=0 errors=0 with_expect=2")
    );
    assert_eq!(lines.next(), None);
}

#[test]
fn check_all_runs_every_query_and_fails_on_any_mismatch() {
    let (_temp, model) = expecting("expect found");
    let traces = _temp.path().join("traces");
    let output = run(&[
        "check",
        &model,
        "--all",
        "--trace-dir",
        traces.to_str().unwrap(),
    ]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("ok         check AlwaysFalse in S verdict=violation expect=violation")
    );
    assert!(stdout.contains("ok         find reachable IsTrue in S verdict=found expect=found"));
    assert!(stdout.ends_with("queries=2 ok=2 failed=0 cutoff=0 errors=0 with_expect=2\n"));
    for name in ["S-AlwaysFalse.trace.json", "S-IsTrue.trace.json"] {
        let trace = traces.join(name);
        assert_run(
            &["replay", &model, trace.to_str().unwrap()],
            0,
            &["valid-replay"],
        );
    }

    let (_temp, model) = expecting("expect unreachable");
    assert_run(
        &["check", &model, "--all"],
        1,
        &[
            "FAILED     find reachable IsTrue in S verdict=found expect=unreachable",
            "expectation failed: find reachable IsTrue in S expects unreachable, got found",
            "queries=2 ok=1 failed=1",
        ],
    );
    // Without an expectation a query passes as a single check would: holds and found.
    let (_temp, model) = expecting("");
    assert_run(
        &["check", &model, "--all"],
        0,
        &["expect=none", "with_expect=1"],
    );
    assert_run(
        &["check", &model, "--all", "--work-limit", "1"],
        3,
        &["cutoff=2"],
    );
}

#[test]
fn check_all_replaces_its_traces_and_an_error_outranks_a_failure() {
    let (temp, model) = expecting("expect found");
    let traces = temp.path().join("traces");
    let args = [
        "check",
        &model,
        "--all",
        "--trace-dir",
        traces.to_str().unwrap(),
    ];
    assert_run(&args, 0, &["ok=2"]);
    assert_run(&args, 0, &["ok=2 failed=0 cutoff=0 errors=0"]);

    // One query fails its expectation, and a temporal one cannot run: its body
    // names an invariant it cannot read.
    let broken = EXPECTING
        .replace("EXPECT_REACH", "expect unreachable\n  check Back in S")
        .replace(
            "  scenario S {}",
            "  temporal Back = always(IsTrue implies eventually(AlwaysFalse))\n  scenario S {}",
        );
    let path = temp.path().join("broken.model");
    fs::write(&path, broken).unwrap();
    let output = run(&["check", path.to_str().unwrap(), "--all"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("failed=1 cutoff=0 errors=1"), "{stdout}");
    assert!(stdout.contains("error      check Back in S\n"), "{stdout}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("error: check Back in S: "));
}

#[test]
fn check_all_rejects_flags_that_name_one_query() {
    let (_temp, model) = expecting("");
    for (flag, value) in [
        ("--trace", "t.json"),
        ("--instance", "i.json"),
        ("--instance-out", "o.json"),
        ("--mermaid", "d.mmd"),
    ] {
        assert_run(
            &["check", &model, "--all", flag, value],
            2,
            &[&format!("--all cannot be combined with {flag}")],
        );
    }
    assert_run(
        &[
            "check",
            &model,
            "--scenario",
            "S",
            "--property",
            "IsTrue",
            "--trace-dir",
            "d",
        ],
        2,
        &["--trace-dir requires --all"],
    );
    assert_run(&["check", &model], 2, &["missing --scenario (or --all)"]);
}

#[test]
fn check_all_json_preserves_order_and_separates_diagnostics_from_verdicts() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("mixed.model");
    let broken = EXPECTING
        .replace("EXPECT_REACH", "expect unreachable\n  check Back in S")
        .replace(
            "  scenario S {}",
            "  temporal Back = always(IsTrue implies eventually(AlwaysFalse))\n  scenario S {}",
        );
    fs::write(&model, broken).unwrap();
    let args = ["check", model.to_str().unwrap(), "--all"];
    let report = batch_json(&args, 2);
    assert_eq!(report["schema"], "model-workbench/check-all/v1");
    assert_eq!(report["request"]["work_limit_scope"], "per_query");
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["query"]["property"], "AlwaysFalse");
    assert_eq!(rows[0]["query"]["kind"], "invariant");
    assert_eq!(rows[0]["query"]["expectation"], "violation");
    assert_eq!(rows[0]["result"]["verdict"], "violation");
    assert_eq!(rows[0]["result"]["judgement"], "met");
    assert_eq!(rows[1]["query"]["property"], "IsTrue");
    assert_eq!(rows[1]["result"]["judgement"], "unmet");
    assert_eq!(rows[2]["query"]["property"], "Back");
    assert_eq!(rows[2]["status"], "check_error");
    assert!(rows[2]["result"].is_null());
    assert!(rows[2]["diagnostic"].is_object());
    assert_eq!(report["totals"]["completed"], "2");
    assert_eq!(report["totals"]["failed"], "1");
    assert_eq!(report["totals"]["check_diagnostics"], "1");

    let report = batch_json(&[&args[..], &["--work-limit", "1"]].concat(), 2);
    assert_eq!(report["request"]["options"]["work_limit"], "1");
    assert_eq!(report["rows"][0]["result"]["verdict"], "cutoff");
    assert_eq!(report["rows"][1]["result"]["verdict"], "cutoff");
    assert_eq!(report["totals"]["work_cutoffs"], "2");
    assert_eq!(report["totals"]["check_diagnostics"], "1");
}

#[test]
fn check_all_json_separates_failed_writes_and_saves_later_traces() {
    use sha2::{Digest, Sha256};

    let (temp, model) = expecting("expect found");
    let traces = temp.path().join("traces");
    fs::create_dir_all(traces.join("S-AlwaysFalse.trace.json")).unwrap();
    let report = batch_json(
        &[
            "check",
            &model,
            "--all",
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        2,
    );
    assert_eq!(report["rows"][0]["status"], "publication_error");
    assert_eq!(report["rows"][0]["result"]["verdict"], "violation");
    assert_eq!(report["rows"][0]["trace"]["status"], "failed");
    assert!(report["rows"][0]["trace"]["sha256"].is_null());
    let trace = &report["rows"][1]["trace"];
    assert_eq!(trace["status"], "saved");
    assert_eq!(trace["name"], "S-IsTrue.trace.json");
    let bytes = fs::read(traces.join(trace["name"].as_str().unwrap())).unwrap();
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(trace["sha256"], digest);
    assert_eq!(report["totals"]["completed"], "2");
    assert_eq!(report["totals"]["publication_errors"], "1");
    assert_eq!(report["totals"]["ok"], "1");
}

#[test]
fn check_all_json_distinguishes_unknown_unstarted_and_empty_query_lists() {
    let (temp, model) = expecting("expect found");
    let bad_directory = temp.path().join("file");
    fs::write(&bad_directory, "").unwrap();
    let report = batch_json(
        &[
            "check",
            &model,
            "--all",
            "--trace-dir",
            bad_directory.to_str().unwrap(),
        ],
        2,
    );
    assert_eq!(report["totals"]["queries"], "2");
    assert_eq!(report["totals"]["unstarted"], "2");
    assert_eq!(report["rows"][0]["query"]["property"], "AlwaysFalse");
    assert_eq!(report["rows"][0]["status"], "unstarted");
    assert!(report["rows"][0]["result"].is_null());
    assert_eq!(report["diagnostic"]["kind"], "input");

    let invalid = temp.path().join("invalid.model");
    for bytes in [b"model {".as_slice(), b"model \xff".as_slice()] {
        use sha2::{Digest, Sha256};

        fs::write(&invalid, bytes).unwrap();
        let report = batch_json(&["check", invalid.to_str().unwrap(), "--all"], 2);
        let digest: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(report["source_sha256"], digest);
        assert!(report["totals"]["queries"].is_null());
        assert_eq!(report["rows"], serde_json::json!([]));
        assert_eq!(report["diagnostic"]["kind"], "input");
    }

    let empty = temp.path().join("empty.model");
    fs::write(&empty, "model Empty { scenario S {} }").unwrap();
    let report = batch_json(&["check", empty.to_str().unwrap(), "--all"], 0);
    assert_eq!(report["totals"]["queries"], "0");
    assert_eq!(report["rows"], serde_json::json!([]));
    assert!(report["diagnostic"].is_null());
}

fn verdict_words(args: &[&str], code: i32) -> (String, String) {
    let legacy = run(args);
    let neutral = run(&[args, &["--verdict-words"]].concat());
    assert_eq!(legacy.status.code(), Some(code));
    assert_eq!(neutral.status.code(), legacy.status.code());
    assert_eq!(neutral.stderr, legacy.stderr);
    (
        String::from_utf8(legacy.stdout).unwrap(),
        String::from_utf8(neutral.stdout).unwrap(),
    )
}

#[test]
fn neutral_batch_words_keep_raw_verdicts_separate_from_expectations() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mixed.model");
    let source = EXPECTING
        .replace(
            "  scenario S {}",
            "  predicate Never = false\n  scenario S {}\n  scenario Other {}",
        )
        .replace(
            "EXPECT_REACH",
            "expect unreachable\n  check AlwaysFalse in Other\n  find reachable Never in S",
        );
    fs::write(&path, source).unwrap();
    let args = ["check", path.to_str().unwrap(), "--all"];
    let (legacy, neutral) = verdict_words(&args, 1);
    assert!(legacy.contains("FAILED     check AlwaysFalse in Other verdict=violation expect=none"));
    assert!(legacy.ends_with("queries=4 ok=1 failed=3 cutoff=0 errors=0 with_expect=2\n"));
    let rows: Vec<_> = neutral.lines().collect();
    assert!(rows[0].starts_with("verdict=violation check AlwaysFalse in S "));
    assert!(rows[0].ends_with("expect=violation judgement=met"));
    assert!(rows[1].starts_with("verdict=found find reachable IsTrue in S "));
    assert!(rows[1].ends_with("expect=unreachable judgement=unmet"));
    assert!(rows[2].starts_with("verdict=violation check AlwaysFalse in Other "));
    assert!(!rows[2].contains("expect="));
    assert!(rows[3].starts_with("verdict=unreachable find reachable Never in S "));
    assert!(!rows[3].contains("judgement="));
    assert_eq!(
        rows[4],
        "queries=4 exit_ok=1 exit_failed=3 exit_cutoff=0 exit_errors=0 with_expect=2"
    );

    let (_, neutral) = verdict_words(&[&args[..], &["--work-limit", "1"]].concat(), 3);
    let first = neutral.lines().next().unwrap();
    assert!(first.starts_with("verdict=cutoff "));
    assert!(first.ends_with("expect=violation judgement=unresolved"));
}

#[test]
fn neutral_batch_words_keep_publication_errors_and_diagnostics_separate() {
    let (temp, model) = expecting("expect found");
    let traces = temp.path().join("traces");
    fs::create_dir_all(traces.join("S-AlwaysFalse.trace.json")).unwrap();
    let (legacy, neutral) = verdict_words(
        &[
            "check",
            &model,
            "--all",
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        2,
    );
    assert!(legacy.contains("error      check AlwaysFalse in S verdict=violation"));
    let first = neutral.lines().next().unwrap();
    assert!(first.starts_with("verdict=violation check AlwaysFalse in S "));
    assert!(first.ends_with("expect=violation judgement=met publication=error"));
    assert!(neutral.contains("exit_errors=1"));

    let broken = EXPECTING
        .replace("EXPECT_REACH", "expect found\n  check Back in S")
        .replace(
            "  scenario S {}",
            "  temporal Back = always(IsTrue implies eventually(AlwaysFalse))\n  scenario S {}",
        );
    fs::write(&model, broken).unwrap();
    let (_, neutral) = verdict_words(&["check", &model, "--all"], 2);
    assert!(neutral.contains("\ndiagnostic check Back in S\n"));
}

#[test]
fn neutral_batch_words_reject_inapplicable_or_repeated_arguments() {
    let (_temp, model) = expecting("expect found");
    assert_run(
        &["check", &model, "--verdict-words"],
        2,
        &["--verdict-words requires --all"],
    );
    assert_run(
        &["check", &model, "--all", "--json-v1", "--verdict-words"],
        2,
        &["--verdict-words cannot be combined with --json-v1"],
    );
    assert_eq!(
        run(&[
            "check",
            &model,
            "--all",
            "--verdict-words",
            "--verdict-words"
        ])
        .status
        .code(),
        Some(2),
    );
}
