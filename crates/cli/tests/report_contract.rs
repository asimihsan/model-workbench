use std::{fs, process::Command};

use serde_json::Value;
use sha2::{Digest, Sha256};
#[path = "report_contract/configuration.rs"]
mod configuration;

#[path = "report_contract/pinned.rs"]
mod pinned;

#[path = "report_contract/trace.rs"]
mod trace;

const SOURCE: &str = "model Flags {
    const flag: Bool
    fact Legal = flag
    invariant Valid = flag
    scenario S {}
    check Valid in S expect holds
}";

fn check_decimal_fields(stats: &Value, fields: &[&str]) {
    for field in fields {
        let text = stats[*field]
            .as_str()
            .unwrap_or_else(|| panic!("{field} must be a decimal string"));
        let parsed = text.parse::<u64>().expect("valid u64");
        assert_eq!(parsed.to_string(), text, "{field} must be canonical");
    }
}

#[test]
fn legacy_check_reports_keep_their_required_fields_and_exact_integers() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.model");
    fs::write(&path, SOURCE).unwrap();
    let digest: String = Sha256::digest(SOURCE.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    for (limit, exit, verdict, judgement) in [
        ("9007199254740993", 0, "holds", "met"),
        ("18446744073709551615", 0, "holds", "met"),
        ("0", 3, "cutoff", "unresolved"),
    ] {
        for (selection, batch, schema) in [
            (
                ["--scenario", "S", "--property", "Valid"].as_slice(),
                false,
                "model-workbench/check/v1",
            ),
            (&["--all"], true, "model-workbench/check-all/v1"),
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("check")
                .arg(&path)
                .args(selection)
                .args(["--json-v1", "--work-limit", limit])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(exit), "{output:?}");
            let document: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(document["schema"], schema);
            assert_eq!(document["source_sha256"].as_str(), Some(digest.as_str()));
            assert_eq!(document.get("diagnostic"), Some(&Value::Null));
            assert_eq!(document["request"]["options"]["work_limit"], limit);
            let result = if batch {
                assert_eq!(document["request"]["work_limit_scope"], "per_query");
                let rows = document["rows"].as_array().unwrap();
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0]["query"]["property"], "Valid");
                assert_eq!(rows[0]["status"], "checked");
                assert_eq!(document["totals"]["queries"], "1");
                &rows[0]["result"]
            } else {
                assert_eq!(document["request"]["property"], "Valid");
                assert!(document["evidence"].is_object());
                &document["result"]
            };
            assert_eq!(result["selection"]["scenario"], "S");
            assert_eq!(result["selection"]["property"], "Valid");
            assert!(result["selection"]["scope"].is_object());
            assert_eq!(result["verdict"], verdict);
            assert_eq!(result["expectation"], "holds");
            assert_eq!(result["judgement"], judgement);
            assert_eq!(result["has_witness"], false);
            check_decimal_fields(
                &result["stats"],
                &[
                    "work",
                    "structural_work",
                    "transition_work",
                    "candidates_started",
                    "admissible_instances",
                    "states",
                    "named_edges",
                ],
            );
        }
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn legacy_owned_text_and_json_share_the_verdict_and_evidence_spelling() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.model");
    fs::write(&path, SOURCE).unwrap();
    let check = |json: bool| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&path)
            .args([
                "--scenario",
                "S",
                "--property",
                "Valid",
                "--solver",
                "owned",
            ])
            .args(["--work-limit", "18446744073709551615"])
            .args(json.then_some("--json-v1"))
            .output()
            .unwrap()
    };
    let json = check(true);
    let text = check(false);
    assert_eq!(json.status.code(), Some(0));
    assert_eq!(text.status, json.status);
    let report: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(
        report["schema"],
        "model-workbench/owned-structural-check/v1"
    );
    assert_eq!(report["outcome"], "holds");
    assert_eq!(
        report["evidence_basis"],
        "solver_unsat_and_typed_facts_witness"
    );
    assert_eq!(report["work_limit"], "18446744073709551615");
    assert!(report.get("proof").is_none());
    for phase in ["target", "facts", "verification"] {
        check_decimal_fields(&report[phase], &["limit", "used"]);
    }
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.starts_with("holds (solver_unsat_and_typed_facts_witness)\nexpected holds (met)\n")
    );
}

