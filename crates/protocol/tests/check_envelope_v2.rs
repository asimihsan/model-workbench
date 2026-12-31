use std::io::{self, Write};

use model_workbench_protocol::check::v2::{BatchWriter, Check, Envelope, Report, Verdict};
use proptest::prelude::*;
use serde_json::{Value, json};

fn controls() -> Value {
    json!({"solver": "exhaustive", "work_limit": "50", "generation": "auto",
        "execution": "auto", "symmetry": null})
}

fn result() -> Value {
    json!({
        "source_sha256": "b".repeat(64),
        "selection": {"model": "Policy", "scenario": "S", "property": "Safe", "scope": {}, "bindings": []},
        "solver": {"requested": "exhaustive", "selected": "exhaustive", "reason": "explicit"},
        "verdict": "holds",
        "expectation": "holds",
        "judgement": "met",
        "instance": null,
        "work_limit": "50",
        "evidence": {
            "kind": "exhaustive", "generation": "generic", "coverage": "labeled",
            "execution": {"mode": "auto", "direct_initialization": false, "direct_actions": 0},
            "stats": {"work": "1", "structural_work": "1", "transition_work": "0", "candidates_started": "1",
                "admissible_instances": "1", "states": "0", "named_edges": "0"},
            "witness": null, "lasso": null
        }
    })
}

fn single() -> Value {
    let mut request = controls();
    request["scenario"] = json!("S");
    request["property"] = json!("Safe");
    json!({
        "schema": "model-workbench/check/v2",
        "engine": {"version": "0.1.0", "revision": null},
        "source_sha256": "b".repeat(64),
        "request": request,
        "status": "checked",
        "result": result(),
        "trace": {"status": "unavailable"}
    })
}

fn batch() -> Value {
    let mut request = controls();
    request["work_limit_scope"] = json!("per_query");
    json!({
        "schema": "model-workbench/check-all/v2",
        "engine": {"version": "0.1.0", "revision": null},
        "source_sha256": "b".repeat(64),
        "model": "Policy",
        "request": request,
        "diagnostic": null,
        "rows": [
            {"query": {"scenario": "S", "property": "Safe", "kind": "invariant", "expectation": "holds"},
             "status": "checked", "result": result()},
            {"query": {"scenario": "S", "property": "Live", "kind": "temporal"},
             "status": "error", "diagnostic": {"kind": "cutoff", "message": "scope limit", "span": null}}
        ],
        "totals": {"queries": "2", "completed": "1", "passed": "1", "failed": "0", "cutoffs": "1",
            "diagnostics": "1", "no_admissible_configuration": "0"}
    })
}

#[test]
fn external_reader_consumes_the_complete_reports() {
    let input = single();
    let report = Report::decode(&serde_json::to_vec(&input).unwrap()).unwrap();
    assert!(matches!(&report.check, Check::Checked { result } if result.verdict == Verdict::Holds));
    assert_eq!(serde_json::to_value(report).unwrap(), input);

    let input = batch();
    let report = Envelope::decode(&serde_json::to_vec(&input).unwrap()).unwrap();
    assert_eq!(report.rows.len(), 2);
    assert_eq!(report.totals.cutoffs.0, 1);
    assert_eq!(serde_json::to_value(report).unwrap(), input);
}

#[test]
fn rejects_detached_receipts_and_mixed_report_status() {
    for (field, replacement) in [
        (
            "diagnostic",
            json!({"kind": "input", "message": "missing", "span": null}),
        ),
        (
            "trace",
            json!({"status": "saved", "sha256": "a".repeat(64)}),
        ),
        (
            "proof",
            json!({"status": "saved", "phase": "target", "sha256": "a".repeat(64)}),
        ),
        ("source_sha256", json!("c".repeat(64))),
    ] {
        let mut input = single();
        input[field] = replacement;
        assert!(
            Report::decode(&serde_json::to_vec(&input).unwrap()).is_err(),
            "{field}"
        );
    }

    let duplicate = serde_json::to_string(&single()).unwrap().replacen(
        r#""version":"0.1.0""#,
        r#""version":"0.1.0","version":"0.1.0""#,
        1,
    );
    assert!(Report::decode(duplicate.as_bytes()).is_err());
}

#[test]
fn rejects_rows_with_wrong_query_work_allowance_or_totals() {
    for (path, replacement) in [
        ("/rows/0/query/expectation", json!("violation")),
        ("/rows/0/query/kind", json!("reachable")),
        ("/rows/0/result/selection/property", json!("Different")),
        ("/rows/0/result/work_limit", json!("51")),
        ("/totals/completed", json!("2")),
        ("/totals/cutoffs", json!("0")),
    ] {
        let mut input = batch();
        *input.pointer_mut(path).unwrap() = replacement;
        assert!(
            Envelope::decode(&serde_json::to_vec(&input).unwrap()).is_err(),
            "{path}"
        );
    }

    let mut input = batch();
    input["request"]["save_traces"] = json!(true);
    assert!(Envelope::decode(&serde_json::to_vec(&input).unwrap()).is_err());
}

