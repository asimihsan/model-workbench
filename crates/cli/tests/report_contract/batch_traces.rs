use std::{fs, path::Path, process::Command};

use serde_json::Value;
use sha2::{Digest, Sha256};

const MODEL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/fair-lock/fair_lock.model"
);

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
}

fn batch(format: &str, directory: &Path, extra: &[&str], code: i32) -> Value {
    let result = cli()
        .args(["check", MODEL, "--all", format, "--trace-dir"])
        .arg(directory)
        .args(extra)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(code), "{result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn batch_traces_keep_the_legacy_filenames_and_replay_format() {
    let temp = tempfile::tempdir().unwrap();
    let current = temp.path().join("current");
    let legacy = temp.path().join("legacy");
    let report = batch("--json", &current, &[], 1);
    batch("--json-v1", &legacy, &[], 1);
    assert_eq!(report["request"]["save_traces"], true);
    let rows = report["rows"].as_array().unwrap();
    let saved: Vec<_> = rows
        .iter()
        .filter(|row| row["trace"]["status"] == "saved")
        .collect();
    assert_eq!(saved.len(), 2);
    for row in saved {
        let query = &row["query"];
        let name = format!(
            "{}-{}.trace.json",
            query["scenario"].as_str().unwrap(),
            query["property"].as_str().unwrap()
        );
        let path = current.join(&name);
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes, fs::read(legacy.join(&name)).unwrap());
        assert_eq!(
            row["trace"]["sha256"],
            Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        assert!(
            cli()
                .args(["replay", MODEL])
                .arg(path)
                .output()
                .unwrap()
                .status
                .success()
        );
    }

    let before = fs::read(current.join("Weak-NoStarvation.trace.json")).unwrap();
    fs::write(current.join("Weak-NoStarvation.trace.json"), "old trace").unwrap();
    let rerun = batch("--json-v2", &current, &[], 1);
    assert_eq!(rerun, report);
    assert_eq!(
        fs::read(current.join("Weak-NoStarvation.trace.json")).unwrap(),
        before
    );
    let empty = temp.path().join("zero");
    let cutoff = batch("--json", &empty, &["--work-limit", "0"], 3);
    assert!(
        cutoff["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["trace"]["status"] == "unavailable")
    );
    assert_eq!(fs::read_dir(empty).unwrap().count(), 0);
}

#[test]
fn batch_retains_completed_checks_after_an_individual_trace_cannot_be_written() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("out");
    let saved = batch("--json", &target, &[], 1);
    let obstructed = target.join("Weak-NoStarvation.trace.json");
    fs::remove_file(&obstructed).unwrap();
    fs::create_dir(&obstructed).unwrap();
    let collision = batch("--json", &target, &[], 2);

    let terminal = cli()
        .args(["check", MODEL, "--all", "--solver", "auto", "--trace-dir"])
        .arg(&target)
        .output()
        .unwrap();
    assert_eq!(terminal.status.code(), Some(2), "{terminal:?}");
    let text = String::from_utf8(terminal.stdout).unwrap();
    assert!(text.contains("verdict=violation"), "{text}");
    assert_eq!(
        text.lines()
            .filter(|line| line.starts_with("trace=failed "))
            .count(),
        1
    );
    let totals = &saved["totals"];
    let footer = format!(
        "queries={} ok={} failed={} cutoff={} errors=0",
        totals["queries"].as_str().unwrap(),
        totals["passed"].as_str().unwrap(),
        totals["failed"].as_str().unwrap(),
        totals["cutoffs"].as_str().unwrap(),
    );
    assert!(
        text.lines()
            .any(|line| line.starts_with(&footer) && line.ends_with("trace_errors=1"))
    );

    let bare = cli()
        .args(["check", MODEL, "--all", "--trace-dir"])
        .arg(&target)
        .output()
        .unwrap();
    assert_eq!(bare.status.code(), Some(2), "{bare:?}");
    let legacy = cli()
        .args([
            "check",
            MODEL,
            "--all",
            "--solver",
            "exhaustive",
            "--trace-dir",
        ])
        .arg(&target)
        .output()
        .unwrap();
    assert_eq!(bare.status, legacy.status);
    assert_eq!(bare.stdout, legacy.stdout);
    assert!(String::from_utf8_lossy(&bare.stderr).contains("error: check NoStarvation in Weak:"));

    assert_eq!(saved["totals"], collision["totals"]);
    let rows = collision["rows"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .filter(|row| row["trace"]["status"] == "failed")
            .count(),
        1
    );
    for (left, right) in saved["rows"].as_array().unwrap().iter().zip(rows) {
        assert_eq!(left["result"], right["result"]);
    }

    let before = temp.path().join("before.json");
    let after = temp.path().join("after.json");
    fs::write(&before, serde_json::to_vec(&saved).unwrap()).unwrap();
    let compare = |report: &Value| {
        fs::write(&after, serde_json::to_vec(report).unwrap()).unwrap();
        cli()
            .arg("compare-runs")
            .args([&before, &after])
            .output()
            .unwrap()
    };
    let result = compare(&collision);
    assert!(result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("after_diagnostic="));

    let mut hidden = collision.clone();
    let failed = hidden["rows"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["trace"]["status"] == "failed")
        .unwrap();
    failed["trace"] = serde_json::json!({"status": "unavailable"});
    let result = compare(&hidden);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("trace publication disagrees"));

    let mut missing = collision;
    missing["rows"][0].as_object_mut().unwrap().remove("trace");
    let result = compare(&missing);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("trace receipt disagrees"));

    let invalid_directory = temp.path().join("file");
    fs::write(&invalid_directory, "cannot create a directory here").unwrap();
    let stopped = batch("--json", &invalid_directory, &[], 2);
    assert!(stopped["diagnostic"].is_object());
    assert_eq!(stopped["totals"]["queries"], Value::Null);
    assert_eq!(stopped["rows"], serde_json::json!([]));
}