fn run_v2(path: &std::path::Path, extra: &[&str], exit: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(path)
        .args(["--scenario", "S", "--property", "Valid", "--json-v2"])
        .args(extra)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/check/v2");
    report
}

#[test]
fn v2_reports_exhaustive_results_and_typed_errors_without_changing_v1() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.model");
    fs::write(&path, SOURCE).unwrap();
    let checked = run_v2(&path, &["--work-limit", "9007199254740993"], 0);
    assert_eq!(checked["status"], "checked");
    assert_eq!(checked["request"]["work_limit"], "9007199254740993");
    assert_eq!(checked["result"]["work_limit"], "9007199254740993");
    assert_eq!(checked["result"]["solver"]["selected"], "exhaustive");
    assert_eq!(checked["result"]["solver"]["reason"], "default");
    assert_eq!(checked["result"]["verdict"], "holds");
    assert_eq!(checked["result"]["judgement"], "met");
    assert_eq!(checked["source_sha256"], checked["result"]["source_sha256"]);

    let cutoff = run_v2(&path, &["--solver", "exhaustive", "--work-limit", "0"], 3);
    assert_eq!(cutoff["status"], "checked");
    assert_eq!(cutoff["result"]["verdict"], "cutoff");
    assert_eq!(cutoff["result"]["judgement"], "unresolved");
    assert_eq!(cutoff["result"]["solver"]["reason"], "explicit");

    if !cfg!(feature = "owned-structural-solver") {
        let explicit = run_v2(&path, &["--solver", "owned"], 2);
        assert_eq!(explicit["status"], "error");
        assert_eq!(explicit["diagnostic"]["kind"], "unsupported");
        assert!(explicit.get("result").is_none());

        let automatic = run_v2(&path, &["--solver", "auto"], 0);
        assert_eq!(
            automatic["result"]["solver"]["reason"],
            "solver_unavailable"
        );
        assert_eq!(automatic["result"]["verdict"], "holds");

        let proof = directory.path().join("unavailable.proof.json");
        let automatic = run_v2(
            &path,
            &["--solver", "auto", "--proof-out", proof.to_str().unwrap()],
            0,
        );
        assert_eq!(automatic["proof"]["status"], "unavailable");
        assert!(!proof.exists());
    }

    fs::write(
        &path,
        SOURCE.replace("fact Legal = flag", "fact Legal = false"),
    )
    .unwrap();
    let inconsistent = run_v2(&path, &[], 2);
    assert_eq!(inconsistent["status"], "checked");
    assert_eq!(
        inconsistent["result"]["verdict"],
        "no_admissible_configuration"
    );
    assert!(inconsistent["result"]["evidence"].get("stats").is_none());

    fs::write(&path, "new invalid model").unwrap();
    let invalid = run_v2(&path, &[], 2);
    assert_eq!(invalid["status"], "error");
    assert_eq!(invalid["diagnostic"]["kind"], "input");
    assert_eq!(invalid["source_sha256"].as_str().unwrap().len(), 64);
    assert!(invalid.get("result").is_none());

    for (args, diagnostic) in [
        (
            ["--json-v2", "--json"].as_slice(),
            "unexpected or repeated argument",
        ),
        (
            &["--json-v2", "--all", "--scenario", "S"],
            "--all cannot be combined with --scenario or --property",
        ),
        (
            &["--json-v2", "--instance", "missing.json"],
            "cannot be combined with --instance. Use --json-v1",
        ),
        (
            &[
                "--json-v2",
                "--all",
                "--solver",
                "auto",
                "--proof-out",
                "unused.json",
            ],
            "--all cannot be combined with --proof-out",
        ),
        (
            &["--json-v2", "--proof-work-limit", "20"],
            "--proof-work-limit (proof checking uses --work-limit)",
        ),
        (
            &["--solver", "auto"],
            "--solver auto requires --json or --json-v2",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&path)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn v2_owned_modes_check_proofs_and_preserve_failed_and_incomplete_results() {
    use std::path::PathBuf;

    let examples =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural-proof");
    let original = examples.join("publishing.model");
    let safe = run_v2(&original, &["--solver", "auto"], 0);
    let result = &safe["result"];
    assert_eq!(result["verdict"], "holds");
    assert_eq!(result["solver"]["selected"], "owned");
    assert_eq!(result["evidence"]["basis"]["kind"], "checked_contradiction");
    assert_eq!(result["evidence"]["basis"]["phase"], "target");
    assert!(result["evidence"]["work"]["proof_verification"]["used"].is_string());
    assert!(result["instance"]["bindings"].is_array());
    assert!(result["evidence"].get("stats").is_none());

    let inconsistent = run_v2(
        &examples.join("inconsistent.model"),
        &["--solver", "owned"],
        2,
    );
    assert_eq!(inconsistent["status"], "checked");
    assert_eq!(
        inconsistent["result"]["verdict"],
        "no_admissible_configuration"
    );
    assert_eq!(
        inconsistent["result"]["evidence"]["basis"]["kind"],
        "checked_contradiction"
    );
    assert_eq!(
        inconsistent["result"]["evidence"]["basis"]["phase"],
        "facts"
    );
    assert!(inconsistent["result"]["instance"].is_null());

    let directory = tempfile::tempdir().unwrap();
    let broken = directory.path().join("publishing.model");
    let source = fs::read_to_string(&original).unwrap();
    let weakened = source.replace(
        "(Granted(t, Review) in grants) implies (Granted(t, Stage) in grants)",
        "t == t",
    );
    assert_ne!(weakened, source);
    fs::write(&broken, weakened).unwrap();
    let unavailable = directory.path().join("violation.proof.json");
    let violation = run_v2(
        &broken,
        &[
            "--solver",
            "auto",
            "--proof-out",
            unavailable.to_str().unwrap(),
        ],
        1,
    );
    assert_eq!(violation["result"]["verdict"], "violation");
    assert_eq!(
        violation["result"]["evidence"]["basis"]["kind"],
        "typed_target_witness"
    );
    assert!(violation["result"]["instance"]["bindings"].is_array());
    assert_eq!(violation["proof"]["status"], "unavailable");
    assert!(!unavailable.exists());

    let cutoff = run_v2(&original, &["--solver", "auto", "--work-limit", "0"], 3);
    assert_eq!(cutoff["result"]["verdict"], "cutoff");
    assert_eq!(cutoff["result"]["evidence"]["basis"]["kind"], "incomplete");
    assert!(cutoff["result"]["evidence"]["work"]["proof_verification"].is_null());
}

fn run_batch_v2(path: &std::path::Path, flags: &[&str], exit: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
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
    let checked = run_batch_v2(&path, &["--solver", "auto", "--work-limit", "10000000"], 0);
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
        assert_eq!(row["result"]["solver"]["selected"], engine);
        assert_eq!(row["result"]["verdict"], verdict);
        assert_eq!(row["result"]["work_limit"], "10000000");
    }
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

#[cfg(feature = "owned-structural-solver")]
#[path = "report_contract/proof.rs"]
mod proof;

#[test]
fn routing_benchmark_fixture_has_working_positive_and_negative_controls() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/structural-proof/routing.model");
    let cases = [
        ("Tiny", "exhaustive", "instance_not_found"),
        ("Guarded", "owned", "instance_not_found"),
        ("Permissive", "owned", "instance_found"),
    ];
    for (scenario, selected, verdict) in cases {
        if selected == "owned" && !cfg!(feature = "owned-structural-solver") {
            continue;
        }
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&source)
            .args([
                "--scenario",
                scenario,
                "--property",
                "OfflineRoute",
                "--solver",
                "auto",
                "--json-v2",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["result"]["verdict"], verdict);
        assert_eq!(report["result"]["solver"]["selected"], selected);
        assert_eq!(report["result"]["judgement"], "met");
    }
}
