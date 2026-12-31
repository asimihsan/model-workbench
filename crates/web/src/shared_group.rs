//! Adapt a bounded safety group to the existing per-query presentation checks.
use crate::state::{Inputs, Query};
use model_workbench_protocol::check::v2::{
    Check, STUDY_BATCH_MAX_ROWS, SolverMode, StudyBatchReport, StudyBatchTrace,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) fn prefix(queries: &[Query], position: usize, inputs: &Inputs) -> usize {
    if !matches!(
        inputs.solver,
        Some(SolverMode::Auto | SolverMode::Exhaustive)
    ) {
        return 1;
    }
    let first = &queries[position];
    // A name filter would also select a duplicate outside this chunk.
    let unique = |q: &Query| {
        queries
            .iter()
            .filter(|other| other.scenario == q.scenario && other.property == q.property)
            .count()
            == 1
    };
    let count = queries[position..]
        .iter()
        .take(STUDY_BATCH_MAX_ROWS)
        .take_while(|q| {
            first.scenario == q.scenario
                && matches!(q.kind.as_str(), "invariant" | "transition_invariant")
                && unique(q)
        })
        .count();
    count.max(1)
}

pub(crate) fn request(queries: &[Query], inputs: &Inputs) -> Value {
    json!({"operation":"study_safety_batch","source":inputs.source,"solver":inputs.solver,
        "work_limit":inputs.work_limit,"share_safety":true,
        "filters":{"scenarios":[queries[0].scenario],"properties":queries.iter().map(|q|&q.property).collect::<Vec<_>>()}})
}

pub(crate) fn replies(response: &Value, queries: &[Query], inputs: &Inputs) -> Option<Vec<Value>> {
    if response["ok"] != true || response.as_object()?.len() != 2 {
        return None;
    }
    let report: StudyBatchReport = StudyBatchReport::deserialize(&response["report"]).ok()?;
    // Serde also accepts positional structs and may ignore extra fields.
    // Do not let decoding repair malformed evidence before per-row review.
    if serde_json::to_value(&report).ok()? != response["report"]
        || report.rows.len() != queries.len()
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
            match (row.check, row.trace) {
                (Check::Error { diagnostic }, None) => Some(json!({"ok":false,"error":diagnostic})),
                (Check::Checked { result }, trace) => {
                    let trace = match trace {
                        None => None,
                        Some(StudyBatchTrace::Encoded { artifact }) => Some(artifact),
                        Some(StudyBatchTrace::Error { diagnostic }) => {
                            return Some(json!({"ok":false,"error":diagnostic}));
                        }
                    };
                    Some(
                        json!({"ok":true,"report":{"kind":"group_summary","result":result,
                    "trace":trace}}),
                    )
                }
                _ => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let wire = request(&qs[..2], &inputs);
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
        let replies_ok = replies(&valid, &qs, &inputs).unwrap();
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
            replies(&invalid, &qs, &inputs).is_none(),
            "positional solver"
        );
        let diagnostic = json!({"kind":"cutoff","message":"trace too large","span":null});
        invalid = valid.clone();
        invalid["report"]["rows"][0]["check"]["diagnostic"] = diagnostic.clone();
        assert!(
            replies(&invalid, &qs, &inputs).is_none(),
            "unexpected diagnostic"
        );
        valid["report"]["rows"][0]["trace"] = json!({"status":"error","diagnostic":diagnostic});
        let rows = replies(&valid, &qs, &inputs).unwrap();
        assert_eq!(rows[0]["ok"], false);
        assert_eq!(rows[1]["ok"], true);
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
        let result = replies(&valid, &qs, &inputs).unwrap();
        assert!(result.iter().all(|r| r["ok"] == false));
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
            assert!(replies(&invalid, &qs, &inputs).is_none(), "{key}");
        }
    }
}
