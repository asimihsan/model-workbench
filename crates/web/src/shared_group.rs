//! Adapt a bounded safety group to the existing per-query presentation checks.
use crate::state::{Inputs, Query};
use model_workbench_protocol::check::v2::{
    BatchFilters, SafetyGroupQuery, SolverMode, StudyBatchArguments, StudyBatchReport,
    StudyBatchRequest, StudyRowOutcome, safety_group_prefix,
};
use model_workbench_protocol::{WorkUnits, strict_json::Strict, wire::WireReply};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) fn prefix(queries: &[Query], position: usize, inputs: &Inputs) -> usize {
    if !matches!(
        inputs.solver,
        Some(SolverMode::Auto | SolverMode::Exhaustive)
    ) {
        return 1;
    }
    safety_group_prefix(queries, position, |query| SafetyGroupQuery {
        scenario: &query.scenario,
        property: &query.property,
        kind: &query.kind,
    })
    .max(1)
}

pub(crate) fn request(queries: &[Query], inputs: &Inputs) -> Result<Value, &'static str> {
    let work = inputs
        .work_limit
        .parse::<u64>()
        .ok()
        .filter(|work| work.to_string() == inputs.work_limit)
        .ok_or("Set a canonical unsigned work limit for grouped checks.")?;
    let solver = inputs
        .solver
        .ok_or("Choose a verification engine for grouped checks.")?;
    let filters = BatchFilters {
        scenarios: vec![queries[0].scenario.clone()],
        properties: queries.iter().map(|query| query.property.clone()).collect(),
    };
    Ok(
        serde_json::to_value(StudyBatchRequest::StudySafetyBatch(StudyBatchArguments {
            source: inputs.source.clone(),
            filters,
            share_safety: true,
            include_instances: false,
            solver,
            work_limit: Some(WorkUnits(work)),
        }))
        .expect("study batch request is JSON"),
    )
}

pub(crate) fn parse_reply(raw: &str) -> serde_json::Result<Value> {
    serde_json::from_str(raw).map(|Strict(value)| value)
}

pub(crate) fn decode(response: &Value) -> Option<WireReply<StudyBatchReport<'_>>> {
    let reply = WireReply::deserialize(response).ok()?;
    // Disallow positional structs and any normalization before reviewing rows.
    (serde_json::to_value(&reply).ok()? == *response).then_some(reply)
}

