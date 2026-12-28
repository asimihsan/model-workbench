use std::{fs, path::Path, process, process::Command};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ROLLBACK: &str = include_str!("../../../examples/rollback/rollback.model");
const QUIESCENT: &str = "Quiescent implies running == intent";

fn probe(source: &str, scenario: &str, property: &str, expression: &str, arms: &[u8]) -> Value {
    let start = source.find(expression).expect("selected expression");
    let digest: String = Sha256::digest(source.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    json!({
        "id": scenario,
        "scenario": scenario,
        "property": property,
        "probe": {"kind": "branch", "source_sha256": digest, "start": start, "end": start + expression.len()},
        "expect": {"kind": "holds_with_visited_arms", "arms": arms},
    })
}

fn run(root: &Path, source: &str, manifest: Value, limit: Option<u64>) -> process::Output {
    let model = root.join("model.model");
    let probes = root.join("probes.json");
    fs::write(&model, source).unwrap();
    fs::write(&probes, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
    command.arg("quality").arg(model).arg(probes);
    if let Some(limit) = limit {
        command.arg("--work-limit").arg(limit.to_string());
    }
    command.output().unwrap()
}

fn manifest(probes: Vec<Value>) -> Value {
    json!({"schema": "model-workbench/quality-probes/v3", "probes": probes})
}

fn report(output: process::Output, exit: i32) -> Value {
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    use model_workbench_protocol::quality::v3::QualityReport;
    let checked = QualityReport::decode(&output.stdout)
        .expect("CLI must emit a valid portable quality report");
    assert_eq!(
        checked.schema,
        model_workbench_protocol::quality::v3::ReportSchema::V3
    );
    let schema = schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<QualityReport>();
    let schema = serde_json::to_value(schema).unwrap();
    let decoded = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        jsonschema::validator_for(&schema)
            .unwrap()
            .is_valid(&decoded)
    );
    decoded
}

#[test]
fn rollback_controls_distinguish_coverage_from_a_holding_invariant() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let scope = |source: &str| probe(source, "fifo", "ConvergedWhenQuiescent", QUIESCENT, &[0, 1]);
    let published_manifest: Value = serde_json::from_str(include_str!(
        "../../../examples/rollback/branch-coverage.json"
    ))
    .unwrap();
    assert_eq!(published_manifest, manifest(vec![scope(ROLLBACK)]));
    let good = run(root, ROLLBACK, published_manifest, None);
    if !cfg!(feature = "branch-coverage") {
        let unavailable = report(good, 2);
        assert_eq!(
            unavailable["probes"][0]["diagnostic"]["kind"],
            "unsupported"
        );
        assert_eq!(unavailable["probes"][0]["reason"], "unsupported_branch");
        return;
    }
    let good = report(good, 0);
    assert_eq!(good["schema"], "model-workbench/quality/v3");
    let working = &good["probes"][0];
    assert_eq!(working["judgement"], "met");
    assert_eq!(working["evidence"]["result"]["verdict"], "holds");
    assert_eq!(
        working["evidence"]["branches"]["entered_arms"],
        json!([0, 1])
    );
    assert_eq!(working["evidence"]["branches"]["exhaustive"], true);

    let work: u64 = good["work"].as_str().unwrap().parse().unwrap();
    let tight = report(
        run(
            root,
            ROLLBACK,
            manifest(vec![scope(ROLLBACK)]),
            Some(work - 1),
        ),
        3,
    );
    assert_eq!(tight["probes"][0]["status"], "cutoff");
    assert_eq!(tight["probes"][0]["judgement"], "unresolved");
    assert_eq!(
        tight["probes"][0]["evidence"]["branches"]["exhaustive"],
        false
    );

    let broken = ROLLBACK.replacen("when queueCanTake", "when false and queueCanTake", 1);
    assert_ne!(broken, ROLLBACK);
    let broken = report(run(root, &broken, manifest(vec![scope(&broken)]), None), 1);
    let failed = &broken["probes"][0];
    assert_eq!(failed["evidence"]["result"]["verdict"], "holds");
    assert_eq!(failed["judgement"], "unmet");
    assert_eq!(failed["reason"], "branch_missing");
    assert_eq!(failed["evidence"]["branches"]["entered_arms"], json!([0]));
    assert_eq!(failed["evidence"]["branches"]["exhaustive"], true);
}