fn pinned_report() -> Value {
    let mut input = single();
    input["result"]["solver"]["reason"] = json!("pinned_configuration");
    input["result"]["evidence"]["generation"] = json!("pinned");
    input["result"]["expectation"] = Value::Null;
    input["result"]["judgement"] = Value::Null;
    let fixed = json!({"name": "published", "value": {"kind": "bool", "value": true}});
    input["result"]["selection"]["bindings"] = json!([fixed.clone()]);
    input["request"]["pinned"] = json!({"instance": {"scope": {}, "bindings": [fixed]}});
    input
}

#[test]
fn completed_pinned_report_preserves_fixed_source_bindings() {
    let mut input = pinned_report();
    Report::decode(&serde_json::to_vec(&input).unwrap()).unwrap();

    input["request"]["pinned"]["instance"]["bindings"][0]["value"]["value"] = json!(false);
    assert!(Report::decode(&serde_json::to_vec(&input).unwrap()).is_err());
}

#[test]
fn a_temporal_lasso_cannot_be_relabelled_as_an_invariant_witness() {
    let mut input = batch();
    let row = &mut input["rows"][0];
    row["query"]["kind"] = json!("temporal");
    row["result"]["verdict"] = json!("violation");
    row["result"]["judgement"] = json!("unmet");
    row["result"]["evidence"]["witness"] = json!({"initial": [], "steps": [{"action": "@stutter", "arguments": [], "destination": []}]});
    row["result"]["evidence"]["lasso"] = json!({"grounding": [], "trigger": 0, "loop_start": 0});
    input["totals"]["passed"] = json!("0");
    input["totals"]["failed"] = json!("1");
    Envelope::decode(&serde_json::to_vec(&input).unwrap()).unwrap();

    input["rows"][0]["query"]["kind"] = json!("invariant");
    assert!(Envelope::decode(&serde_json::to_vec(&input).unwrap()).is_err());
}

fn streamed(envelope: &Envelope<'_>) -> Vec<u8> {
    let mut stream = BatchWriter::begin(Vec::new(), &envelope.header).unwrap();
    for row in &envelope.rows {
        stream.write_row(row).unwrap();
    }
    stream.finish(&envelope.totals).unwrap()
}

fn projection_case(root: &str, bytes: &[u8], expected: bool, generated: bool) {
    let text = std::str::from_utf8(bytes).unwrap();
    println!(
        "SCHEMA_CASE {}",
        json!({"root": root, "text": text, "expected": expected, "generated": generated})
    );
}

