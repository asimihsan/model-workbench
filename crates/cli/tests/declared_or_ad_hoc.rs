use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use model_workbench_protocol::check::v2::{
    Check, Expectation, Judgement, QueryOrigin, Report, Verdict,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MODEL: &str = r"
model Toggle {
  var active: Bool
  init { not active }
  action enable() when not active { active := true }
  invariant NeverActive = not active
  scenario Declared {}
  scenario Other {}
  check NeverActive in Declared expect violation
}
";

fn fixture(source: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("toggle.model"), source).unwrap();
    directory
}

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn check(root: &Path, scenario: &str, options: &[&str]) -> Output {
    let mut args = vec![
        "check",
        "toggle.model",
        "--scenario",
        scenario,
        "--property",
        "NeverActive",
        "--declared-or-ad-hoc",
    ];
    args.extend(options);
    run(root, &args)
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn a_declared_result_keeps_its_expectation_and_original_source() {
    let directory = fixture(MODEL);
    let selected = check(
        directory.path(),
        "Declared",
        &["--json", "--derived-model", "unused.model"],
    );
    assert_eq!(selected.status.code(), Some(0), "{selected:?}");
    let report = Report::decode(&selected.stdout).unwrap();
    assert!(matches!(
        report.request.query_origin,
        Some(QueryOrigin::Declared {})
    ));
    assert_eq!(
        report.source_sha256.as_deref(),
        Some(digest(MODEL.as_bytes()).as_str())
    );
    let Check::Checked { result } = report.check else {
        panic!("expected checked result")
    };
    assert_eq!(result.verdict, Verdict::Violation);
    assert_eq!(result.expectation, Some(Expectation::Violation));
    assert_eq!(result.judgement, Some(Judgement::Met));
    assert!(!directory.path().join("unused.model").exists());

    let ordinary = run(
        directory.path(),
        &[
            "check",
            "toggle.model",
            "--scenario",
            "Declared",
            "--property",
            "NeverActive",
            "--json-v2",
        ],
    );
    assert_eq!(ordinary.status.code(), Some(0), "{ordinary:?}");
    let mut selected: Value = serde_json::from_slice(&selected.stdout).unwrap();
    selected["request"]
        .as_object_mut()
        .unwrap()
        .remove("query_origin");
    assert_eq!(
        selected,
        serde_json::from_slice::<Value>(&ordinary.stdout).unwrap()
    );
}

#[test]
fn a_synthesized_result_binds_both_sources_and_its_trace() {
    let source = MODEL.replace('\n', "\r\n");
    let directory = fixture(&source);
    let root = directory.path();
    let output = check(
        root,
        "Other",
        &[
            "--json",
            "--derived-model",
            "derived.model",
            "--trace",
            "path.json",
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = Report::decode(&output.stdout).unwrap();
    let Some(QueryOrigin::Synthesized {
        original_source_sha256,
    }) = report.request.query_origin
    else {
        panic!("missing synthesis provenance");
    };
    assert_eq!(original_source_sha256, digest(source.as_bytes()).as_str());
    let derived = fs::read_to_string(root.join("derived.model")).unwrap();
    assert_eq!(
        derived.replace("\r\n  check NeverActive in Other\r\n", ""),
        source
    );
    assert_eq!(
        report.source_sha256.as_deref(),
        Some(digest(derived.as_bytes()).as_str())
    );
    let Check::Checked { result } = report.check else {
        panic!("expected checked result")
    };
    assert_eq!(result.verdict, Verdict::Violation);
    assert_eq!(result.expectation, None);
    assert_eq!(result.judgement, None);
    assert!(
        run(root, &["replay", "derived.model", "path.json"])
            .status
            .success()
    );
    assert!(
        !run(root, &["replay", "toggle.model", "path.json"])
            .status
            .success()
    );

    let well_formed: Value = serde_json::from_slice(&output.stdout).unwrap();
    let schema =
        serde_json::to_value(model_workbench_protocol::check::v2::single_schema()).unwrap();
    assert!(
        jsonschema::validator_for(&schema)
            .unwrap()
            .is_valid(&well_formed)
    );

    let mut forged = well_formed.clone();
    forged["request"]["query_origin"]["original_source_sha256"] = forged["source_sha256"].clone();
    assert!(Report::decode(&serde_json::to_vec(&forged).unwrap()).is_err());
    let mut forged = well_formed;
    forged["request"]["query_origin"] = json!({"kind":"unresolved"});
    assert!(Report::decode(&serde_json::to_vec(&forged).unwrap()).is_err());
}

#[test]
fn ambiguity_missing_evidence_paths_and_cutoff_are_distinct() {
    let directory = fixture(MODEL);
    let root = directory.path();
    let cutoff = check(root, "Other", &["--json", "--work-limit", "0"]);
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    let cut_report = Report::decode(&cutoff.stdout).unwrap();
    assert!(matches!(
        cut_report.request.query_origin,
        Some(QueryOrigin::Synthesized { .. })
    ));

    let invalid = check(root, "Other", &["--json", "--trace", "path.json"]);
    assert_eq!(invalid.status.code(), Some(2), "{invalid:?}");
    assert!(
        String::from_utf8(invalid.stderr)
            .unwrap()
            .contains("requires --derived-model")
    );
    assert!(!root.join("path.json").exists());

    let conflict = check(
        root,
        "Other",
        &["--json", "--derived-model", "same", "--trace", "same"],
    );
    assert_eq!(conflict.status.code(), Some(2), "{conflict:?}");
    assert!(!root.join("same").exists());
    fs::write(root.join("existing.model"), b"leave this unchanged").unwrap();
    let occupied = check(
        root,
        "Other",
        &[
            "--json",
            "--derived-model",
            "existing.model",
            "--trace",
            "not-created.json",
        ],
    );
    assert_eq!(occupied.status.code(), Some(2), "{occupied:?}");
    assert_eq!(
        fs::read(root.join("existing.model")).unwrap(),
        b"leave this unchanged"
    );
    assert!(!root.join("not-created.json").exists());
    let conflict = check(root, "Declared", &["--ad-hoc"]);
    assert_eq!(conflict.status.code(), Some(2), "{conflict:?}");

    let duplicate = MODEL.replace("check NeverActive in Declared expect violation",
        "check NeverActive in Declared expect violation\n check NeverActive in Declared expect holds");
    fs::write(root.join("toggle.model"), duplicate).unwrap();
    let invalid = check(
        root,
        "Declared",
        &["--json", "--derived-model", "unused.model"],
    );
    assert_eq!(invalid.status.code(), Some(2), "{invalid:?}");
    let report = Report::decode(&invalid.stdout).unwrap();
    assert!(matches!(
        report.request.query_origin,
        Some(QueryOrigin::Unresolved {})
    ));
    assert!(
        String::from_utf8(invalid.stderr)
            .unwrap()
            .contains("duplicate query")
    );
    assert!(!root.join("unused.model").exists());
}

#[test]
fn legacy_json_keeps_its_existing_ad_hoc_contract() {
    let directory = fixture(MODEL);
    let declared = check(directory.path(), "Declared", &["--json-v1"]);
    assert_eq!(declared.status.code(), Some(0), "{declared:?}");
    let declared: Value = serde_json::from_slice(&declared.stdout).unwrap();
    assert_eq!(declared["schema"], "model-workbench/check/v1");
    assert_eq!(declared["request"]["ad_hoc"], false);
    let synthesized = check(directory.path(), "Other", &["--json-v1"]);
    assert_eq!(synthesized.status.code(), Some(1), "{synthesized:?}");
    let synthesized: Value = serde_json::from_slice(&synthesized.stdout).unwrap();
    assert_eq!(synthesized["request"]["ad_hoc"], true);
    assert_eq!(
        synthesized["request"]["baseline_source_sha256"],
        digest(MODEL.as_bytes())
    );
}

#[test]
fn a_declared_reachability_query_does_not_need_to_be_synthesizable() {
    let source = MODEL
        .replace(
            "invariant NeverActive = not active",
            "predicate NeverActive = not active",
        )
        .replace(
            "check NeverActive in Declared expect violation",
            "find reachable NeverActive in Declared expect found",
        );
    let directory = fixture(&source);
    let root = directory.path();
    let declared = check(root, "Declared", &["--json"]);
    assert_eq!(declared.status.code(), Some(0), "{declared:?}");
    let report = Report::decode(&declared.stdout).unwrap();
    assert!(matches!(
        report.request.query_origin,
        Some(QueryOrigin::Declared {})
    ));
    let Check::Checked { result } = report.check else {
        panic!("expected a reachability result")
    };
    assert_eq!(result.verdict, Verdict::Found);
    assert_eq!(result.expectation, Some(Expectation::Found));

    let missing = check(root, "Other", &["--json"]);
    assert_eq!(missing.status.code(), Some(2), "{missing:?}");
    assert!(
        String::from_utf8(missing.stderr)
            .unwrap()
            .contains("ad hoc checks require")
    );
}