#[cfg(feature = "branch-coverage")]
#[test]
fn invalid_and_unsupported_selections_do_not_report_absence() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let original = probe(
        ROLLBACK,
        "fifo",
        "ConvergedWhenQuiescent",
        QUIESCENT,
        &[0, 1],
    );

    let mut stale = original.clone();
    stale["probe"]["source_sha256"] = json!("0".repeat(64));
    let mut unsupported = original.clone();
    unsupported["id"] = json!("unsupported");
    unsupported["probe"]["end"] = json!(unsupported["probe"]["start"].as_u64().unwrap() + 1);
    let failures = report(
        run(root, ROLLBACK, manifest(vec![stale, unsupported]), None),
        2,
    );
    assert_eq!(failures["probes"][0]["diagnostic"]["kind"], "input");
    assert_eq!(failures["probes"][1]["diagnostic"]["kind"], "unsupported");
    assert_eq!(failures["probes"][1]["reason"], "unsupported_branch");
    assert_eq!(failures["probes"][0]["judgement"], "unresolved");
    assert_eq!(failures["probes"][1]["judgement"], "unresolved");

    let mut wrong_arm = original.clone();
    wrong_arm["expect"]["arms"] = json!([2]);
    let invalid = report(run(root, ROLLBACK, manifest(vec![wrong_arm]), None), 2);
    assert_eq!(invalid["probes"][0]["diagnostic"]["kind"], "input");
    assert_eq!(invalid["probes"][0]["judgement"], "unresolved");

    let v2 = json!({"schema": "model-workbench/quality-probes/v2", "probes":[original]});
    let rejected = run(root, ROLLBACK, v2, None);
    assert_eq!(rejected.status.code(), Some(2));
    assert!(rejected.stdout.is_empty());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("requires quality probes v3"));
}

#[cfg(feature = "branch-coverage")]
#[test]
fn evaluation_errors_charge_the_shared_quality_budget() {
    let expression = "if flag then head(queue) else true";
    let source = format!(
        "model Branch {{
        var flag: Bool
        var queue: Seq<Bool, 1>
        init {{ flag == false and queue == [] }}
        action flip() when not flag {{ flag := true }}
        invariant Safe = {expression}
        scenario S {{}}
        check Safe in S
    }}"
    );
    let directory = tempfile::tempdir().unwrap();
    let first = probe(&source, "S", "Safe", expression, &[1]);
    let failure = report(
        run(
            directory.path(),
            &source,
            manifest(vec![first.clone()]),
            None,
        ),
        2,
    );
    let work: u64 = failure["work"].as_str().unwrap().parse().unwrap();
    assert!(work > 0);
    assert_eq!(failure["probes"][0]["diagnostic"]["kind"], "evaluation");
    assert!(
        failure["probes"][0]["diagnostic"]["message"]
            .as_str()
            .unwrap()
            .contains("EmptyHead")
    );

    let mut repeat = first.clone();
    repeat["id"] = json!("repeat");
    let shared = report(
        run(
            directory.path(),
            &source,
            manifest(vec![first, repeat]),
            Some(work),
        ),
        2,
    );
    assert_eq!(shared["work"], work.to_string());
    assert_eq!(shared["probes"][0]["status"], "error");
    assert_eq!(shared["probes"][1]["status"], "unstarted");
}

#[cfg(feature = "branch-coverage")]
#[test]
fn branch_probes_apply_to_conditionals_and_payload_matches() {
    let conditional = "if flag then true else true";
    let matching = "match item { Data(b) => (b or not b), Idle => false }";
    let source = format!(
        "model Branch {{
        enum Message {{ Idle, Data(Bool) }}
        var flag: Bool
        var item: Message
        init {{ flag == false and item == Data(false) }}
        action flip() when true {{ flag := not flag }}
        action change() when item == Data(false) {{ item := Data(true) }}
        invariant Conditional = {conditional}
        invariant Matching = {matching}
        scenario S {{}}
        check Conditional in S
        check Matching in S
    }}"
    );
    let directory = tempfile::tempdir().unwrap();
    let first = probe(&source, "S", "Conditional", conditional, &[0, 1]);
    let mut second = probe(&source, "S", "Matching", matching, &[0]);
    second["id"] = json!("match");
    let checked = report(
        run(
            directory.path(),
            &source,
            manifest(vec![first, second]),
            None,
        ),
        0,
    );
    for (row, entered) in checked["probes"]
        .as_array()
        .unwrap()
        .iter()
        .zip([json!([0, 1]), json!([0])])
    {
        assert_eq!(row["evidence"]["result"]["verdict"], "holds");
        assert_eq!(row["evidence"]["branches"]["entered_arms"], entered);
        assert_eq!(row["evidence"]["branches"]["exhaustive"], true);
        assert_eq!(row["judgement"], "met");
    }
}

#[cfg(feature = "branch-coverage")]
#[test]
fn a_failing_invariant_keeps_visits_but_does_not_establish_absence() {
    let directory = tempfile::tempdir().unwrap();
    let probe = probe(
        ROLLBACK,
        "reorderable",
        "ConvergedWhenQuiescent",
        QUIESCENT,
        &[0, 1],
    );
    let checked = report(
        run(directory.path(), ROLLBACK, manifest(vec![probe]), None),
        1,
    );
    let row = &checked["probes"][0];
    assert_eq!(row["judgement"], "unmet");
    assert_eq!(row["reason"], "violation");
    assert_eq!(row["evidence"]["result"]["verdict"], "violation");
    assert_eq!(row["evidence"]["branches"]["exhaustive"], false);
    assert_eq!(row["evidence"]["branches"]["entered_arms"], json!([0, 1]));
}
