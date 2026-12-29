//! Full-graph reference check for a transposition through source enum payloads.
use std::fs;

use model_workbench::{
    OrderedEquivariance, ProjectionOutcome, ProjectionVerdict, audit_fixed_payload_transposition,
    prepare, study_fixed_payload_safety,
};
use serde_json::{Value, json};

pub fn run(args: impl Iterator<Item = String>) -> Result<Value, String> {
    let mut args: Vec<_> = args.collect();
    let reduce = args.last().is_some_and(|arg| arg == "--reduce");
    if reduce {
        args.pop();
    }
    let [model, scenario, property, sort, first, second, limit] = args.as_slice() else {
        return Err(
            "usage: model-workbench-lab payload-audit MODEL SCENARIO PROPERTY ENUM FIRST SECOND LIMIT [--reduce]"
                .into(),
        );
    };
    let limit = limit.parse::<u64>().map_err(|_| "invalid work limit")?;
    let source = fs::read_to_string(model).map_err(|error| error.to_string())?;
    let document = prepare(&source).map_err(|error| error.to_string())?;
    let (result, work, study) = if reduce {
        let (study, work) =
            study_fixed_payload_safety(&document, scenario, property, sort, [first, second], limit)
                .map_err(|error| error.to_string())?;
        (study.audit, work, Some(study))
    } else {
        let (result, work) = audit_fixed_payload_transposition(
            &document,
            scenario,
            property,
            sort,
            [first, second],
            limit,
        )
        .map_err(|error| error.to_string())?;
        (result, work, None)
    };
    let (outcome, states) = match result {
        OrderedEquivariance::Agrees { states, .. } => ("agrees", Some(states)),
        OrderedEquivariance::InitialMismatch => ("initial_mismatch", None),
        OrderedEquivariance::PropertyMismatch => ("property_mismatch", None),
        OrderedEquivariance::TransitionMismatch => ("transition_mismatch", None),
        OrderedEquivariance::NoInstance => ("no_instance", None),
        OrderedEquivariance::NoInitialState => ("no_initial_state", None),
    };
    let mut report = json!({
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
    });
    if let Some(study) = study {
        report["audit_work"] = json!(study.audit_work.to_string());
        report["reduced"] = if let Some(reduced) = study.reduced {
            let (outcome, witness_depth) = match reduced.outcome {
                ProjectionOutcome::Checked(ProjectionVerdict::Holds) => ("holds", None),
                ProjectionOutcome::Checked(ProjectionVerdict::Cutoff) => ("cutoff", None),
                ProjectionOutcome::Checked(ProjectionVerdict::Violation(witness)) => {
                    ("violation", Some(witness.edges.len()))
                }
                other => return Err(format!("unexpected reduced safety result: {other:?}")),
            };
            json!({
                "outcome": outcome,
                "cutoff": reduced.cutoff.map(crate::projection::projection_cutoff),
                "representatives": reduced.stats.states.to_string(),
                "generated_named_edges": reduced.stats.named_edges.to_string(),
                "replay_work": reduced.replay_work.to_string(),
                "witness_depth": witness_depth,
            })
        } else {
            Value::Null
        };
    }
    Ok(report)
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
    #[test]
    fn reduced_command_separates_audit_work_and_checked_representatives() {
        let model = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/approval-recording/approval_recording.model"
        );
        let measure = |property| {
            run([
                model,
                "Review",
                property,
                "Reviewer",
                "FirstReviewer",
                "SecondReviewer",
                "1000000",
                "--reduce",
            ]
            .into_iter()
            .map(str::to_owned))
            .unwrap()
        };
        let audited = measure("RecordedMatchesEndorsement");
        assert_eq!(audited["labeled_states"], "9");
        assert_eq!(audited["reduced"]["representatives"], "5");
        let rejected = measure("NeverFirst");
        assert_eq!(rejected["outcome"], "property_mismatch");
        assert!(rejected["reduced"].is_null());
        assert_eq!(rejected["audit_work"], rejected["work"]);
    }
}
