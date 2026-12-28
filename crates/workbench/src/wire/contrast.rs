//! JSON evidence shared by native and browser contrast consumers.
use crate::{
    BehaviorAssessment, BehaviorPath, ContrastAssessment, ContrastReport, ContrastStage,
    ContrastStatus, FairnessKind, LassoAssessment,
};
use std::borrow::Cow;

use model_workbench_protocol::{
    WorkUnits,
    check::v2::Span,
    contrast::v1::{AssumptionGroup, Assumptions, Obligation, Strength},
};
use serde::Deserialize;
use serde_json::{Value, json};

mod step;

const INLINE_TRACE_LIMIT: usize = 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    Fairness,
    Behavior,
}

pub(super) fn execute(
    document: &crate::Document,
    mode: Mode,
    property: &str,
    (baseline, alternative): (&str, &str),
    options: &crate::ContrastOptions<'_>,
    state: Option<u32>,
) -> Result<Value, crate::Diagnostic> {
    let report = match mode {
        Mode::Fairness => crate::assess_fairness_contrast_with_options(
            document,
            property,
            baseline,
            alternative,
            options,
        ),
        Mode::Behavior => crate::contrast::assess_behavior_contrast_at(
            document,
            property,
            baseline,
            alternative,
            options,
            state.map(|index| index as usize),
        ),
    }?;
    let (status, diagnostic) = match &report.status {
        ContrastStatus::Complete => ("complete", None),
        ContrastStatus::Cutoff(diagnostic) => ("cutoff", diagnostic.clone()),
        ContrastStatus::Error(diagnostic) => ("error", Some(diagnostic.clone())),
    };
    Ok(json!({
        "kind": "contrast",
        "mode": report.mode.name(),
        "source_sha256": report.source_sha256,
        "property": report.property,
        "status": status,
        "diagnostic": diagnostic.map(|diagnostic| super::error(diagnostic)["error"].clone()),
        "work": report.work.to_string(),
        "work_limit": report.work_limit.to_string(),
        "work_is_lower_bound": report.stages.iter().any(|stage| stage.charged.is_none()),
        "instance": report.instance,
        "baseline": side(&report.baseline),
        "alternative": side(&report.alternative),
        "binding_changes": report.binding_changes,
        "fairness_changes": report.fairness_changes.as_ref().map(|changes| json!({
            "added": changes.added, "removed": changes.removed,
        })),
        "assessment": contrast_assessment(&report),
        "selected_state": state.map(|index| step::encode(&report, index as usize)),
    }))
}

fn side(side: &crate::ContrastSide) -> Value {
    let (status, result, diagnostic) = match side.check.as_ref().map(|check| &check.result) {
        None if side.origin == crate::ContrastOrigin::Supplied => ("not_applicable", None, None),
        None => ("unstarted", None, None),
        Some(Ok(report)) => (
            if report.outcome == crate::Outcome::Cutoff {
                "cutoff"
            } else {
                "complete"
            },
            Some(json!({
                "outcome": super::outcome(report.outcome),
                "selection": super::selection(&report.selection),
                "stats": super::stats(&report.stats),
            })),
            None,
        ),
        Some(Err(error)) => (
            if error.kind == crate::DiagnosticKind::Cutoff {
                "cutoff"
            } else {
                "error"
            },
            None,
            Some(super::error(error.clone())["error"].clone()),
        ),
    };
    json!({
        "scenario": side.scenario,
        "origin": if side.origin == crate::ContrastOrigin::Supplied { "supplied" } else { "search" },
        "search_status": status,
        "result": result,
        "diagnostic": diagnostic,
        "assumptions": side.assumptions.as_ref().map(contrast_assumptions),
        "replay": side.trace.as_ref().map(|trace| {
            let bytes = trace.bytes();
            let replay = trace.replay();
            json!({
                "status": "verified",
                "work": replay.work.to_string(),
                "calls": replay.witness.steps.len(),
                "lasso": replay.lasso,
                "trace_omitted": bytes.len() > INLINE_TRACE_LIMIT,
                "trace": (bytes.len() <= INLINE_TRACE_LIMIT)
                    .then(|| std::str::from_utf8(bytes).expect("trace JSON is UTF-8")),
            })
        }),
    })
}