fn run_batch_v2(path: &std::path::Path, flags: &[&str], exit: i32) -> Value {
    let output = cli()
        .arg("check")
        .arg(path)
        .args(["--all", "--json-v2"])
        .args(flags)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/check-all/v2");
    report
}

#[test]
fn v2_auto_batch_preserves_diagnostics_and_inconsistent_facts_before_later_results() {
    // The free set crosses the automatic selector's cutoff for small
    // searches. The flag fact makes the partial branch deterministic.
    let source = r#"
model MixedStructural {
    sig Worker
    const choices: Set<Worker>
    const flag: Bool
    const empty: Seq<Bool, 1>
    fact Legal = flag
    predicate Explodes = head(empty)
    predicate ShortCircuit = if flag then true else head(empty)
    invariant NeverFlag = not flag
    predicate Present = flag
    scenario Free {
        scope Worker = {A, B, C, D, E, F, G, H, I, J, K, L, M}
        bind empty = []
    }
    scenario Contradictory extends Free {
        bind flag = false
    }
    find instance Explodes in Free
    check NeverFlag in Free
    find instance Present in Contradictory
    find instance ShortCircuit in Free expect found
    find instance Present in Free expect found
}
"#;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("mixed-structural.model");
    fs::write(&path, source).unwrap();
    let options = ["--solver", "auto", "--work-limit", "10000000"];
    let terminal = cli()
        .arg("check")
        .arg(&path)
        .arg("--all")
        .args(options)
        .output()
        .unwrap();
    assert_eq!(terminal.status.code(), Some(2), "{terminal:?}");
    let parallel_text = cli()
        .arg("check")
        .arg(&path)
        .args(["--all", "--jobs", "2"])
        .args(options)
        .output()
        .unwrap();
    assert_eq!(parallel_text.status.code(), terminal.status.code());
    assert_eq!(parallel_text.stdout, terminal.stdout);
    assert_eq!(parallel_text.stderr, terminal.stderr);
    let text = String::from_utf8(terminal.stdout).unwrap();
    let mut lines = text.lines();
    for label in [
        "find instance Explodes in Free",
        "check NeverFlag in Free",
        "find instance Present in Contradictory",
        "find instance ShortCircuit in Free",
        "find instance Present in Free",
    ] {
        assert!(
            lines.any(|line| line == label),
            "{label} missing in order: {text}"
        );
    }
    assert!(text.contains("diagnostic: "));
    assert!(text.contains("verdict=no-admissible-configuration"));
    assert!(text.contains("queries=5 ok=2 failed=1 cutoff=0 errors=2 with_expect=2"));

    let checked = run_batch_v2(&path, &options, 2);
    let parallel = run_batch_v2(
        &path,
        &[
            "--solver",
            "auto",
            "--work-limit",
            "10000000",
            "--jobs",
            "2",
        ],
        2,
    );
    assert_eq!(parallel, checked);
    let rows = checked["rows"].as_array().unwrap();
    assert_eq!(checked["request"]["work_limit_scope"], "per_query");
    assert_eq!(checked["totals"]["queries"], "5");
    assert_eq!(checked["totals"]["diagnostics"], "1");
    assert_eq!(checked["totals"]["failed"], "1");
    assert_eq!(checked["totals"]["no_admissible_configuration"], "1");
    assert_eq!(checked["totals"]["passed"], "2");

    for (row, (scenario, property, status, field)) in rows.iter().zip([
        ("Free", "Explodes", 2, "diagnostic"),
        ("Free", "NeverFlag", 1, "result"),
        ("Contradictory", "Present", 2, "result"),
        ("Free", "ShortCircuit", 0, "result"),
        ("Free", "Present", 0, "result"),
    ]) {
        assert_eq!(row["query"]["scenario"], scenario);
        assert_eq!(row["query"]["property"], property);
        let single = cli()
            .arg("check")
            .arg(&path)
            .args(["--scenario", scenario, "--property", property, "--json-v2"])
            .args(options)
            .output()
            .unwrap();
        assert_eq!(single.status.code(), Some(status), "{single:?}");
        let single: Value = serde_json::from_slice(&single.stdout).unwrap();
        assert_eq!(row["status"], single["status"]);
        assert_eq!(row[field], single[field]);
    }
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["diagnostic"]["kind"], "evaluation");
    assert!(
        rows[0]["diagnostic"]["message"]
            .as_str()
            .unwrap()
            .contains("EmptyHead")
    );
    assert!(rows[0].get("result").is_none());
    assert_eq!(rows[1]["result"]["verdict"], "violation");
    assert_eq!(rows[2]["result"]["verdict"], "no_admissible_configuration");
    assert!(rows[2]["result"]["instance"].is_null());
    assert_eq!(rows[3]["result"]["solver"]["selected"], "exhaustive");
    assert_eq!(rows[3]["result"]["verdict"], "instance_found");
    assert_eq!(rows[4]["result"]["verdict"], "instance_found");
    if cfg!(feature = "owned-structural-solver") {
        assert_eq!(
            rows[2]["result"]["evidence"]["basis"]["kind"],
            "checked_contradiction"
        );
        assert_eq!(rows[2]["result"]["evidence"]["basis"]["phase"], "facts");
        assert_eq!(
            rows[3]["result"]["solver"]["reason"],
            "unsupported_expression"
        );
        assert_eq!(rows[4]["result"]["solver"]["selected"], "owned");
    } else {
        assert_eq!(
            rows[2]["result"]["evidence"]["kind"],
            "exhaustive_no_instance"
        );
        assert_eq!(rows[3]["result"]["solver"]["reason"], "solver_unavailable");
    }
}

