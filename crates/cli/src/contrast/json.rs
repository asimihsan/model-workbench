use std::io::Write;

use model_workbench::{
    ContrastAssessment, ContrastOrigin, ContrastReport, ContrastSide, ContrastStage,
    ContrastStatus, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, FairnessAssumptions,
    FairnessKind, Instance, Outcome,
};
use serde_json::{Value, json};

use super::{Request, stage_name};
use crate::{output_error, render, result_json};

pub(super) fn write(
    mut out: impl Write,
    request: &Request,
    source_sha256: Option<String>,
    instance: Option<&Instance>,
    result: &Result<ContrastReport, Diagnostic>,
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
    let document = json!({
        "schema": "model-workbench/contrast/v1",
        "engine": result_json::engine(),
        "source_sha256": source_sha256,
        "request": {
            "mode": "fairness",
            "property": request.property,
            "baseline": request.baseline,
            "alternative": request.alternative,
            "instance": instance,
            "instance_requested": request.instance.is_some(),
            "baseline_origin": origin(if request.baseline_trace.is_some() { ContrastOrigin::Supplied } else { ContrastOrigin::Generated }),
            "work_limit": request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT).to_string(),
        },
        "status": status,
        "diagnostic": diagnostic.map(result_json::diagnostic),
        "work": report.map_or_else(|| "0".into(), |report| report.work.to_string()),
        "work_is_lower_bound": report.is_some_and(|report| report.stages.iter().any(|stage| stage.charged.is_none())),
        "stages": report.into_iter().flat_map(|report| &report.stages).map(|stage| json!({
            "name": stage_name(stage.stage),
            "work": stage.charged.map(|work| work.to_string()),
        })).collect::<Vec<_>>(),
        "baseline": report.map(|report| side(report, &report.baseline, ContrastStage::BaselineReplay)),
        "alternative": report.map(|report| side(report, &report.alternative, ContrastStage::AlternativeReplay)),
        "input_changes": report.and_then(|report| report.fairness_changes.as_ref()).map(|changes| json!({
            "transition_system": "identical",
            "fairness": { "added": changes.added, "removed": changes.removed },
        })),
        "assessment": report.and_then(assessment),
        "publication": { "baseline": {"status": "not_requested"}, "alternative": {"status": "not_requested"} },
    });
    serde_json::to_writer(&mut out, &document).map_err(|error| output_error(error.into()))?;
    writeln!(out).map_err(output_error)
}

fn origin(origin: ContrastOrigin) -> &'static str {
    match origin {
        ContrastOrigin::Generated => "generated",
        ContrastOrigin::Supplied => "supplied",
    }
}

fn side(report: &ContrastReport, side: &ContrastSide, replay_stage: ContrastStage) -> Value {
    let search_result = side
        .check
        .as_ref()
        .and_then(|check| check.result.as_ref().ok());
    let search_error = side
        .check
        .as_ref()
        .and_then(|check| check.result.as_ref().err());
    let verified = side.trace.as_ref();
    let verdict = if verified.is_some() && side.origin == ContrastOrigin::Supplied {
        Some("violation")
    } else {
        search_result.map(|result| render::verdict(result.outcome))
    };
    let replay = if let Some(trace) = verified {
        let replay = trace.replay();
        json!({
            "status": "verified",
            "sha256": result_json::sha256(trace.bytes()),
            "work": replay.work.to_string(),
            "lasso": replay.lasso,
            "calls": replay.witness.steps.len(),
        })
    } else if report
        .stages
        .iter()
        .any(|stage| stage.stage == replay_stage)
    {
        json!({"status": "unverified"})
    } else if search_result.is_some_and(|result| result.outcome == Outcome::Holds) {
        json!({"status": "not_applicable"})
    } else {
        json!({"status": "unstarted"})
    };
    json!({
        "scenario": side.scenario,
        "origin": origin(side.origin),
        "verdict": verdict,
        "search": search_result.map(|result| result_json::report_json(result, None)),
        "search_diagnostic": search_error.map(result_json::diagnostic),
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

fn assessment(report: &ContrastReport) -> Option<Value> {
    let assessment = match report.assessment.as_ref()? {
        ContrastAssessment::NoBaselineViolation => {
            return Some(json!({"status": "no_baseline_violation"}));
        }
        ContrastAssessment::Lasso(assessment) => assessment,
    };
    let evidence = report
        .rule_evidence
        .as_ref()
        .expect("checked grounding evidence");
    let mut blockers = 0;
    let mut sampled_rules = 0;
    let rules: Vec<_> = evidence
        .iter()
        .map(|entry| {
            let row = &assessment.rules[entry.first_raw];
            blockers += usize::from(row.rejects);
            sampled_rules += usize::from(!row.positions.is_empty());
            json!({
                "obligation": entry.obligation,
                "rejects": row.rejects,
                "enabled": row.enabled_count,
                "occurrences": row.satisfied_count,
                "first_enabled": row.first_enabled,
                "first_disabled": row.first_disabled,
                "first_occurrence": row.first_satisfied,
                "omitted_positions": assessment.loop_positions - row.positions.len(),
                "positions": row.positions.iter().enumerate().map(|(index, position)| json!({
                    "state": assessment.loop_start + index,
                    "enabled": position.enabled,
                    "satisfies": position.satisfies,
                })).collect::<Vec<_>>(),
                "origins": entry.origins.iter().map(|origin| json!({
                    "group": origin.group, "occurrences": origin.occurrences,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Some(json!({
        "status": if blockers == 0 { "survives" } else { "excluded" },
        "loop_start": assessment.loop_start,
        "loop_positions": assessment.loop_positions,
        "grounded_rules": assessment.rules.len(),
        "distinct_rules": evidence.len(),
        "blocking_rules": blockers,
        "sampled_rules": sampled_rules,
        "rules": rules,
    }))
}