pub fn assumptions(inspection: &crate::FairnessAssumptions) -> Value {
    serde_json::to_value(contrast_assumptions(inspection))
        .expect("serialize the fairness assumptions")
}

pub fn contrast_assumptions(inspection: &crate::FairnessAssumptions) -> Assumptions<'_> {
    Assumptions {
        instance: Cow::Borrowed(&inspection.instance),
        work: WorkUnits(inspection.work),
        obligations: inspection
            .obligations
            .iter()
            .map(|obligation| Obligation {
                strength: fairness_strength(obligation.kind),
                action: obligation.action.as_str().into(),
                arguments: Cow::Borrowed(&obligation.arguments),
            })
            .collect(),
        groups: inspection
            .groups
            .iter()
            .map(|group| AssumptionGroup {
                declaring_scenario: group.declaring_scenario.as_str().into(),
                label: group.label().map(Into::into),
                strength: fairness_strength(group.kind),
                span: Span {
                    start: WorkUnits(group.span.start as u64),
                    end: WorkUnits(group.span.end as u64),
                },
                obligation_indices: Cow::Borrowed(&group.obligation_indices),
            })
            .collect(),
    }
}

pub fn incomplete_contrast_stage(status: &ContrastStatus) -> &'static str {
    match status {
        ContrastStatus::Complete => unreachable!("incomplete attempted stage in complete report"),
        ContrastStatus::Cutoff(_) => "cutoff",
        ContrastStatus::Error(_) => "error",
    }
}

fn fairness_strength(kind: FairnessKind) -> Strength {
    match kind {
        FairnessKind::Weak => Strength::Weak,
        FairnessKind::Strong => Strength::Strong,
    }
}

pub fn behavior_status(assessment: &BehaviorAssessment) -> (&'static str, Option<&'static str>) {
    let path = match assessment.path {
        BehaviorPath::Unfinished => "unfinished",
        BehaviorPath::Completed => "completed",
        BehaviorPath::InitialRejected => "initial_rejected",
        BehaviorPath::Blocked(_) => "blocked",
    };
    (path, assessment.disposition())
}

pub fn contrast_assessment(report: &ContrastReport) -> Value {
    let assessment = match report.assessment.as_ref() {
        None => {
            return json!({"status": if report.stages.iter().any(|row| row.stage == ContrastStage::Assessment) {
            incomplete_contrast_stage(&report.status)
        } else { "unstarted" }, "disposition": null});
        }
        Some(ContrastAssessment::NoBaselineViolation) => {
            return json!({"status": "not_applicable", "disposition": "no_baseline_violation"});
        }
        Some(ContrastAssessment::Lasso(assessment)) => assessment,
        Some(ContrastAssessment::Behavior(assessment)) => return behavior(report, assessment),
    };
    let replay = report
        .baseline
        .trace
        .as_ref()
        .expect("assessed trace")
        .replay();
    let lasso = replay.lasso.as_ref().expect("assessed lasso");
    json!({
        "status": "complete",
        "disposition": if assessment.rules.iter().any(|row| row.rejects) { "excluded_by_fairness" } else { "survives" },
        "path": {
            "status": "completed",
            "completed_steps": replay.witness.steps.len(),
            "first_different_state": null,
            "blocked_step": null,
        },
        "property": {
            "grounding": lasso.grounding,
            "trigger": lasso.trigger,
            "trigger_truth": true,
            "first_response": null,
        },
        "loop": {"trigger": lasso.trigger, "start": assessment.loop_start,
                 "positions": assessment.loop_positions, "closed": true},
        "fairness": fairness_report(report, assessment),
    })
}