#[test]
fn v2_batch_preserves_source_order_and_per_query_engines_and_limits() {
    use std::fmt::Write as _;

    let mut constants = "const flag: Bool\n".to_owned();
    let mut bindings = "bind flag = true\n".to_owned();
    for index in 0..12 {
        writeln!(constants, "const option{index}: Bool").unwrap();
        writeln!(bindings, "bind option{index} = false").unwrap();
    }
    let source = format!(
        "model Mixed {{
        {constants}
        fact Legal = flag
        var done: Bool
        init {{ done == false }}
        action finish() when not done {{ done := true }}
        predicate Allowed = flag
        predicate Impossible = false
        invariant Safe = done or not done
        temporal EventuallyDone = always((not done) implies eventually(done))
        scenario Free {{}}
        scenario Fixed {{ {bindings} assume weak_fair(finish()) }}
        find instance Allowed in Free expect found
        check Safe in Fixed expect holds
        check EventuallyDone in Fixed expect holds
        find instance Impossible in Free expect not_found
    }}"
    );
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("mixed.model");
    fs::write(&path, &source).unwrap();
    let traces = directory.path().join("traces");
    let checked = run_batch_v2(
        &path,
        &[
            "--solver",
            "auto",
            "--work-limit",
            "10000000",
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        0,
    );
    assert_eq!(fs::read_dir(traces).unwrap().count(), 0);
    assert_eq!(checked["request"]["work_limit_scope"], "per_query");
    assert_eq!(checked["request"]["work_limit"], "10000000");
    assert_eq!(checked["totals"]["queries"], "4");
    assert_eq!(checked["totals"]["completed"], "4");
    assert_eq!(checked["totals"]["passed"], "4");
    assert!(checked["diagnostic"].is_null());
    let rows = checked["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    let structural_engine = if cfg!(feature = "owned-structural-solver") {
        "owned"
    } else {
        "exhaustive"
    };
    for (row, (property, engine, verdict)) in rows.iter().zip([
        ("Allowed", structural_engine, "instance_found"),
        ("Safe", "exhaustive", "holds"),
        ("EventuallyDone", "exhaustive", "holds"),
        ("Impossible", structural_engine, "instance_not_found"),
    ]) {
        assert_eq!(row["query"]["property"], property);
        assert_eq!(row["status"], "checked");
        assert_eq!(row["trace"]["status"], "unavailable");
        assert_eq!(row["result"]["solver"]["selected"], engine);
        assert_eq!(row["result"]["verdict"], verdict);
        assert_eq!(row["result"]["work_limit"], "10000000");
    }
    let default = run_batch_v2(&path, &["--work-limit", "10000000"], 0);
    assert!(default["request"]["solver"].is_null());
    let default_rows = default["rows"].as_array().unwrap();
    assert_eq!(default_rows.len(), rows.len());
    for (default_row, explicit_row) in default_rows.iter().zip(rows) {
        assert!(default_row["result"]["solver"]["requested"].is_null());
        for field in ["selection", "verdict", "evidence", "work_limit"] {
            assert_eq!(default_row["result"][field], explicit_row["result"][field]);
        }
        for field in ["reason", "selected"] {
            assert_eq!(
                default_row["result"]["solver"][field],
                explicit_row["result"]["solver"][field],
            );
        }
    }
    let terminal = cli()
        .arg("check")
        .arg(&path)
        .args(["--all", "--work-limit", "10000000"])
        .output()
        .unwrap();
    assert!(terminal.status.success(), "{terminal:?}");
    let text = String::from_utf8(terminal.stdout).unwrap();
    if cfg!(feature = "owned-structural-solver") {
        assert!(text.contains("solver=owned"));
        assert!(text.contains("evidence=checked-contradiction phase=target"));
    } else {
        assert!(!text.contains("solver=owned"));
    }
    assert!(text.contains("ok         check EventuallyDone in Fixed verdict=holds"));
    assert!(text.ends_with("queries=4 ok=4 failed=0 cutoff=0 errors=0 with_expect=4\n"));

    let cutoff = run_batch_v2(&path, &["--solver", "auto", "--work-limit", "0"], 3);
    assert_eq!(cutoff["totals"]["cutoffs"], "4");
    assert_eq!(cutoff["totals"]["completed"], "0");
    for row in cutoff["rows"].as_array().unwrap() {
        assert_eq!(row["result"]["verdict"], "cutoff");
    }

    let strict = run_batch_v2(&path, &["--solver", "owned"], 2);
    let strict_rows = strict["rows"].as_array().unwrap();
    assert_eq!(strict_rows.len(), 4);
    if cfg!(feature = "owned-structural-solver") {
        let rows = strict_rows;
        assert_eq!(rows[0]["result"]["verdict"], "instance_found");
        assert_eq!(rows[1]["diagnostic"]["kind"], "unsupported");
        assert_eq!(rows[2]["diagnostic"]["kind"], "unsupported");
        assert_eq!(
            rows[3]["result"]["evidence"]["basis"]["kind"],
            "checked_contradiction"
        );
        assert_eq!(strict["totals"]["diagnostics"], "2");
        assert_eq!(strict["totals"]["completed"], "2");
    } else {
        for row in strict_rows {
            assert_eq!(row["diagnostic"]["kind"], "unsupported");
            assert!(row.get("result").is_none());
        }
        assert_eq!(strict["totals"]["diagnostics"], "4");
        assert_eq!(strict["totals"]["completed"], "0");
    }

    fs::write(&path, source.replace("expect not_found", "expect found")).unwrap();
    let violation = run_batch_v2(&path, &[], 1);
    assert_eq!(violation["totals"]["failed"], "1");
    assert_eq!(
        violation["rows"][3]["result"]["verdict"],
        "instance_not_found"
    );
    assert_eq!(violation["rows"][3]["result"]["judgement"], "unmet");
}

