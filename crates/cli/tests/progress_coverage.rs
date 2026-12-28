use std::{fs, path::Path, process::Command};

use model_workbench::prepare;
use serde_json::{Value, json};

const PRINT_SHOP: &str = include_str!("../../../examples/print-shop/print_shop.model");
const MANIFEST: &str = include_str!("../../../examples/print-shop/quality.json");
const PROGRESS: &str = "(j in orders()) implies eventually(j in printed)";
const DUPLICATED: &str = "(Poster in orders()) implies eventually(Poster in printed)";
const INSPECT: &str = "action inspect() when inspectLedger and mode == Ready and unread() != {}";
const SCENARIO: &str = "RoutineInspection";
const PROPERTY: &str = "AllOrdersPrinted";

const QUERIES: [(&str, &str, &str); 7] = [
    ("LateBookmark", "NoSkippedPage", "violation"),
    ("BellsOnly", "NoSkippedPage", "violation"),
    ("ReadThrough", "NoSkippedPage", "holds"),
    ("ReadThrough", PROPERTY, "violation"),
    (SCENARIO, "NoSkippedPage", "holds"),
    (SCENARIO, PROPERTY, "holds"),
    (SCENARIO, "Recovered", "found"),
];

fn replace_one(source: &str, from: &str, to: &str) -> String {
    assert_eq!(source.matches(from).count(), 1, "{from}");
    source.replace(from, to)
}

fn run(command: &str, path: &Path, args: &[&str], expected_code: i32) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg(command)
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(expected_code), "{output:?}");
    output.stdout
}

fn checked_rows(report: &Value, broken: bool) {
    assert_eq!(report["schema"], "model-workbench/check-all/v1");
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), QUERIES.len());
    for (row, (scenario, property, verdict)) in rows.iter().zip(QUERIES) {
        let detected = broken && scenario == SCENARIO && property == PROPERTY;
        assert_eq!(row["status"], "checked");
        assert_eq!(row["query"]["scenario"], scenario);
        assert_eq!(row["query"]["property"], property);
        assert_eq!(
            row["result"]["verdict"],
            if detected { "violation" } else { verdict }
        );
        assert_eq!(
            row["result"]["judgement"],
            if detected { "unmet" } else { "met" }
        );
    }
}

#[test]
fn orders_can_wait_even_though_ordinary_verdicts_do_not_measure_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("shop.model");
    let manifest = dir.path().join("quality.json");
    fs::write(&manifest, MANIFEST).unwrap();

    // Counts come from the independent finite graph. Bindings and seed states
    // answer different questions, even when the seed total equals graph size.
    let cases = [
        (PRINT_SHOP.to_owned(), ["2", "0", "0", "72"], ["72", "148"]),
        (
            replace_one(
                PRINT_SHOP,
                PROGRESS,
                "(j == Poster and j in orders()) implies eventually(j in printed)",
            ),
            ["1", "0", "1", "34"],
            ["72", "148"],
        ),
        (
            replace_one(
                PRINT_SHOP,
                PROGRESS,
                "(j in orders() and (j == Poster or j in printed)) implies eventually(j in printed)",
            ),
            ["1", "1", "0", "34"],
            ["72", "148"],
        ),
        (
            replace_one(
                PRINT_SHOP,
                "action orderMap() when lastPage == One",
                "action orderMap() when lastPage == One and not inspectLedger",
            ),
            ["1", "0", "1", "10"],
            ["20", "30"],
        ),
        (
            replace_one(PRINT_SHOP, PROGRESS, DUPLICATED),
            ["2", "0", "0", "68"],
            ["72", "148"],
        ),
    ];
    for (source, [pending, immediate, absent, seeds], [states, edges]) in cases {
        let document = prepare(&source).unwrap();
        fs::write(&model, &source).unwrap();
        let batch: Value =
            serde_json::from_slice(&run("check", &model, &["--all", "--json-v1"], 0)).unwrap();
        assert_eq!(batch["source_sha256"], document.source_sha256());
        checked_rows(&batch, false);

        let report: Value =
            serde_json::from_slice(&run("quality", &model, &[manifest.to_str().unwrap()], 0))
                .unwrap();
        assert_eq!(report["schema"], "model-workbench/quality/v1");
        assert_eq!(report["source_sha256"], document.source_sha256());
        assert_eq!(report["status"], "complete");
        let rows = report["probes"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row["id"], "orders");
        assert_eq!(row["scenario"], SCENARIO);
        assert_eq!(row["property"], PROPERTY);
        assert_eq!(row["status"], "complete");
        assert!(row["diagnostic"].is_null());
        let evidence = &row["evidence"];
        assert_eq!(evidence["selection"]["model"], "PrintShop");
        assert_eq!(evidence["selection"]["scenario"], SCENARIO);
        assert_eq!(evidence["selection"]["property"], PROPERTY);
        assert_eq!(evidence["finding"], "trigger_present");
        assert_eq!(evidence["result"]["verdict"], "holds");
        assert_eq!(evidence["result"]["states"], states);
        assert_eq!(evidence["result"]["named_edges"], edges);
        assert_eq!(
            evidence["trigger_coverage"],
            json!({
                "status": "observed", "exhaustive": true,
                "admissible_instances": "1", "initialized_instances": "1",
                "responses": [{
                    "pending": pending, "immediate": immediate, "no_trigger": absent,
                    "pending_seeds": seeds,
                }],
            })
        );
    }
}

