//! Inspect repeatable action inputs on ordinary or certified projected searches.
use std::fs;

use model_workbench::{
    ActionGroupCounts, ProjectionOutcome, ProjectionVerdict, TransitionReuseCounts, prepare,
    study_fixed_projected_payload_reuse, study_fixed_transition_reuse,
};
use serde_json::{Value, json};

pub fn run(args: crate::cli::study::GroupedQuery) -> Result<Value, String> {
    let (model, scenario, property) = (
        &args.query.model,
        args.query.scenario.as_str(),
        args.query.property.as_str(),
    );
    let limit = args.limit;
    let classes = crate::projection::parse_classes(&args.groups)?;
    let source = fs::read_to_string(model).map_err(|error| error.to_string())?;
    let document = prepare(&source).map_err(|error| error.to_string())?;
    let (verdict, stats, counts, cutoff, replay_work, analysis_work) = if classes.is_empty() {
        let study = study_fixed_transition_reuse(&document, scenario, property, limit)
            .map_err(|error| error.to_string())?;
        let counts = TransitionReuseCounts {
            actions: study.actions,
            retained_keys: study.retained_keys,
            retained_ordinals: study.retained_ordinals,
        };
        (
            study.reference.verdict,
            study.reference.stats,
            Some(counts),
            None,
            None,
            None,
        )
    } else {
        let groups: Vec<_> = classes
            .iter()
            .map(|(sort, members)| (*sort, members.as_slice()))
            .collect();
        let study =
            study_fixed_projected_payload_reuse(&document, scenario, property, &groups, limit)
                .map_err(|error| error.to_string())?;
        let ProjectionOutcome::Checked(verdict) = study.reference.outcome else {
            return Err(format!(
                "projected transition census failed: {:?}",
                study.reference.outcome
            ));
        };
        (
            verdict,
            study.reference.stats,
            study.counts,
            study
                .reference
                .cutoff
                .map(crate::projection::projection_cutoff),
            Some(study.reference.replay_work),
            Some(study.reference.analysis_work),
        )
    };
    let outcome = match verdict {
        ProjectionVerdict::Holds => "holds",
        ProjectionVerdict::Violation(_) => "violation",
        ProjectionVerdict::Cutoff => "cutoff",
        ProjectionVerdict::NoInitialState => "no_initial_state",
        ProjectionVerdict::NoInstance => "no_instance",
        ref error => return Err(format!("transition reuse census failed: {error:?}")),
    };
    let mut receipt = json!({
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
        "retained_keys": counts.as_ref().map(|counts| counts.retained_keys),
        "retained_ordinals": counts.as_ref().map(|counts| counts.retained_ordinals),
        "actions": counts.map(|counts| action_rows(counts.actions)),
    });
    if !classes.is_empty() {
        receipt["atom_classes"] = json!(classes);
        receipt["cutoff"] = json!(cutoff);
        receipt["replay_work"] = json!(replay_work.map(|work| work.to_string()));
        receipt["analysis_work"] = json!(analysis_work.map(|work| work.to_string()));
    }
    Ok(receipt)
}

fn action_rows(actions: Vec<Option<ActionGroupCounts>>) -> Vec<Value> {
    actions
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
                        "repeated_nonempty": counts.repeated_nonempty.to_string(),
                        "repeated_named_edges": counts.repeated_named_edges.to_string(),
                        "repeated_nonempty_generation_work": counts.repeated_nonempty_generation_work.to_string(),
                    })
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: impl Iterator<Item = String>) -> Result<Value, String> {
        let crate::cli::Command::TransitionReuse(args) =
            crate::cli::study_command("transition-reuse", args)?
        else {
            unreachable!("transition-reuse arguments");
        };
        super::run(args)
    }

    #[test]
    fn projected_census_withholds_counts_at_a_source_lifting_cutoff() {
        let model = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/approval-recording/approval_recording.model"
        );
        let receipt = run([
            model,
            "Review",
            "RecordedMatchesEndorsement",
            "1",
            "Reviewer:FirstReviewer,SecondReviewer",
        ]
        .into_iter()
        .map(str::to_owned))
        .unwrap();
        assert_eq!(receipt["outcome"], "cutoff");
        assert_eq!(receipt["cutoff"], "planning");
        assert_eq!(receipt["states"], "0");
        assert_eq!(receipt["replay_work"], "0");
        assert!(receipt["actions"].is_null());
        assert!(receipt["retained_keys"].is_null());
    }
}
