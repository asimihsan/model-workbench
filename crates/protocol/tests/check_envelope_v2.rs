use model_workbench_protocol::check::v2::{Check, Envelope, Report, Verdict};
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

#[test]
fn completed_pinned_report_preserves_fixed_source_bindings() {
    let mut input = single();
    input["result"]["solver"]["reason"] = json!("pinned_configuration");
    input["result"]["evidence"]["generation"] = json!("pinned");
    input["result"]["expectation"] = Value::Null;
    input["result"]["judgement"] = Value::Null;
    let fixed = json!({"name": "published", "value": {"kind": "bool", "value": true}});
    input["result"]["selection"]["bindings"] = json!([fixed.clone()]);
    input["request"]["pinned"] = json!({"instance": {"scope": {}, "bindings": [fixed]}});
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
