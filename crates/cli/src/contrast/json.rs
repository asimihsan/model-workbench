use std::io::Write;

use model_workbench::{
    BehaviorAssessment, BehaviorPath, ContrastAssessment, ContrastMode, ContrastOrigin,
    ContrastReport, ContrastSide, ContrastStage, ContrastStatus, DEFAULT_WORK_LIMIT, Diagnostic,
    DiagnosticKind, FairnessAssumptions, FairnessKind, Instance, LassoAssessment, Outcome,
};
use serde_json::{Value, json};

use super::{Request, behavior_status, publication::Publication, stage_name};
use crate::{output_error, result_json};

pub(super) fn write(
    mut out: impl Write,
    request: &Request,
    source_sha256: Option<String>,
    instance: Option<&Instance>,
    result: &Result<ContrastReport, Diagnostic>,
    publication: &Publication,
) -> Result<(), Diagnostic> {
    let (status, diagnostic) = match result {
        Ok(report) => match &report.status {
            ContrastStatus::Complete => ("complete", None),
            ContrastStatus::Cutoff(error) => ("cutoff", error.as_ref()),
            ContrastStatus::Error(error) => ("error", Some(error)),
        },
        Err(error) if error.kind == DiagnosticKind::Cutoff => ("cutoff", Some(error)),
        Err(error) => ("error", Some(error)),
    };
    let report = result.as_ref().ok();
    let mut document = json!({
        "schema": "model-workbench/contrast/v1",
        "engine": result_json::engine(),
        "source_sha256": source_sha256,
        "request": {
            "mode": request.mode.name(),
            "property": request.property,
            "baseline": request.baseline,
            "alternative": request.alternative,
            "instance": instance,
            "instance_requested": request.instance.is_some(),
            "baseline_origin": origin(if request.baseline_trace.is_some() { ContrastOrigin::Supplied } else { ContrastOrigin::Generated }),
            "work_limit": request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT).to_string(),
            "trace_publication_requested": publication.requested,
        },
        "status": status,
        "diagnostic": diagnostic.map(result_json::diagnostic),
        "work": report.map_or_else(|| "0".into(), |report| report.work.to_string()),
        "work_is_lower_bound": report.is_some_and(|report| report.stages.iter().any(|stage| stage.charged.is_none())),
        "stages": report.map(stages).unwrap_or_default(),
        "baseline": report.map(|report| side(
            report, &report.baseline, ContrastStage::BaselineReplay,
            result_json::batch_trace(publication.requested, &publication.baseline),
        )),
        "alternative": report.map(|report| side(
            report, &report.alternative, ContrastStage::AlternativeReplay,
            result_json::batch_trace(publication.requested, &publication.alternative),
        )),
        "input_changes": report.and_then(input_changes),
        "assessment": report.map(assessment),
    });
    if !request.observables.is_empty() {
        document["request"]["observables"] = json!(request.observables);
    }
    serde_json::to_writer(&mut out, &document).map_err(|error| output_error(error.into()))?;
    writeln!(out).map_err(output_error)
}

fn input_changes(report: &ContrastReport) -> Option<Value> {
    let fairness = report
        .fairness_changes
        .as_ref()
        .map(|changes| json!({ "added": changes.added, "removed": changes.removed }));
    if report.mode == ContrastMode::Behavior {
        return Some(json!({
            "transition_system": if report.binding_changes.is_empty() { "identical" } else { "may_differ" },
            "bindings": report.binding_changes,
            "fairness": fairness,
        }));
    }
    fairness.map(|fairness| {
        json!({
            "transition_system": "identical",
            "fairness": fairness,
        })
    })
}

fn origin(origin: ContrastOrigin) -> &'static str {
    match origin {
        ContrastOrigin::Generated => "search",
        ContrastOrigin::Supplied => "supplied",
    }
}

fn checked_status(side: &ContrastSide) -> &'static str {
    match side.check.as_ref().map(|check| &check.result) {
        None if side.origin == ContrastOrigin::Supplied => "not_applicable",
        None => "unstarted",
        Some(Ok(result)) if result.outcome == Outcome::Cutoff => "cutoff",
        Some(Ok(_)) => "complete",
        Some(Err(error)) if error.kind == DiagnosticKind::Cutoff => "cutoff",
        Some(Err(_)) => "error",
    }
}

