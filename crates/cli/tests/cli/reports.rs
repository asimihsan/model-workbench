use std::fs;

use super::support::{LOCK, ROLLBACK, assert_run, json_check, repo_root, run};

#[test]
fn json_check_shares_verdict_and_work_with_text_at_each_limit() {
    for limit in ["0", "1", "64", "512", "18446744073709551615"] {
        let args = [
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--work-limit",
            limit,
            "--progress",
        ];
        let text = run(&args);
        let json = json_check(
            &[&args[..], &["--json-v1"]].concat(),
            text.status.code().unwrap(),
        );
        let result = &json["result"];
        assert!(json["diagnostic"].is_null(), "{json}");
        assert_eq!(json["request"]["options"]["work_limit"], limit);
        assert_eq!(json["source_sha256"].as_str().unwrap().len(), 64);
        let text = String::from_utf8(text.stdout).unwrap();
        assert!(text.contains(&format!(
            "verdict={} work={} states={}",
            result["verdict"].as_str().unwrap(),
            result["stats"]["work"].as_str().unwrap(),
            result["stats"]["states"].as_str().unwrap(),
        )));
        if !result["progress"].is_null() {
            assert_eq!(result["verdict"], "cutoff");
            assert_eq!(result["progress"]["kind"], "invariant_cutoff");
        }
    }
}

#[test]
fn json_check_preserves_expected_violation_and_distinguishes_saved_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("expected.model");
    let source = repo_root().join(ROLLBACK);
    let expected = fs::read_to_string(source).unwrap().replace(
        "check ConvergedWhenQuiescent in reorderable",
        "check ConvergedWhenQuiescent in reorderable expect violation",
    );
    fs::write(&model, &expected).unwrap();
    let trace = dir.path().join("test.trace.json");
    let args = [
        "check",
        model.to_str().unwrap(),
        "--scenario",
        "reorderable",
        "--property",
        "ConvergedWhenQuiescent",
        "--trace",
        trace.to_str().unwrap(),
        "--json-v1",
    ];
    let first = json_check(&args, 0);
    assert_eq!(first["result"]["verdict"], "violation");
    assert_eq!(first["result"]["expectation"], "violation");
    assert_eq!(first["result"]["judgement"], "met");
    assert_eq!(first["evidence"]["trace"]["status"], "saved");
    assert_run(&["replay", args[1], args[7]], 0, &[]);
    let bytes = fs::read(&trace).unwrap();
    assert_eq!(first["evidence"]["trace"]["sha256"], json_digest(&bytes));
    assert_eq!(first["source_sha256"], json_digest(expected.as_bytes()));

    let second = json_check(&args, 2);
    assert_eq!(second["result"], first["result"]);
    assert_eq!(second["evidence"]["trace"]["status"], "failed");
    assert_eq!(second["diagnostic"]["kind"], "input");
    assert_eq!(fs::read(&trace).unwrap(), bytes);
}

#[test]
fn json_check_distinguishes_input_resource_diagnostic_from_search_cutoff() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("too-large.model");
    fs::write(&model, vec![b' '; model_workbench::SOURCE_BYTE_LIMIT + 1]).unwrap();
    let json = json_check(
        &[
            "check",
            model.to_str().unwrap(),
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--json-v1",
        ],
        3,
    );
    assert!(json["result"].is_null());
    assert!(json["source_sha256"].is_null());
    assert_eq!(json["diagnostic"]["kind"], "cutoff");
}

fn json_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;

    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hash, byte| {
            write!(hash, "{byte:02x}").unwrap();
            hash
        })
}

#[test]
fn json_check_binds_diagnostic_to_invalid_utf8_source() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("invalid.model");
    fs::write(&model, [255]).unwrap();
    let json = json_check(
        &[
            "check",
            model.to_str().unwrap(),
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--json-v1",
        ],
        2,
    );
    assert!(json["result"].is_null());
    assert_eq!(json["diagnostic"]["kind"], "input");
    assert_eq!(json["source_sha256"], json_digest(&[255]));
}

#[test]
fn json_check_reports_a_pinned_instance_and_an_unavailable_trace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock.instance.json");
    let instance = json_check(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--instance-out",
            path.to_str().unwrap(),
            "--json-v1",
        ],
        0,
    );
    assert_eq!(instance["evidence"]["instance"]["status"], "saved");
    let trace = dir.path().join("unused.trace.json");
    let check = json_check(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--instance",
            path.to_str().unwrap(),
            "--trace",
            trace.to_str().unwrap(),
            "--json-v1",
        ],
        0,
    );
    assert_eq!(check["request"]["instance_requested"], true);
    assert!(check["request"]["instance"].is_object());
    assert_eq!(check["result"]["verdict"], "holds");
    assert!(check["result"]["expectation"].is_null());
    assert_eq!(check["evidence"]["trace"]["status"], "unavailable");
    assert!(!trace.exists());
}

#[test]
fn temporal_cutoff_progress_does_not_change_the_verdict_or_report_prefix() {
    let path = repo_root().join(LOCK);
    let document = model_workbench::prepare(&fs::read_to_string(path).unwrap()).unwrap();
    let complete = model_workbench::check(&document, "Weak", "NoStarvation", None).unwrap();
    assert_eq!(complete.outcome, model_workbench::Outcome::Violation);
    let limit = (complete.stats.work - 1).to_string();
    let mut args = vec![
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "NoStarvation",
        "--work-limit",
        &limit,
    ];
    let ordinary = run(&args);
    assert_eq!(ordinary.status.code(), Some(3));
    args.push("--progress");
    let observed = run(&args);
    assert_eq!(observed.status.code(), Some(3));
    assert_eq!(observed.stderr, ordinary.stderr);
    assert!(observed.stdout.starts_with(&ordinary.stdout));
    assert_eq!(
        &observed.stdout[ordinary.stdout.len()..],
        b"progress=temporal-cutoff phase=witness graph_complete=true\n"
    );
    args.push("--json-v1");
    let observed = json_check(&args, 3);
    assert_eq!(
        observed["result"]["progress"],
        serde_json::json!({"kind": "temporal_cutoff", "phase": "witness", "graph_complete": true}),
    );
    let mut plain = args;
    plain.retain(|flag| *flag != "--progress");
    let plain = json_check(&plain, 3);
    assert!(plain["result"]["progress"].is_null());
    assert_eq!(plain["result"]["stats"], observed["result"]["stats"]);
    assert_eq!(plain["result"]["verdict"], observed["result"]["verdict"]);
}