#[test]
fn an_inspection_fault_exposes_a_formula_that_checks_poster_twice() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("shop.model");
    let trace = dir.path().join("map.trace.json");
    let broken = replace_one(
        PRINT_SHOP,
        INSPECT,
        &format!("{INSPECT} and Poster in unread()"),
    );
    fs::write(&model, &broken).unwrap();
    let batch: Value =
        serde_json::from_slice(&run("check", &model, &["--all", "--json-v1"], 1)).unwrap();
    checked_rows(&batch, true);
    let trace_path = trace.to_str().unwrap();
    let result: Value = serde_json::from_slice(&run(
        "check",
        &model,
        &[
            "--scenario",
            SCENARIO,
            "--property",
            PROPERTY,
            "--json-v1",
            "--trace",
            trace_path,
        ],
        1,
    ))
    .unwrap();
    assert_eq!(result["result"]["verdict"], "violation");
    let artifact: Value = serde_json::from_slice(&fs::read(&trace).unwrap()).unwrap();
    assert_eq!(artifact["payload"]["scenario"], SCENARIO);
    assert_eq!(artifact["payload"]["property"], PROPERTY);
    assert_eq!(
        artifact["payload"]["lasso"]["grounding"],
        json!([{
            "name": "j", "value": {"kind": "atom", "value": {"sort": "Job", "name": "Map"}}
        }])
    );
    run("replay", &model, &[trace_path], 0);

    fs::write(&model, replace_one(&broken, PROGRESS, DUPLICATED)).unwrap();
    let batch: Value =
        serde_json::from_slice(&run("check", &model, &["--all", "--json-v1"], 0)).unwrap();
    checked_rows(&batch, false);
}