fn generated_batch(outcomes: &[u8], save_traces: bool, suffix: &str) -> Value {
    let mut header = batch();
    let example = header["rows"][0].clone();
    let diagnostic = header["rows"][1]["diagnostic"].clone();
    let mut rows = Vec::with_capacity(outcomes.len());
    let mut passed = 0usize;
    let mut cutoffs = 0usize;
    let mut diagnostics = 0usize;
    for (index, disposition) in outcomes.iter().enumerate() {
        let mut row = example.clone();
        let property = format!("question {index} {suffix}");
        row["query"]["property"] = json!(property);
        row["result"]["selection"]["property"] = json!(property);
        match disposition {
            0 => passed += 1,
            1 => {
                row["result"]["verdict"] = json!("cutoff");
                row["result"]["judgement"] = json!("unresolved");
                cutoffs += 1;
            }
            _ => {
                row.as_object_mut().unwrap().remove("result");
                row["status"] = json!("error");
                row["diagnostic"] = diagnostic.clone();
                if *disposition == 2 {
                    row["diagnostic"]["kind"] = json!("evaluation");
                } else {
                    cutoffs += 1;
                }
                diagnostics += 1;
            }
        }
        if save_traces {
            row["trace"] = json!({"status": "unavailable"});
        }
        rows.push(row);
    }
    if save_traces {
        header["request"]["save_traces"] = json!(true);
    }
    header["rows"] = json!(rows);
    header["totals"] = json!({
        "queries": outcomes.len().to_string(),
        "completed": passed.to_string(), "passed": passed.to_string(), "failed": "0",
        "cutoffs": cutoffs.to_string(), "diagnostics": diagnostics.to_string(),
        "no_admissible_configuration": "0"
    });
    header
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn streaming_matches_a_materialized_envelope(
        outcomes in prop::collection::vec(0u8..4, 0..24),
        save_traces in any::<bool>(),
        label in prop::collection::vec(any::<char>(), 0..24),
    ) {
        let label: String = label.into_iter().collect();
        let input = generated_batch(&outcomes, save_traces, &label);
        let envelope = Envelope::decode(&serde_json::to_vec(&input).unwrap()).unwrap();
        let bytes = streamed(&envelope);
        prop_assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), input);
        prop_assert_eq!(&bytes, &serde_json::to_vec(&envelope).unwrap());
        projection_case("check-all-v2", &bytes, true, true);
    }

    #[test]
    fn selected_batch_rejects_changed_row_identity_with_unchanged_totals(
        outcome in 0u8..4,
        save_traces in any::<bool>(),
        replace in any::<bool>(),
    ) {
        let mut input = generated_batch(&[outcome, outcome], save_traces, "");
        let mut inventory = input["rows"].as_array().unwrap().iter()
            .map(|row| row["query"].clone()).collect::<Vec<_>>();
        let scenario = inventory[0]["scenario"].clone();
        inventory.push(json!({
            "scenario": "Unselected",
            "property": "Other",
            "kind": "invariant",
        }));
        input["schema"] = json!("model-workbench/check-selection/v1");
        input["request"]["selection"] = json!({
            "filters": {"scenarios": [scenario], "properties": []},
            "declared": inventory,
            "missing_combinations": "0",
        });
        let envelope = Envelope::decode(&serde_json::to_vec(&input).unwrap()).unwrap();
        prop_assert_eq!(serde_json::from_slice::<Value>(&streamed(&envelope)).unwrap(), input.clone());

        let rows = input["rows"].as_array_mut().unwrap();
        if replace {
            rows[1] = rows[0].clone();
        } else {
            rows.swap(0, 1);
        }
        prop_assert!(Envelope::decode(&serde_json::to_vec(&input).unwrap()).is_err());
    }
}

#[path = "check_envelope_v2/projection.rs"]
mod projection;

#[test]
fn streaming_keeps_empty_and_unstarted_reports_distinct() {
    let empty = generated_batch(&[], false, "");
    let mut unstarted = empty.clone();
    unstarted["model"] = Value::Null;
    unstarted["source_sha256"] = Value::Null;
    unstarted["diagnostic"] = json!({
        "kind": "input", "message": "source could not be read", "span": null
    });
    unstarted["totals"]["queries"] = Value::Null;

    for input in [empty, unstarted] {
        let envelope = Envelope::decode(&serde_json::to_vec(&input).unwrap()).unwrap();
        let bytes = streamed(&envelope);
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), input);
        assert_eq!(bytes, serde_json::to_vec(&envelope).unwrap());
    }
}

#[test]
fn a_partial_row_write_cannot_be_retried_or_finished() {
    struct FailsOnce(Option<usize>);
    impl Write for FailsOnce {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let Some(remaining) = self.0 else {
                return Ok(bytes.len());
            };
            if remaining == 0 {
                self.0 = None;
                return Err(io::Error::other("injected write failure"));
            }
            let used = remaining.min(bytes.len());
            self.0 = Some(remaining - used);
            Ok(used)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let input = batch();
    let envelope = Envelope::decode(&serde_json::to_vec(&input).unwrap()).unwrap();
    let bytes_before_rows = BatchWriter::begin(Vec::new(), &envelope.header)
        .unwrap()
        .finish(&envelope.totals)
        .unwrap()
        .len();
    let mut writer =
        BatchWriter::begin(FailsOnce(Some(bytes_before_rows)), &envelope.header).unwrap();
    assert!(writer.write_row(&envelope.rows[0]).is_err());
    assert!(writer.write_row(&envelope.rows[1]).is_err());
    assert!(writer.finish(&envelope.totals).is_err());
}

#[test]
fn a_flush_failure_cannot_be_retried_or_finished() {
    struct FailsOnce(bool);
    impl Write for FailsOnce {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            if std::mem::take(&mut self.0) {
                Err(io::Error::other("injected flush failure"))
            } else {
                Ok(())
            }
        }
    }

    let input = batch();
    let envelope = Envelope::decode(&serde_json::to_vec(&input).unwrap()).unwrap();
    let mut writer = BatchWriter::begin(FailsOnce(true), &envelope.header).unwrap();
    writer.write_row(&envelope.rows[0]).unwrap();
    assert!(writer.flush().is_err());
    assert!(writer.flush().is_err());
    assert!(writer.write_row(&envelope.rows[1]).is_err());
    assert!(writer.finish(&envelope.totals).is_err());
}
