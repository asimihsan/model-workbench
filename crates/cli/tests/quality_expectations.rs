use std::{fs, path::Path, process::Command};

use serde_json::{Value, json};

const SOURCE: &str = r"
model ProgressEvidence {
  var done: Bool
  var queue: Seq<Bool, 1>
  init { not done and queue == [] }
  action finish() when not done { done := true }
  temporal Progress = always((not done) implies eventually(done))
  temporal Broken = always((not done) implies eventually(done and head(queue)))
  scenario Unfair {}
  scenario Fair { assume weak_fair(finish()) }
  check Progress in Unfair
  check Progress in Fair
  check Broken in Fair
}
";

fn probe(id: &str, scenario: &str, property: &str) -> Value {
    json!({
        "id": id, "scenario": scenario, "property": property,
        "probe": {"kind": "trigger"},
    })
}

fn asserted(id: &str, scenario: &str, property: &str, bindings: Value) -> Value {
    let mut probe = probe(id, scenario, property);
    probe["expect"] = json!({"kind": "holds_with_all_pending", "bindings": bindings});
    probe
}

fn execute(root: &Path, version: u8, probes: &[Value], limit: Option<u64>, code: i32) -> Vec<u8> {
    let source = root.join("progress.model");
    let manifest = root.join("quality.json");
    fs::write(&source, SOURCE).unwrap();
    fs::write(
        &manifest,
        serde_json::to_vec(&json!({
            "schema": format!("model-workbench/quality-probes/v{version}"),
            "probes": probes,
        }))
        .unwrap(),
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
    command.arg("quality").arg(source).arg(manifest);
    if let Some(limit) = limit {
        command.arg("--work-limit").arg(limit.to_string());
    }
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    output.stdout
}

fn report(root: &Path, version: u8, probes: &[Value], limit: Option<u64>, code: i32) -> Value {
    let bytes = execute(root, version, probes, limit, code);
    model_workbench_protocol::quality::v3::QualityReport::decode(&bytes)
        .expect("native expectation report must satisfy the portable contract");
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn print_shop_manifest_detects_a_silently_omitted_job() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("print-shop.model");
    let manifest = root.path().join("progress-coverage.json");
    fs::write(
        &manifest,
        include_str!("../../../examples/print-shop/progress-coverage.json"),
    )
    .unwrap();
    let source = include_str!("../../../examples/print-shop/print_shop.model");
    let trigger = "(j in orders()) implies eventually(j in printed)";
    assert_eq!(source.matches(trigger).count(), 1);
    let weakened = source.replacen(
        trigger,
        "(j == Poster and j in orders()) implies eventually(j in printed)",
        1,
    );

    for (source, code, judgement, reason) in [
        (source, 0, "met", Value::Null),
        (
            weakened.as_str(),
            1,
            "unmet",
            json!("binding_coverage_mismatch"),
        ),
    ] {
        fs::write(&model, source).unwrap();
        let check = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .args([
                "--scenario",
                "RoutineInspection",
                "--property",
                "AllOrdersPrinted",
            ])
            .output()
            .unwrap();
        assert!(check.status.success(), "{check:?}");
        assert!(String::from_utf8_lossy(&check.stdout).contains("verdict=holds"));
        let quality = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("quality")
            .arg(&model)
            .arg(&manifest)
            .output()
            .unwrap();
        assert_eq!(quality.status.code(), Some(code), "{quality:?}");
        let report: Value = serde_json::from_slice(&quality.stdout).unwrap();
        assert_eq!(report["probes"][0]["status"], "complete");
        assert_eq!(report["probes"][0]["judgement"], judgement);
        assert_eq!(report["probes"][0]["reason"], reason);
    }
}

#[test]
fn assertions_preserve_v1_evidence_and_work_at_each_budget_boundary() {
    let root = tempfile::tempdir().unwrap();
    let original = [probe("progress", "Fair", "Progress")];
    let v2 = [asserted("progress", "Fair", "Progress", json!("1"))];
    let full = report(root.path(), 1, &original, None, 0);
    let charged: u64 = full["work"].as_str().unwrap().parse().unwrap();
    for budget in 0..=charged {
        let code = if budget < charged { 3 } else { 0 };
        let v1 = report(root.path(), 1, &original, Some(budget), code);
        let mut updated = report(root.path(), 2, &v2, Some(budget), code);
        assert_eq!(updated["schema"], "model-workbench/quality/v2");
        let row = updated["probes"][0].as_object_mut().unwrap();
        assert_eq!(row.remove("expect"), Some(v2[0]["expect"].clone()));
        let (judgement, reason) = match budget {
            0 => ("unresolved", json!("unstarted")),
            value if value < charged => ("unresolved", json!("cutoff")),
            _ => ("met", Value::Null),
        };
        assert_eq!(row.remove("judgement"), Some(json!(judgement)));
        assert_eq!(row.remove("reason"), Some(reason));
        updated["schema"] = v1["schema"].clone();
        assert_eq!(updated, v1);
    }
}

#[test]
fn unmet_evidence_cutoffs_and_errors_have_distinct_exit_precedence() {
    let root = tempfile::tempdir().unwrap();
    let wrong = asserted("wrong-count", "Fair", "Progress", json!("2"));
    let first = report(root.path(), 2, std::slice::from_ref(&wrong), None, 1);
    assert_eq!(first["status"], "complete");
    assert_eq!(first["probes"][0]["status"], "complete");
    assert_eq!(first["probes"][0]["judgement"], "unmet");
    assert_eq!(first["probes"][0]["reason"], "binding_coverage_mismatch");
    let work = first["work"].as_str().unwrap().parse().unwrap();

    let violation = asserted("violation", "Unfair", "Progress", json!("1"));
    let batch = report(
        root.path(),
        2,
        &[wrong.clone(), violation.clone()],
        Some(work),
        1,
    );
    assert_eq!(batch["status"], "cutoff");
    assert_eq!(batch["probes"][1]["judgement"], "unresolved");
    assert_eq!(batch["probes"][1]["reason"], "unstarted");

    let descriptive = probe("descriptive", "Fair", "Progress");
    let error = asserted("error", "Fair", "Broken", json!("1"));
    let batch = report(
        root.path(),
        2,
        &[wrong, violation, descriptive, error],
        None,
        2,
    );
    assert_eq!(batch["status"], "error");
    assert_eq!(batch["probes"][1]["status"], "complete");
    assert_eq!(batch["probes"][1]["reason"], "violation");
    for key in ["expect", "judgement", "reason"] {
        assert!(batch["probes"][2][key].is_null());
    }
    let error = &batch["probes"][3];
    assert_eq!(error["judgement"], "unresolved");
    assert_eq!(error["reason"], "error");
    assert_eq!(error["diagnostic"]["kind"], "evaluation");
    assert_eq!(
        error["evidence"]["trigger_coverage"]["responses"][0]["pending"],
        "1"
    );
}

#[test]
fn current_manifest_accepts_pending_expectations_at_zero_budget() {
    let root = tempfile::tempdir().unwrap();
    let valid = asserted("probe", "Fair", "Progress", json!("1"));
    let result = report(root.path(), 3, &[valid], Some(0), 3);
    assert_eq!(result["schema"], "model-workbench/quality/v3");
    assert_eq!(result["probes"][0]["judgement"], "unresolved");
    assert_eq!(result["probes"][0]["reason"], "unstarted");
}

#[test]
fn invalid_expectations_fail_before_even_a_zero_budget_run() {
    let root = tempfile::tempdir().unwrap();
    let valid = asserted("probe", "Fair", "Progress", json!("1"));
    let mut null = valid.clone();
    null["expect"] = Value::Null;
    let mut fault = valid.clone();
    fault["probe"] = json!({"kind": "fault"});
    let mut witness = valid.clone();
    witness["probe"] = json!({"kind": "witness", "trace": "missing.json", "required": []});
    let mut positional = valid.clone();
    positional["expect"] = json!(["holds_with_all_pending", "1"]);
    let mut kind = valid.clone();
    kind["expect"]["kind"] = json!("unknown");
    for (version, invalid) in [
        (1, valid.clone()),
        (1, null.clone()),
        (2, null),
        (4, valid),
        (2, fault),
        (2, witness),
        (2, kind),
        (2, positional),
        (2, probe("descriptive", "Fair", "Progress")),
    ]
    .into_iter()
    .chain(
        [
            json!(0),
            json!(1),
            json!(""),
            json!("0"),
            json!("+1"),
            json!(" 1"),
            json!("18446744073709551616"),
        ]
        .into_iter()
        .map(|count| (2, asserted("count", "Fair", "Progress", count))),
    ) {
        assert!(execute(root.path(), version, &[invalid], Some(0), 2).is_empty());
    }
}
