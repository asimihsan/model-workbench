//! Equal preparation and compact reporting in both fixed-model study arms.
use model_workbench::{Outcome, prepare, study_fixed_safety};
use serde_json::{Value, json};
use std::{fs, time::Instant};

use crate::batch_baseline::{diagnostic, selected};

pub fn run(mut args: impl Iterator<Item = String>) -> Result<Value, String> {
    let mode = args.next().ok_or("missing fixed-model study mode")?;
    let share = match mode.as_str() {
        "isolated" => false,
        "shared" => true,
        #[cfg(feature = "behavioral-reduction-study")]
        "projected-isolated" => false,
        #[cfg(feature = "behavioral-reduction-study")]
        "projected-shared" => true,
        _ => return Err("unknown fixed-model study mode".into()),
    };
    let model = args.next().ok_or("missing model source path")?;
    let scenario = args.next().ok_or("missing scenario")?;
    let limit: u64 = args
        .next()
        .ok_or("missing per-query work limit")?
        .parse()
        .map_err(|_| "invalid per-query work limit")?;
    let properties: Vec<_> = args.collect();
    let source = fs::read_to_string(model).map_err(|error| error.to_string())?;

    let start = Instant::now();
    let (document, preparation) = crate::phases::collect(|| prepare(&source));
    let document = document.map_err(|error| error.to_string())?;
    let queries = selected(&document, &scenario, &properties)?;
    let requests: Vec<_> = queries
        .iter()
        .map(|query| (query.property.as_str(), limit))
        .collect();
    let setup_ns = start.elapsed().as_nanos().to_string();
    #[cfg(feature = "behavioral-reduction-study")]
    if mode.starts_with("projected-") {
        let start = Instant::now();
        let (checked, phases) = crate::phases::collect(|| {
            model_workbench::study_fixed_projected_safety_batch(
                &document, &scenario, &requests, share,
            )
        });
        let check_ns = start.elapsed().as_nanos().to_string();
        let checked = checked.map_err(|error| error.to_string())?;
        let rows: Vec<_> = queries
            .into_iter()
            .zip(checked.rows)
            .map(|(query, row)| {
                json!({"query": query, "result": row.map_or_else(
                    |error| json!({"diagnostic": diagnostic(error)}),
                    projected_result,
                )})
            })
            .collect();
        let traversals: Vec<_> = checked
            .traversals
            .into_iter()
            .map(|traversal| {
                json!({
                    "requests": traversal.requests,
                    "work": traversal.work.to_string(),
                    "named_edges": traversal.named_edges.to_string(),
                })
            })
            .collect();
        return Ok(json!({
            "schema": "model-workbench-lab/projected-safety-batch/v1",
            "build_revision": env!("WORKBENCH_BUILD_REVISION"),
            "source_sha256": document.source_sha256(),
            "work_limit": limit.to_string(),
            "phase_events": cfg!(feature = "phase-events"),
            "mode": mode,
            "preparation": preparation,
            "setup_ns": setup_ns,
            "check_ns": check_ns,
            "phases": phases,
            "traversals": traversals,
            "rows": rows,
        }));
    }
    let start = Instant::now();
    let (checked, phases) =
        crate::phases::collect(|| study_fixed_safety(&document, &scenario, &requests, share));
    let check_ns = start.elapsed().as_nanos().to_string();
    let checked = checked.map_err(|error| error.to_string())?;
    let rows: Vec<_> = queries
        .into_iter()
        .zip(checked.rows)
        .map(|(query, check)| {
            let result = match check {
                Ok(check) => {
                    let stats = check.stats;
                    let outcome = match check.outcome {
                        Ok(Outcome::Holds) => json!("holds"),
                        Ok(Outcome::Cutoff) => json!("cutoff"),
                        Ok(Outcome::Violation) => json!("violation"),
                        Ok(_) => unreachable!("fixed safety check"),
                        Err(error) => diagnostic(error),
                    };
                    json!({
                        "outcome": outcome,
                        "work": stats.work.to_string(),
                        "states": stats.states.to_string(),
                        "named_edges": stats.named_edges.to_string(),
                        "witness": check.witness,
                    })
                }
                Err(error) => json!({"diagnostic": diagnostic(error)}),
            };
            json!({"query": query, "result": result})
        })
        .collect();
    let traversal = checked.traversal.map(|traversal| {
        json!({"work": traversal.work.to_string(), "named_edges": traversal.named_edges.to_string()})
    });
    Ok(json!({
        "schema": "model-workbench-lab/fixed-safety-batch/v1",
        "build_revision": env!("WORKBENCH_BUILD_REVISION"),
        "source_sha256": document.source_sha256(),
        "work_limit": limit.to_string(),
        "phase_events": cfg!(feature = "phase-events"),
        "mode": mode,
        "preparation": preparation,
        "setup_ns": setup_ns,
        "check_ns": check_ns,
        "phases": phases,
        "traversal": traversal,
        "rows": rows,
    }))
}

#[cfg(feature = "behavioral-reduction-study")]
fn projected_result(report: model_workbench::ProjectionReport) -> Value {
    use model_workbench::{ProjectionOutcome, ProjectionVerdict};
    let mut witness_actions = None;
    let outcome = match report.outcome {
        ProjectionOutcome::Unsupported => json!("unsupported"),
        ProjectionOutcome::ReplayRejected(error) => {
            json!({"replay_rejected": format!("{error:?}")})
        }
        ProjectionOutcome::Checked(verdict) => match verdict {
            ProjectionVerdict::Holds => json!("holds"),
            ProjectionVerdict::Cutoff => json!("cutoff"),
            ProjectionVerdict::NoInitialState => json!("no_initial_state"),
            ProjectionVerdict::NoInstance => json!("no_instance"),
            ProjectionVerdict::Violation(witness) => {
                witness_actions = Some(
                    witness
                        .edges
                        .iter()
                        .map(|edge| edge.name.to_string())
                        .collect::<Vec<_>>(),
                );
                json!("violation")
            }
            error => json!({"evaluation": format!("{error:?}")}),
        },
    };
    json!({
        "outcome": outcome,
        "cutoff": report.cutoff.map(crate::projection::projection_cutoff),
        "states": report.stats.states.to_string(),
        "named_edges": report.stats.named_edges.to_string(),
        "work": report.stats.work.to_string(),
        "analysis_work": report.analysis_work.to_string(),
        "replay_work": report.replay_work.to_string(),
        "witness_actions": witness_actions,
    })
}

#[cfg(all(test, feature = "behavioral-reduction-study"))]
mod tests {
    use super::*;

    #[test]
    fn projected_batch_reports_one_walk_and_the_strictly_checked_failure() {
        let model = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/ordered-request-queue/ordered_request_queue.model"
        );
        let check = |mode| {
            run([
                mode,
                model,
                "Open",
                "1000000",
                "NoDuplicates",
                "WithinCapacity",
            ]
            .into_iter()
            .map(str::to_owned))
            .unwrap()
        };
        let isolated = check("projected-isolated");
        let shared = check("projected-shared");
        assert_eq!(
            shared["schema"],
            "model-workbench-lab/projected-safety-batch/v1"
        );
        assert_eq!(shared["rows"], isolated["rows"]);
        assert_eq!(isolated["traversals"], json!([]));
        assert_eq!(shared["traversals"].as_array().unwrap().len(), 1);
        assert_eq!(shared["traversals"][0]["requests"], json!([0, 1]));
        assert!(shared["rows"].as_array().unwrap().iter().any(|row| {
            row["result"]["outcome"] == "violation"
                && row["result"]["witness_actions"] == json!(["submit", "submit"])
        }));
    }
}
