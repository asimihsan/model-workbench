//! Measure independent safety searches after one document preparation.
use model_workbench::{
    CheckOptions, Diagnostic, Document, Outcome, QueryDescription, QueryKind, check_with_options,
    describe, encode_trace, prepare,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, time::Instant};

pub fn run(mut args: impl Iterator<Item = String>) -> Result<Value, String> {
    let model = args.next().ok_or("missing model source path")?;
    let scenario = args.next().ok_or("missing scenario")?;
    let limit = args
        .next()
        .ok_or("missing per-query work limit")?
        .parse()
        .map_err(|_| "invalid per-query work limit")?;
    let names: Vec<_> = args.collect();
    let source = fs::read_to_string(model).map_err(|error| error.to_string())?;
    measure(&source, &scenario, &names, limit)
}

pub(super) fn selected(
    document: &Document,
    scenario: &str,
    properties: &[String],
) -> Result<Vec<QueryDescription>, String> {
    let names: BTreeSet<_> = properties.iter().map(String::as_str).collect();
    if !(1..=3).contains(&properties.len()) || names.len() != properties.len() {
        return Err("select one to three distinct property names".into());
    }
    let queries: Vec<_> = describe(document)
        .map_err(|error| error.to_string())?
        .queries
        .into_iter()
        .filter(|query| query.scenario == scenario && names.contains(query.property.as_str()))
        .collect();
    if queries.len() != properties.len()
        || queries.iter().any(|query| {
            !matches!(
                query.kind,
                QueryKind::Invariant | QueryKind::TransitionInvariant
            )
        })
    {
        return Err(
            "each property must be a declared safety check in the selected scenario".into(),
        );
    }
    Ok(queries)
}

fn measure(
    source: &str,
    scenario: &str,
    properties: &[String],
    limit: u64,
) -> Result<Value, String> {
    let start = Instant::now();
    let (document, preparation) = crate::phases::collect(|| prepare(source));
    let document = document.map_err(|error| error.to_string())?;
    let queries = selected(&document, scenario, properties)?;
    let setup_ns = start.elapsed().as_nanos().to_string();
    let options = CheckOptions {
        work_limit: Some(limit),
        ..CheckOptions::default()
    };
    let mut rows = Vec::with_capacity(queries.len());
    for query in queries {
        let start = Instant::now();
        let (checked, phases) = crate::phases::collect(|| {
            check_with_options(&document, &query.scenario, &query.property, &options)
        });
        let check_ns = start.elapsed().as_nanos().to_string();
        let result = match checked {
            Ok(report) => {
                let stats = report.stats;
                let trace = if report.witness.is_some() {
                    match encode_trace(&report) {
                        Ok(bytes) => json!({"sha256": crate::identity::digest(&bytes)}),
                        Err(error) => json!({"diagnostic": diagnostic(error)}),
                    }
                } else {
                    Value::Null
                };
                json!({
                    "outcome": match report.outcome {
                        Outcome::Holds => "holds",
                        Outcome::Violation => "violation",
                        Outcome::Cutoff => "cutoff",
                        _ => return Err("unexpected outcome for a safety check".into()),
                    },
                    "work": stats.work.to_string(),
                    "structural_work": stats.structural_work.to_string(),
                    "transition_work": stats.transition_work.to_string(),
                    "states": stats.states.to_string(),
                    "named_edges": stats.named_edges.to_string(),
                    "candidates_started": stats.candidates_started.to_string(),
                    "admissible_instances": stats.admissible_instances.to_string(),
                    "trace": trace,
                })
            }
            Err(error) => json!({"diagnostic": diagnostic(error)}),
        };
        rows.push(
            json!({"query": query, "result": result, "check_ns": check_ns, "phases": phases}),
        );
    }
    Ok(json!({
        "schema": "model-workbench-lab/independent-safety-batch/v1",
        "build_revision": env!("WORKBENCH_BUILD_REVISION"),
        "source_sha256": document.source_sha256(),
        "work_limit": limit.to_string(),
        "phase_events": cfg!(feature = "phase-events"),
        "preparation": preparation,
        "setup_ns": setup_ns,
        "rows": rows,
    }))
}

pub(super) fn diagnostic(error: Diagnostic) -> Value {
    json!({"kind": error.kind, "message": error.message, "span": error.span})
}

pub const USAGE: &str = "batch-baseline MODEL SCENARIO WORK_LIMIT PROPERTY [PROPERTY [PROPERTY]]";

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r"
model Batch {
    var ready: Bool
    init { not ready }
    action set() when true { ready := true }
    invariant AlwaysEmpty = not ready
    action invariant SetWorks = ready'
    invariant Impossible = false
    scenario S {}
    check AlwaysEmpty in S expect violation
    check SetWorks in S expect holds
    check Impossible in S expect violation
}
";

    #[test]
    fn a_shared_document_preserves_isolated_results_and_source_order() {
        let limit = model_workbench::DEFAULT_WORK_LIMIT;
        let properties = ["SetWorks".to_owned(), "AlwaysEmpty".to_owned()];
        let both = measure(SOURCE, "S", &properties, limit).unwrap();
        let isolated = measure(SOURCE, "S", &properties[1..], limit).unwrap();
        assert_eq!(both["rows"][0]["query"]["property"], "AlwaysEmpty");
        assert_eq!(both["rows"][0]["result"], isolated["rows"][0]["result"]);
        assert_eq!(both["rows"][0]["result"]["outcome"], "violation");
        assert!(both["rows"][0]["result"]["trace"]["sha256"].is_string());
        assert_eq!(both["rows"][1]["result"]["outcome"], "holds");

        let stopped = measure(SOURCE, "S", &properties, 0).unwrap();
        assert_eq!(stopped["rows"][0]["result"]["outcome"], "cutoff");
        assert_eq!(stopped["rows"][1]["result"]["outcome"], "cutoff");
        let late_then_early = ["SetWorks".to_owned(), "Impossible".to_owned()];
        let complete = measure(SOURCE, "S", &late_then_early, limit).unwrap();
        let early_work = complete["rows"][1]["result"]["work"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let bounded = measure(SOURCE, "S", &late_then_early, early_work).unwrap();
        assert_eq!(bounded["rows"][0]["result"]["outcome"], "cutoff");
        assert_eq!(bounded["rows"][1]["result"], complete["rows"][1]["result"]);
        assert!(measure(SOURCE, "S", &properties[..0], limit).is_err());
        assert!(measure(SOURCE, "S", &["Missing".to_owned()], limit).is_err());
    }
}
