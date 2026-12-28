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
        _ => return Err("fixed-model study mode must be isolated or shared".into()),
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