pub(crate) fn replies(
    report: StudyBatchReport<'_>,
    queries: &[Query],
    inputs: &Inputs,
) -> Option<Vec<Value>> {
    if report.rows.len() != queries.len()
        || !report.share_safety_requested
        || report.shared_groups.0 > 1
        || report.work_limit_per_query.0.to_string() != inputs.work_limit
        || report.source_sha256 != crate::artifact_digest::sha256(inputs.source.as_bytes())
    {
        return None;
    }
    report
        .rows
        .into_iter()
        .zip(queries)
        .map(|(row, q)| {
            if row.query.scenario != q.scenario
                || row.query.property != q.property
                || row.query.expectation != q.expectation
                || json!(row.query.kind) != q.kind
            {
                return None;
            }
            match row.into_outcome()? {
                StudyRowOutcome::Diagnostic(diagnostic) => Some(json!({"ok":false,"error":diagnostic})),
                StudyRowOutcome::Checked {result, trace, ..} => Some(
                    json!({"ok":true,"report":{"kind":"group_summary","result":result,"trace":trace}}),
                ),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(response: &Value, queries: &[Query], inputs: &Inputs) -> Option<Vec<Value>> {
        let WireReply::Success { report, .. } = decode(response)? else {
            return None;
        };
        replies(report, queries, inputs)
    }

    fn queries(count: usize) -> Vec<Query> {
        (0..count)
            .map(|index| Query {
                scenario: "Safe".into(),
                property: format!("Q{index}"),
                kind: "invariant".into(),
                expectation: None,
            })
            .collect()
    }

    #[test]
    fn grouped_replies_reject_duplicate_keys_before_decoding() {
        assert!(parse_reply(r#"{"ok":false,"ok":true,"report":{}}"#).is_err());
        assert!(parse_reply(r#"{"ok":true,"report":{"rows":[],"rows":[]}}"#).is_err());
        assert!(
            parse_reply(
                r#"{"ok":false,"error":{"kind":"cutoff","message":"finished","span":null}}"#
            )
            .is_ok()
        );
    }

    #[test]
    fn chunks_preserve_declared_order_and_never_select_a_duplicate() {
        let mut inputs = Inputs::default();
        for n in 1..=32 {
            let mut qs = queries(n);
            for pos in 0..n {
                assert_eq!(prefix(&qs, pos, &inputs), (n - pos).min(8));
            }
            if n > 1 {
                qs[n - 1] = qs[0].clone();
                assert_eq!(prefix(&qs, 0, &inputs), 1);
            }
        }
        let mut qs = queries(5);
        qs[1].kind = "transition_invariant".into();
        qs[2].kind = "structural_invariant".into();
        qs[4].scenario = "Other".into();
        assert_eq!(prefix(&qs, 0, &inputs), 2);
        assert_eq!(prefix(&qs, 2, &inputs), 1);
        assert_eq!(prefix(&qs, 3, &inputs), 1);
        let wire = request(&qs[..2], &inputs).unwrap();
        assert_eq!(wire["filters"]["properties"], json!(["Q0", "Q1"]));
        assert_eq!(wire["solver"], "auto");
        inputs.solver = Some(SolverMode::Owned);
        assert_eq!(prefix(&qs, 0, &inputs), 1);
    }

    #[test]
    fn reject_normalization_before_verdict_validation() {
        let inputs = Inputs::default();
        let digest = crate::artifact_digest::sha256(b"");
        let qs = queries(2);
        let rows=qs.iter().map(|q|json!({
            "query":{"scenario":"Safe","property":q.property,"kind":"invariant"},
            "trace":null,
            "check":{"status":"checked","result":{
                "source_sha256":digest,"selection":{"model":"Example","scenario":"Safe","property":q.property,"scope":{},"bindings":[]},
                "solver":{"requested":"auto","selected":"exhaustive","reason":"behavioral_query"},
                "verdict":"holds","expectation":null,"judgement":null,"instance":null,"work_limit":"5000000",
                "evidence":{"kind":"exhaustive","coverage":"labeled","generation":"generic","witness":null,"lasso":null,
                    "execution":{"direct_actions":0,"direct_initialization":true,"mode":"auto"},
                    "stats":{"admissible_instances":"1","candidates_started":"1","named_edges":"0","states":"1","structural_work":"1","transition_work":"1","work":"2"}}
            }}
        })).collect::<Vec<_>>();
        let mut valid = json!({"ok":true,"report":{"kind":"study_safety_batch_v1","rows":rows,
            "source_sha256":digest,"work_limit_per_query":"5000000","share_safety_requested":true,"shared_groups":"1"}});
        let replies_ok = project(&valid, &qs, &inputs).unwrap();
        let selected = Inputs {
            scenario: "Safe".into(),
            property: "Q0".into(),
            ..inputs.clone()
        };
        assert!(
            crate::verified_report::summary(&replies_ok[0]["report"], &selected, None).is_some()
        );
        assert!(crate::verified_report::read(&replies_ok[0]["report"], &selected, None).is_none());
        let mut invalid = valid.clone();
        invalid["report"]["rows"][0]["check"]["result"]["solver"] =
            json!(["auto", "exhaustive", "behavioral_query"]);
        assert!(
            project(&invalid, &qs, &inputs).is_none(),
            "positional solver"
        );
        let diagnostic = json!({"kind":"cutoff","message":"trace too large","span":null});
        invalid = valid.clone();
        invalid["report"]["rows"][0]["check"]["diagnostic"] = diagnostic.clone();
        assert!(
            project(&invalid, &qs, &inputs).is_none(),
            "unexpected diagnostic"
        );
        let row = &mut valid["report"]["rows"][0];
        row["trace"] = json!({"status":"error","diagnostic":diagnostic});
        assert!(decode(&valid).is_some());
        assert!(
            project(&valid, &qs, &inputs).is_none(),
            "trace failure without a witness"
        );

        let row = &mut valid["report"]["rows"][0];
        row["check"]["result"]["verdict"] = json!("violation");
        row["check"]["result"]["evidence"]["witness"] = json!({"initial": [], "steps": []});
        let rows = project(&valid, &qs, &inputs).unwrap();
        assert_eq!(rows[0]["ok"], false);
        assert_eq!(rows[1]["ok"], true);
        let raw_trace = " { \"trace\": true }\n";
        valid["report"]["rows"][0]["trace"] = json!({"status":"encoded","artifact":raw_trace});
        assert_eq!(
            project(&valid, &qs, &inputs).unwrap()[0]["report"]["trace"],
            raw_trace
        );
        valid["report"]["rows"][0]["instance_artifact"] = json!("configuration");
        assert!(decode(&valid).is_some());
        assert!(
            project(&valid, &qs, &inputs).is_none(),
            "configuration without an instance"
        );
    }

    #[test]
    fn reject_partial_stale_and_reordered_groups() {
        let qs = queries(2);
        let inputs = Inputs::default();
        let rows=qs.iter().map(|q|json!({
            "query":{"scenario":"Safe","property":q.property,"kind":"invariant"},
            "trace":null,
            "check":{"status":"error","diagnostic":{"kind":"evaluation","message":"undefined","span":null}}
        })).collect::<Vec<_>>();
        let valid = json!({"ok":true,"report":{"kind":"study_safety_batch_v1","rows":rows,
            "source_sha256":crate::artifact_digest::sha256(b""),"work_limit_per_query":"5000000",
            "share_safety_requested":true,"shared_groups":"0"}});
        let result = project(&valid, &qs, &inputs).unwrap();
        assert!(result.iter().all(|r| r["ok"] == false));
        for (field, value) in [
            ("instance_artifact", json!("artifact")),
            ("trace", json!({"status":"encoded","artifact":"trace"})),
            (
                "trace",
                json!({"status":"error","diagnostic":{
                    "kind":"cutoff","message":"trace too large","span":null
                }}),
            ),
        ] {
            let mut contradictory = valid.clone();
            contradictory["report"]["rows"][0][field] = value;
            assert!(decode(&contradictory).is_some(), "{field}");
            assert!(project(&contradictory, &qs, &inputs).is_none(), "{field}");
        }
        for (key, value) in [
            ("source_sha256", json!("stale")),
            ("work_limit_per_query", json!("2")),
            ("shared_groups", json!("2")),
            ("share_safety_requested", json!(false)),
            ("rows", json!([rows[0]])),
            ("rows", json!([rows[1], rows[0]])),
        ] {
            let mut invalid = valid.clone();
            invalid["report"][key] = value;
            assert!(project(&invalid, &qs, &inputs).is_none(), "{key}");
        }
    }
}
