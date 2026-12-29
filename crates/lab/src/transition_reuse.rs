//! Inspect repeatable action-group inputs during otherwise ordinary checking.
use std::fs;

use model_workbench::{ProjectionVerdict, prepare, study_fixed_transition_reuse};
use serde_json::{Value, json};

pub fn run(args: impl Iterator<Item = String>) -> Result<Value, String> {
    let [model, scenario, property, limit]: [String; 4] = args
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "usage: model-workbench-lab transition-reuse MODEL SCENARIO PROPERTY LIMIT")?;
    let limit = limit.parse::<u64>().map_err(|_| "invalid work limit")?;
    let source = fs::read_to_string(model).map_err(|error| error.to_string())?;
    let document = prepare(&source).map_err(|error| error.to_string())?;
    let study = study_fixed_transition_reuse(&document, &scenario, &property, limit)
        .map_err(|error| error.to_string())?;
    let outcome = match study.reference.verdict {
        ProjectionVerdict::Holds => "holds",
        ProjectionVerdict::Violation(_) => "violation",
        ProjectionVerdict::Cutoff => "cutoff",
        ProjectionVerdict::NoInitialState => "no_initial_state",
        ProjectionVerdict::NoInstance => "no_instance",
        ref error => return Err(format!("transition reuse census failed: {error:?}")),
    };
    let actions: Vec<_> = study
        .actions
        .into_iter()
        .enumerate()
        .map(|(id, action)| {
            action.map_or_else(
                || json!({"action": id, "relational": true}),
                |counts| {
                    json!({
                        "action": id,
                        "completed": counts.completed.to_string(),
                        "empty": counts.empty.to_string(),
                        "repeated": counts.repeated.to_string(),
                        "untracked": counts.untracked.to_string(),
                        "named_edges": counts.named_edges.to_string(),
                        "generation_work": counts.generation_work.to_string(),
                        "repeated_generation_work": counts.repeated_generation_work.to_string(),
                    })
                },
            )
        })
        .collect();
    let stats = study.reference.stats;
    Ok(json!({
        "schema": "model-workbench-lab/transition-reuse/v1",
        "revision": env!("WORKBENCH_BUILD_REVISION"),
        "source_sha256": document.source_sha256(),
        "scenario": scenario,
        "property": property,
        "outcome": outcome,
        "states": stats.states.to_string(),
        "named_edges": stats.named_edges.to_string(),
        "work": stats.work.to_string(),
        "limit": limit.to_string(),
        "retained_keys": study.retained_keys,
        "retained_ordinals": study.retained_ordinals,
        "actions": actions,
    }))
}