fn fairness_report(report: &ContrastReport, assessment: &LassoAssessment) -> Value {
    let evidence = report
        .rule_evidence
        .as_ref()
        .expect("checked grounding evidence");
    let inspection = report
        .alternative
        .assumptions
        .as_ref()
        .expect("assessed assumptions");
    let mut sampled_rejected_count = 0;
    let mut rejected = Vec::new();
    for entry in evidence {
        let row = &assessment.rules[entry.first_raw];
        if !row.rejects {
            continue;
        }
        sampled_rejected_count += usize::from(!row.positions.is_empty());
        let obligation = &inspection.obligations[entry.obligation];
        let (enabled_at, disabled_at): (Vec<_>, Vec<_>) = row
            .positions
            .iter()
            .enumerate()
            .map(|(index, position)| (assessment.loop_start + index, position.enabled))
            .partition(|(_, enabled)| *enabled);
        rejected.push(json!({
            "obligation": entry.obligation,
            "action": obligation.action,
            "kind": fairness_strength(obligation.kind),
            "arguments": obligation.arguments,
            "enabled_count": row.enabled_count,
            "occurrence_count": row.satisfied_count,
            "first_enabled": row.first_enabled,
            "first_disabled": row.first_disabled,
            "first_occurrence": row.first_satisfied,
            "omitted_positions": assessment.loop_positions - row.positions.len(),
            "enabled_at": enabled_at.into_iter().map(|(state, _)| state).collect::<Vec<_>>(),
            "disabled_at": disabled_at.into_iter().map(|(state, _)| state).collect::<Vec<_>>(),
            "origins": entry.origins.iter().map(|origin| json!({
                "group": origin.group, "occurrences": origin.occurrences,
            })).collect::<Vec<_>>(),
        }));
    }
    json!({
        "raw_rules": assessment.rules.len(),
        "distinct_rules": evidence.len(),
        "rejected_count": rejected.len(),
        "sampled_rejected_count": sampled_rejected_count,
        "rejected": rejected,
    })
}

fn behavior(report: &ContrastReport, assessment: &BehaviorAssessment) -> Value {
    let (path, disposition) = behavior_status(assessment);
    let differences = assessment.first_difference.as_ref();
    let blocked = match &assessment.path {
        BehaviorPath::Blocked(call) => Some(call),
        _ => None,
    };
    let temporal = assessment.temporal.as_ref();
    let property = if let Some(loop_) = temporal {
        json!({
            "grounding": loop_.grounding,
            "trigger": loop_.trigger,
            "trigger_truth": loop_.trigger_truth,
            "first_response": loop_.first_response,
        })
    } else {
        json!({
            "first_false_state": assessment.first_false,
            "first_truth_difference": assessment.first_truth_difference,
            "final_baseline_truth": assessment.final_baseline_truth,
            "final_alternative_truth": assessment.final_alternative_truth,
        })
    };
    let mut result = json!({
        "status": if disposition.is_some() { "complete" } else { incomplete_contrast_stage(&report.status) },
        "disposition": disposition,
        "path": {
            "status": path,
            "completed_steps": assessment.completed_steps,
            "first_different_state": differences.map(|difference| difference.state),
            "first_difference": differences,
            "blocked_step": blocked,
        },
        "property": property,
        "loop": temporal.map(|loop_| json!({
            "trigger": loop_.trigger, "start": loop_.start,
            "positions": loop_.positions, "closed": loop_.closed,
            "closure_difference": loop_.closure_difference.as_ref().map(|difference| json!({
                "entry_state": loop_.start,
                "closing_state": difference.state,
                "total_changed": difference.total_changed,
                "omitted": difference.omitted,
                "omitted_names": difference.omitted_names,
                "changes": difference.changes.iter().map(|change| json!({
                    "name": change.name, "entry": change.baseline, "end": change.alternative,
                })).collect::<Vec<_>>(),
            })),
        })),
        "fairness": temporal.and_then(|loop_| loop_.fairness.as_ref()).map(|assessment| fairness_report(report, assessment)),
    });
    if let Some(observed) = &assessment.observations {
        result["observations"] = json!(observed);
    }
    result
}