#[test]
fn reruns_leave_prior_bytes_explicitly_outside_the_new_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let traces = temp.path().join("traces");
    let model = temp.path().join("fair_lock.model");
    let source = fs::read_to_string(MODEL).unwrap();
    fs::write(&model, &source).unwrap();

    let run = |flags: &[&str], exit| {
        let checked = cli()
            .arg("check")
            .arg(&model)
            .args(["--all", "--scenario", "Weak", "--json", "--trace-dir"])
            .arg(&traces)
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(checked.status.code(), Some(exit), "{checked:?}");
        model_workbench_protocol::check::v2::Envelope::decode(&checked.stdout).unwrap();
        let report: Value = serde_json::from_slice(&checked.stdout).unwrap();
        let row = report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["query"]["property"] == "NoStarvation")
            .unwrap()
            .clone();
        (row, String::from_utf8(checked.stderr).unwrap())
    };
    let (first, _) = run(&[], 1);
    assert_eq!(first["trace"]["status"], "saved");
    let previous = traces.join("Weak-NoStarvation.trace.json");
    let previous_bytes = fs::read(&previous).unwrap();
    let unrelated = traces.join("Other-Property.trace.json");
    fs::write(&unrelated, b"unrelated trace").unwrap();

    let check_unavailable = |row: &Value, stderr: &str, verdict| {
        assert_eq!(row["result"]["verdict"], verdict);
        assert_eq!(row["trace"], serde_json::json!({"status": "unavailable"}));
        assert!(stderr.contains("no fresh trace for this check"), "{stderr}");
        assert!(stderr.contains("Weak-NoStarvation.trace.json"), "{stderr}");
        assert!(!stderr.contains("Other-Property.trace.json"), "{stderr}");
        assert_eq!(fs::read(&previous).unwrap(), previous_bytes);
        assert_eq!(fs::read(&unrelated).unwrap(), b"unrelated trace");
    };
    let (cutoff, stderr) = run(&["--work-limit", "0"], 3);
    check_unavailable(&cutoff, &stderr, "cutoff");

    let repaired = source.replace("weak_fair(acquire(c))", "strong_fair(acquire(c))");
    assert_ne!(repaired, source);
    fs::write(&model, repaired).unwrap();
    let (holds, stderr) = run(&[], 0);
    check_unavailable(&holds, &stderr, "holds");
    let replay = cli()
        .arg("replay")
        .arg(&model)
        .arg(&previous)
        .output()
        .unwrap();
    assert_eq!(replay.status.code(), Some(2), "{replay:?}");
}

#[test]
fn batch_cannot_replace_a_model_named_like_its_trace() {
    let source = fs::read(MODEL).unwrap();
    for flag in ["--json-v1", "--json"] {
        let temp = tempfile::tempdir().unwrap();
        let model = temp.path().join("Weak-NoStarvation.trace.json");
        fs::write(&model, &source).unwrap();
        let directory = if cfg!(unix) && flag == "--json" {
            let directory = temp.path().join("alias");
            #[cfg(unix)]
            std::os::unix::fs::symlink(temp.path(), &directory).unwrap();
            directory
        } else {
            temp.path().to_owned()
        };
        let output = cli()
            .arg("check")
            .arg(&model)
            .args(["--all", flag, "--trace-dir"])
            .arg(directory)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let row = report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| {
                row["query"]["scenario"] == "Weak" && row["query"]["property"] == "NoStarvation"
            })
            .unwrap();
        assert_eq!(row["result"]["verdict"], "violation");
        assert_eq!(row["trace"]["status"], "failed");
        assert!(
            row["trace"]["diagnostic"]["message"]
                .as_str()
                .unwrap()
                .contains("aliases protected path")
        );
        assert_eq!(fs::read(&model).unwrap(), source);
    }
}
