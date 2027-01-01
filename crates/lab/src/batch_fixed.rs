//! Equal preparation and compact reporting in both fixed-model study arms.
use clap::ValueEnum;
use model_workbench::{Outcome, prepare, study_fixed_safety};
use serde_json::{Value, json};
use std::{fs, time::Instant};

use crate::{
    batch_baseline::{diagnostic, selected},
    cli::{Batch, FixedBatch, FixedMode},
};

pub fn run(args: FixedBatch) -> Result<Value, String> {
    let FixedBatch {
        mode,
        batch:
            Batch {
                model,
                scenario,
                work_limit: limit,
                properties,
            },
    } = args;
    let share = match mode {
        FixedMode::Shared => true,
        FixedMode::Isolated => false,
        #[cfg(feature = "behavioral-reduction-study")]
        FixedMode::ProjectedShared => true,
        #[cfg(feature = "behavioral-reduction-study")]
        FixedMode::ProjectedIsolated => false,
    };
    let name = mode.to_possible_value().expect("valid fixed study mode");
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
    if matches!(
        mode,
        FixedMode::ProjectedIsolated | FixedMode::ProjectedShared
    ) {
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
            "mode": name.get_name(),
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
        "mode": name.get_name(),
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
            run(FixedBatch {
                mode,
                batch: Batch {
                    model: model.into(),
                    scenario: "Open".into(),
                    work_limit: 1_000_000,
                    properties: vec!["NoDuplicates".into(), "WithinCapacity".into()],
                },
            })
            .unwrap()
        };
        let isolated = check(FixedMode::ProjectedIsolated);
        let shared = check(FixedMode::ProjectedShared);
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
