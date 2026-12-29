//! Full-graph reference check for a transposition through source enum payloads.
use std::fs;

use model_workbench::{
    OrderedEquivariance, ProjectionOutcome, ProjectionReport, ProjectionVerdict,
    audit_fixed_payload_transposition, prepare, study_fixed_certified_payload_safety,
    study_fixed_payload_safety, study_fixed_projected_payload_safety,
};
use serde_json::{Value, json};

pub fn run(args: impl Iterator<Item = String>) -> Result<Value, String> {
    let mut args: Vec<_> = args.collect();
    let reduce = args.last().is_some_and(|arg| arg == "--reduce");
    let certified = args.last().is_some_and(|arg| arg == "--certified");
    let projected = args.last().is_some_and(|arg| arg == "--projected");
    if reduce || certified || projected {
        args.pop();
    }
    let [model, scenario, property, sort, first, second, limit] = args.as_slice() else {
        return Err(
            "usage: model-workbench-lab payload-audit MODEL SCENARIO PROPERTY ENUM FIRST SECOND LIMIT [--reduce|--certified|--projected]"
                .into(),
        );
    };
    let limit = limit.parse::<u64>().map_err(|_| "invalid work limit")?;
    let source = fs::read_to_string(model).map_err(|error| error.to_string())?;
    let document = prepare(&source).map_err(|error| error.to_string())?;
    let mut report = json!({
        "schema": "model-workbench-lab/payload-transposition/v1",
        "revision": env!("WORKBENCH_BUILD_REVISION"),
        "source_sha256": document.source_sha256(),
        "scenario": scenario,
        "property": property,
        "enum": sort,
        "swap": [first, second],
        "work_limit": limit.to_string(),
    });
    if certified || projected {
        let check = if projected {
            study_fixed_projected_payload_safety
        } else {
            study_fixed_certified_payload_safety
        };
        let study = check(&document, scenario, property, sort, [first, second], limit)
            .map_err(|error| error.to_string())?;
        report["method"] = json!(if projected {
            "projection_and_symmetry"
        } else {
            "typed_certificate"
        });
        report["work"] = json!(study.stats.work.to_string());
        report["analysis_work"] = json!(study.analysis_work.to_string());
        report["reduced"] = reduction_report(study)?;
        return Ok(report);
    }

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
    report["work"] = json!(work.to_string());
    report["outcome"] = json!(outcome);
    report["labeled_states"] = json!(states.map(|states| states.to_string()));
    if let Some(study) = study {
        report["audit_work"] = json!(study.audit_work.to_string());
        report["reduced"] = if let Some(reduced) = study.reduced {
            reduction_report(reduced)?
        } else {
            Value::Null
        };
    }
    Ok(report)
}

fn reduction_report(reduced: ProjectionReport) -> Result<Value, String> {
    let (outcome, witness_depth) = match reduced.outcome {
        ProjectionOutcome::Checked(ProjectionVerdict::Holds) => ("holds", None),
        ProjectionOutcome::Checked(ProjectionVerdict::Cutoff) => ("cutoff", None),
        ProjectionOutcome::Checked(ProjectionVerdict::NoInstance) => ("no_instance", None),
        ProjectionOutcome::Checked(ProjectionVerdict::NoInitialState) => ("no_initial_state", None),
        ProjectionOutcome::Unsupported => ("unsupported", None),
        ProjectionOutcome::Checked(ProjectionVerdict::Violation(witness)) => {
            ("violation", Some(witness.edges.len()))
        }
        other => return Err(format!("unexpected reduced safety result: {other:?}")),
    };
    Ok(json!({
        "outcome": outcome,
        "cutoff": reduced.cutoff.map(crate::projection::projection_cutoff),
        "representatives": reduced.stats.states.to_string(),
        "generated_named_edges": reduced.stats.named_edges.to_string(),
        "replay_work": reduced.replay_work.to_string(),
        "witness_depth": witness_depth,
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
    #[test]
    fn certified_command_keeps_cutoff_and_refusal_distinct() {
        let model = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/approval-recording/approval_recording.model"
        );
        let request = |property| {
            run([
                model,
                "Review",
                property,
                "Reviewer",
                "FirstReviewer",
                "SecondReviewer",
                "1000000",
                "--certified",
            ]
            .into_iter()
            .map(str::to_owned))
            .unwrap()
        };
        let report = request("RecordedMatchesEndorsement");
        assert_eq!(report["method"], "typed_certificate");
        assert_eq!(report["reduced"]["outcome"], "holds");
        assert_eq!(report["reduced"]["representatives"], "5");
        assert!(report.get("labeled_states").is_none());
        let rejected = request("NeverFirst");
        assert_eq!(rejected["reduced"]["outcome"], "unsupported");
        assert!(rejected["reduced"]["cutoff"].is_null());
        assert_eq!(rejected["reduced"]["representatives"], "0");
    }
    #[test]
    fn projected_command_reports_the_combined_method() {
        let report = run([
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../examples/approval-recording/approval_recording.model"
            ),
            "Review",
            "RecordedMatchesEndorsement",
            "Reviewer",
            "FirstReviewer",
            "SecondReviewer",
            "1000000",
            "--projected",
        ]
        .into_iter()
        .map(str::to_owned))
        .unwrap();
        assert_eq!(report["method"], "projection_and_symmetry");
        assert_eq!(report["reduced"]["outcome"], "holds");
        assert_eq!(report["reduced"]["representatives"], "5");
    }
}
