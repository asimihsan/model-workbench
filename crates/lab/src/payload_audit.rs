//! Full-graph reference check for a transposition through source enum payloads.
use std::fs;

use model_workbench::{OrderedEquivariance, audit_fixed_payload_transposition, prepare};
use serde_json::{Value, json};

pub fn run(args: impl Iterator<Item = String>) -> Result<Value, String> {
    let args: Vec<_> = args.collect();
    let [model, scenario, property, sort, first, second, limit] = args.as_slice() else {
        return Err(
            "usage: model-workbench-lab payload-audit MODEL SCENARIO PROPERTY ENUM FIRST SECOND LIMIT"
                .into(),
        );
    };
    let limit = limit.parse::<u64>().map_err(|_| "invalid work limit")?;
    let source = fs::read_to_string(model).map_err(|error| error.to_string())?;
    let document = prepare(&source).map_err(|error| error.to_string())?;
    let (result, work) = audit_fixed_payload_transposition(
        &document,
        scenario,
        property,
        sort,
        [first, second],
        limit,
    )
    .map_err(|error| error.to_string())?;
    let (outcome, states) = match result {
        OrderedEquivariance::Agrees { states, .. } => ("agrees", Some(states)),
        OrderedEquivariance::InitialMismatch => ("initial_mismatch", None),
        OrderedEquivariance::PropertyMismatch => ("property_mismatch", None),
        OrderedEquivariance::TransitionMismatch => ("transition_mismatch", None),
        OrderedEquivariance::NoInstance => ("no_instance", None),
        OrderedEquivariance::NoInitialState => ("no_initial_state", None),
    };
    Ok(json!({
        "schema": "model-workbench-lab/payload-transposition/v1",
        "revision": env!("WORKBENCH_BUILD_REVISION"),
        "source_sha256": document.source_sha256(),
        "scenario": scenario,
        "property": property,
        "enum": sort,
        "swap": [first, second],
        "work_limit": limit.to_string(),
        "work": work.to_string(),
        "outcome": outcome,
        "labeled_states": states.map(|states| states.to_string()),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_reports_audited_labeled_states() {
        let model = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/approval-recording/approval_recording.model"
        );
        let args = [
            model,
            "Review",
            "RecordedMatchesEndorsement",
            "Reviewer",
            "FirstReviewer",
            "SecondReviewer",
            "1000000",
        ]
        .into_iter()
        .map(str::to_owned);
        let report = run(args).unwrap();
        assert_eq!(report["outcome"], "agrees");
        assert_eq!(report["labeled_states"], "9");
        assert!(report["work"].as_str().unwrap().parse::<u64>().unwrap() > 0);
    }
}