fn stages(report: &ContrastReport) -> Vec<Value> {
    use ContrastStage::*;
    [
        BaselineCheck,
        BaselineReplay,
        BaselineAssumptions,
        AlternativeAssumptions,
        Assessment,
        AlternativeCheck,
        AlternativeReplay,
    ]
    .into_iter()
    .map(|stage| {
        let charge = report.stages.iter().find(|row| row.stage == stage);
        let status = match stage {
            BaselineCheck => checked_status(&report.baseline),
            AlternativeCheck => checked_status(&report.alternative),
            BaselineReplay => replay_status(report, &report.baseline, stage),
            AlternativeReplay => replay_status(report, &report.alternative, stage),
            BaselineAssumptions | AlternativeAssumptions if !report.temporal => "not_applicable",
            BaselineAssumptions if report.baseline.assumptions.is_some() => "complete",
            AlternativeAssumptions if report.alternative.assumptions.is_some() => "complete",
            Assessment
                if matches!(
                    report.assessment,
                    Some(ContrastAssessment::NoBaselineViolation)
                ) =>
            {
                "not_applicable"
            }
            Assessment
                if matches!(&report.assessment, Some(ContrastAssessment::Behavior(assessment))
                    if assessment.disposition().is_none()) =>
            {
                incomplete(&report.status)
            }
            Assessment if report.assessment.is_some() => "complete",
            _ if charge.is_none() => "unstarted",
            _ => incomplete(&report.status),
        };
        json!({"name": stage_name(stage), "status": status,
               "work": charge.and_then(|row| row.charged).map(|work| work.to_string())})
    })
    .collect()
}

fn incomplete(status: &ContrastStatus) -> &'static str {
    match status {
        ContrastStatus::Complete => unreachable!("incomplete attempted stage in complete report"),
        ContrastStatus::Cutoff(_) => "cutoff",
        ContrastStatus::Error(_) => "error",
    }
}

fn replay_status(
    report: &ContrastReport,
    side: &ContrastSide,
    stage: ContrastStage,
) -> &'static str {
    if side.trace.is_some() {
        "verified"
    } else if report.stages.iter().any(|row| row.stage == stage) {
        incomplete(&report.status)
    } else if side
        .check
        .as_ref()
        .and_then(|check| check.result.as_ref().ok())
        .is_some_and(|result| result.outcome == Outcome::Holds)
    {
        "not_applicable"
    } else {
        "unstarted"
    }
}

fn side(
    report: &ContrastReport,
    side: &ContrastSide,
    replay_stage: ContrastStage,
    publication: Value,
) -> Value {
    let check = side.check.as_ref();
    let mut replay = json!({
        "status": replay_status(report, side, replay_stage),
        "publication": publication,
    });
    if let Some(trace) = &side.trace {
        let evidence = trace.replay();
        replay["sha256"] = json!(result_json::sha256(trace.bytes()));
        replay["work"] = json!(evidence.work.to_string());
        replay["lasso"] = json!(evidence.lasso);
        replay["calls"] = json!(evidence.witness.steps.len());
    }
    json!({
        "scenario": side.scenario,
        "origin": origin(side.origin),
        "search_status": checked_status(side),
        "result": check.and_then(|check| check.result.as_ref().ok())
            .map(|result| result_json::report_json(result, None)),
        "diagnostic": check.and_then(|check| check.result.as_ref().err())
            .map(result_json::diagnostic),
        "trigger_coverage": check.map(|check| result_json::trigger_coverage(&check.trigger_coverage)),
        "replay": replay,
        "assumptions": side.assumptions.as_ref().map(assumptions),
    })
}

fn strength(kind: FairnessKind) -> &'static str {
    match kind {
        FairnessKind::Weak => "weak",
        FairnessKind::Strong => "strong",
    }
}

fn assumptions(inspection: &FairnessAssumptions) -> Value {
    json!({
        "instance": inspection.instance,
        "work": inspection.work.to_string(),
        "obligations": inspection.obligations.iter().map(|obligation| json!({
            "strength": strength(obligation.kind),
            "action": obligation.action,
            "arguments": obligation.arguments,
        })).collect::<Vec<_>>(),
        "groups": inspection.groups.iter().map(|group| json!({
            "declaring_scenario": group.declaring_scenario,
            "label": group.label(),
            "strength": strength(group.kind),
            "span": { "start": group.span.start.to_string(), "end": group.span.end.to_string() },
            "obligation_indices": group.obligation_indices,
        })).collect::<Vec<_>>(),
    })
}

fn assessment(report: &ContrastReport) -> Value {
    let assessment = match report.assessment.as_ref() {
        None => {
            return json!({"status": if report.stages.iter().any(|row| row.stage == ContrastStage::Assessment) {
            incomplete(&report.status)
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
            "kind": strength(obligation.kind),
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
        "status": if disposition.is_some() { "complete" } else { incomplete(&report.status) },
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
