use std::{fs, path::Path, process::Command};

use model_workbench_protocol::contrast::v1::{BatchReport, Report, batch_schema};
use serde_json::{Value, json};

const SOURCE: &str = "model Step {
    const repaired: Bool
    var broken: Bool
    init { not broken }
    action proceed() when not broken { broken := not repaired }
    invariant Safe = not broken
    scenario Original { bind repaired = false }
    scenario Repaired { bind repaired = true }
    scenario Unchanged extends Original {}
    check Safe in Original expect violation
}";

fn contrast(model: &Path, extra: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("contrast")
        .arg(model)
        .args([
            "--mode",
            "behavior",
            "--baseline",
            "Original",
            "--property",
            "Safe",
            "--json",
        ])
        .args(extra)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    if value["schema"] == "model-workbench/contrast-batch/v1" {
        let decoded = BatchReport::decode(&output.stdout).unwrap();
        assert_eq!(serde_json::to_value(decoded).unwrap(), value);
        let schema = serde_json::to_value(batch_schema()).unwrap();
        jsonschema::draft202012::new(&schema)
            .unwrap()
            .validate(&value)
            .unwrap();
    }
    value
}

#[test]
fn a_batch_replays_one_baseline_and_keeps_independent_alternative_verdicts() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("original.model");
    let derived = root.path().join("derived.model");
    let traces = root.path().join("traces");
    fs::write(&source, SOURCE).unwrap();
    let batch = contrast(
        &source,
        &[
            "--alternative",
            "Repaired",
            "--alternative",
            "Unchanged",
            "--ad-hoc",
            "--derived-model",
            derived.to_str().unwrap(),
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        0,
    );
    assert_eq!(batch["schema"], "model-workbench/contrast-batch/v1");
    assert_eq!(batch["status"], "complete");
    assert_eq!(batch["rows"][0]["contrast"]["baseline"]["origin"], "search");
    assert_eq!(
        batch["rows"][1]["contrast"]["baseline"]["origin"],
        "supplied"
    );
    let first = traces.join("01/01-baseline.trace.json");
    let second = traces.join("02/01-baseline.trace.json");
    assert_eq!(fs::read(&first).unwrap(), fs::read(second).unwrap());
    for (index, (name, verdict)) in [("Repaired", "holds"), ("Unchanged", "violation")]
        .into_iter()
        .enumerate()
    {
        let single = contrast(
            &derived,
            &[
                "--alternative",
                name,
                "--baseline-trace",
                first.to_str().unwrap(),
            ],
            0,
        );
        let from_batch = &batch["rows"][index]["contrast"];
        assert_eq!(from_batch["assessment"], single["assessment"]);
        assert_eq!(from_batch["alternative"]["result"]["verdict"], verdict);
        assert_eq!(
            from_batch["alternative"]["result"],
            single["alternative"]["result"]
        );
    }

    let publication_failure = contrast(
        &derived,
        &[
            "--alternative",
            "Repaired",
            "--alternative",
            "Unchanged",
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        2,
    );
    assert_eq!(publication_failure["status"], "error");
    assert_eq!(publication_failure["rows"][0]["status"], "complete");
    assert!(publication_failure["rows"][0]["publication_error"]["message"].is_string());

    let mut tampered = publication_failure;
    tampered["rows"][0]["publication_error"]["message"] = json!("unrelated error");
    assert!(BatchReport::decode(&serde_json::to_vec(&tampered).unwrap()).is_err());

    let cutoff = contrast(
        &derived,
        &[
            "--alternative",
            "Repaired",
            "--alternative",
            "Unchanged",
            "--work-limit",
            "0",
        ],
        3,
    );
    assert_eq!(cutoff["status"], "cutoff");
    assert_eq!(cutoff["known_work"], "0");
    assert_eq!(cutoff["rows"][0]["status"], "unstarted");
    assert_eq!(cutoff["rows"][1]["status"], "unstarted");
}

#[test]
fn batch_keeps_known_work_and_reports_rejected_alternatives() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("with-checks.model");
    let declared = SOURCE.trim_end().strip_suffix('}').unwrap();
    fs::write(
        &source,
        format!("{declared}\ncheck Safe in Repaired\ncheck Safe in Unchanged\n}}"),
    )
    .unwrap();
    let choices = ["--alternative", "Repaired", "--alternative", "Unchanged"];
    let complete = contrast(&source, &choices, 0);
    let first = &complete["rows"][0]["contrast"];
    let limit = first["work"].as_str().unwrap();
    let exact = contrast(
        &source,
        &[choices.as_slice(), &["--work-limit", limit]].concat(),
        3,
    );
    assert_eq!(exact["known_work"], limit);
    assert_eq!(exact["rows"][0]["status"], "complete");
    assert_eq!(exact["rows"][1]["status"], "unstarted");

    let mut false_charge = complete.clone();
    false_charge["known_work"] = json!("0");
    let mut false_order = complete.clone();
    false_order["rows"].as_array_mut().unwrap().swap(0, 1);
    let mut false_unstarted = exact.clone();
    false_unstarted["rows"][1]["contrast"] = Value::Null;
    false_unstarted["rows"][1]["publication_error"] = Value::Null;
    let mut different_baseline = complete.clone();
    different_baseline["rows"][1]["contrast"]["baseline"]["replay"]["sha256"] =
        json!("a".repeat(64));
    let mut false_derived = complete.clone();
    false_derived["rows"][0]["contrast"]["request"]["ad_hoc"] = json!(true);
    false_derived["rows"][0]["contrast"]["request"]["baseline_source_sha256"] = Value::Null;
    let mut false_publication = complete.clone();
    false_publication["rows"][0]["publication_error"] = json!({
        "kind": "input", "message": "did not occur", "span": null
    });
    for tampered in [
        false_charge,
        false_order,
        false_unstarted,
        different_baseline,
        false_derived,
        false_publication,
    ] {
        assert!(BatchReport::decode(&serde_json::to_vec(&tampered).unwrap()).is_err());
    }

    // A standalone setup cutoff has no stages or known charges. Inside a
    // batch it must appear as a rejected row with an unknown charge.
    let mut disguised_cutoff = complete.clone();
    disguised_cutoff["status"] = json!("cutoff");
    disguised_cutoff["known_work"] = json!(limit);
    disguised_cutoff["rows"][1]["status"] = json!("cutoff");
    let row = disguised_cutoff["rows"][1]["contrast"]
        .as_object_mut()
        .unwrap();
    for field in ["baseline", "alternative", "input_changes", "assessment"] {
        row.insert(field.into(), Value::Null);
    }
    row.insert("status".into(), json!("cutoff"));
    row.insert("work".into(), json!("0"));
    row.insert("stages".into(), json!([]));
    row.insert(
        "diagnostic".into(),
        json!({"kind": "cutoff", "message": "setup stopped", "span": null}),
    );
    assert!(
        Report::decode(&serde_json::to_vec(&disguised_cutoff["rows"][1]["contrast"]).unwrap())
            .is_ok()
    );
    assert!(BatchReport::decode(&serde_json::to_vec(&disguised_cutoff).unwrap()).is_err());

    let stage_work = |name: &str| {
        first["stages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stage| stage["name"] == name)
            .unwrap()["work"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let search_work = stage_work("baseline_check");
    let replay_work = stage_work("baseline_replay");
    assert!(replay_work > 1);
    let partial_replay_budget = (search_work + replay_work - 1).to_string();
    let partial = contrast(
        &source,
        &[
            choices.as_slice(),
            &["--work-limit", &partial_replay_budget],
        ]
        .concat(),
        3,
    );
    assert_eq!(partial["known_work"], search_work.to_string());
    assert_eq!(partial["work_is_lower_bound"], true);
    assert_eq!(partial["rows"][0]["status"], "cutoff");
    assert_eq!(partial["rows"][1]["status"], "unstarted");

    let mixed = contrast(
        &source,
        &["--alternative", "Missing", "--alternative", "Repaired"],
        2,
    );
    assert_eq!(mixed["rows"][0]["status"], "error");
    assert!(mixed["rows"][0]["diagnostic"]["message"].is_string());
    assert_eq!(
        mixed["rows"][1]["contrast"]["alternative"]["result"]["verdict"],
        "holds"
    );
}

#[test]
fn batch_preparation_errors_preserve_source_identity() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("malformed.model");
    fs::write(&source, [255]).unwrap();
    let report = contrast(
        &source,
        &[
            "--alternative",
            "Repaired",
            "--alternative",
            "Unchanged",
            "--ad-hoc",
        ],
        2,
    );
    assert_eq!(report["schema"], "model-workbench/contrast-batch/v1");
    assert_eq!(report["status"], "error");
    assert!(report["original_source_sha256"].is_string());
    assert!(report["source_sha256"].is_null());
    assert_eq!(report["known_work"], "0");
    assert!(report["rows"].as_array().unwrap().is_empty());
}