#[test]
fn fair_lock_coverage_detects_excluding_bob_without_changing_the_verdicts() {
    const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
    const TRIGGER: &str = "(phase[c] == Waiting) implies";
    let alice_only = replace_one(
        FAIR_LOCK,
        TRIGGER,
        "(c == alice and phase[c] == Waiting) implies",
    );
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("lock.model");
    let manifest = dir.path().join("quality.json");
    fs::write(
        &manifest,
        serde_json::to_vec(&json!({
            "schema": "model-workbench/quality-probes/v1",
            "probes": [{
                "id": "waiters", "scenario": "Strong", "property": "NoStarvation",
                "probe": {"kind": "trigger"},
            }],
        }))
        .unwrap(),
    )
    .unwrap();
    for (source, pending, absent, seeds) in
        [(FAIR_LOCK, "2", "0", "6"), (&alice_only, "1", "1", "3")]
    {
        fs::write(&model, source).unwrap();
        let document = prepare(source).unwrap();
        let batch: Value =
            serde_json::from_slice(&run("check", &model, &["--all", "--json-v1"], 1)).unwrap();
        let verdicts: Vec<_> = batch["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["query"]["property"] == "NoStarvation")
            .map(|row| {
                (
                    row["query"]["scenario"].as_str().unwrap(),
                    row["result"]["verdict"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(verdicts, [("Weak", "violation"), ("Strong", "holds")]);

        let report: Value =
            serde_json::from_slice(&run("quality", &model, &[manifest.to_str().unwrap()], 0))
                .unwrap();
        assert_eq!(report["source_sha256"], document.source_sha256());
        assert_eq!(report["status"], "complete");
        let rows = report["probes"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "waiters");
        assert_eq!(rows[0]["status"], "complete");
        let evidence = &rows[0]["evidence"];
        assert_eq!(evidence["selection"]["scenario"], "Strong");
        assert_eq!(evidence["selection"]["property"], "NoStarvation");
        assert_eq!(evidence["finding"], "trigger_present");
        assert_eq!(evidence["result"]["verdict"], "holds");
        assert_eq!(evidence["result"]["states"], "8");
        assert_eq!(evidence["result"]["named_edges"], "14");
        assert_eq!(
            evidence["trigger_coverage"],
            json!({
                "status": "observed", "exhaustive": true,
                "admissible_instances": "1", "initialized_instances": "1",
                "responses": [{
                    "pending": pending, "immediate": "0", "no_trigger": absent,
                    "pending_seeds": seeds,
                }],
            })
        );
    }
}

#[test]
fn fair_lock_coverage_can_pass_while_a_bob_fault_survives() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("coverage-controls.model");
    let manifest = dir.path().join("quality.json");
    fs::write(
        &model,
        include_str!("../../../examples/fair-lock/coverage-controls.model"),
    )
    .unwrap();
    let expectations = [
        ("Strong", "NoStarvation", "met", "2", "6"),
        ("Strong", "AliceOnly", "unmet", "1", "3"),
        ("Strong", "AliceTwice", "met", "2", "6"),
        ("BobBlocked", "AliceTwice", "met", "2", "4"),
    ];
    fs::write(
        &manifest,
        include_str!("../../../examples/fair-lock/coverage-probes.json"),
    )
    .unwrap();
    run("check", &model, &["--all"], 0);
    let output = run("quality", &model, &[manifest.to_str().unwrap()], 1);
    let report: Value = serde_json::from_slice(&output).unwrap();
    let rows = report["probes"].as_array().unwrap();
    assert_eq!(rows.len(), expectations.len());
    for (row, (scenario, property, judgement, pending, seeds)) in rows.iter().zip(expectations) {
        assert_eq!(row["id"], format!("{scenario}-{property}"));
        assert_eq!(row["status"], "complete");
        assert_eq!(row["judgement"], judgement);
        let evidence = &row["evidence"];
        assert_eq!(evidence["selection"]["scenario"], scenario);
        assert_eq!(evidence["selection"]["property"], property);
        assert_eq!(evidence["result"]["verdict"], "holds");
        let (states, edges) = if scenario == "Strong" {
            ("8", "14")
        } else {
            ("6", "9")
        };
        assert_eq!(evidence["result"]["states"], states);
        assert_eq!(evidence["result"]["named_edges"], edges);
        let coverage = &evidence["trigger_coverage"];
        assert_eq!(coverage["exhaustive"], true);
        assert_eq!(coverage["responses"][0]["pending"], pending);
        assert_eq!(coverage["responses"][0]["pending_seeds"], seeds);
    }
}
