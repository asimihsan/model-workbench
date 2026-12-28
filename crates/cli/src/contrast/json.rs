use std::io::Write;

use model_workbench::{
    ContrastAssessment, ContrastMode, ContrastOrigin, ContrastReport, ContrastSide, ContrastStage,
    ContrastStatus, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Instance, Outcome,
};
use model_workbench_protocol::{
    WorkUnits,
    contrast::v1::{Stage, StageStatus},
};
use serde_json::{Value, json};

use super::{Request, publication::Publication, stage_name};
use crate::{output_error, result_json};
use model_workbench::wire::{assumptions, contrast_assessment};

pub(super) fn document(
    request: &Request,
    source_sha256: Option<String>,
    original_sha256: Option<String>,
    instance: Option<&Instance>,
    result: Result<&ContrastReport, &Diagnostic>,
    publication: &Publication,
) -> Value {
    let (status, diagnostic) = match result {
        Ok(report) => match &report.status {
            ContrastStatus::Complete => ("complete", None),
            ContrastStatus::Cutoff(error) => ("cutoff", error.as_ref()),
            ContrastStatus::Error(error) => ("error", Some(error)),
        },
        Err(error) if error.kind == DiagnosticKind::Cutoff => ("cutoff", Some(error)),
        Err(error) => ("error", Some(error)),
    };
    let report = result.ok();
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
            "baseline_origin": origin(report.map_or_else(
                || if request.baseline_trace.is_some() { ContrastOrigin::Supplied } else { ContrastOrigin::Generated },
                |report| report.baseline.origin,
            )),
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
        "assessment": report.map(contrast_assessment),
    });
    if request.ad_hoc {
        document["request"]["ad_hoc"] = json!(true);
        document["request"]["baseline_source_sha256"] = json!(original_sha256);
    }
    if !request.observables.is_empty() {
        document["request"]["observables"] = json!(request.observables);
    }
    document
}

pub(super) fn write(mut out: impl Write, document: &Value) -> Result<(), Diagnostic> {
    serde_json::to_writer(&mut out, document).map_err(|error| output_error(error.into()))?;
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

fn checked_status(side: &ContrastSide) -> StageStatus {
    match side.check.as_ref().map(|check| &check.result) {
        None if side.origin == ContrastOrigin::Supplied => StageStatus::NotApplicable,
        None => StageStatus::Unstarted,
        Some(Ok(result)) if result.outcome == Outcome::Cutoff => StageStatus::Cutoff,
        Some(Ok(_)) => StageStatus::Complete,
        Some(Err(error)) if error.kind == DiagnosticKind::Cutoff => StageStatus::Cutoff,
        Some(Err(_)) => StageStatus::Error,
    }
}

fn incomplete_status(status: &ContrastStatus) -> StageStatus {
    match status {
        ContrastStatus::Complete => unreachable!("incomplete attempted stage in complete report"),
        ContrastStatus::Cutoff(_) => StageStatus::Cutoff,
        ContrastStatus::Error(_) => StageStatus::Error,
    }
}

fn stages(report: &ContrastReport) -> Vec<Stage> {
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
            BaselineAssumptions | AlternativeAssumptions if !report.temporal => {
                StageStatus::NotApplicable
            }
            BaselineAssumptions if report.baseline.assumptions.is_some() => StageStatus::Complete,
            AlternativeAssumptions if report.alternative.assumptions.is_some() => {
                StageStatus::Complete
            }
            Assessment
                if matches!(
                    report.assessment,
                    Some(ContrastAssessment::NoBaselineViolation)
                ) =>
            {
                StageStatus::NotApplicable
            }
            Assessment
                if matches!(&report.assessment, Some(ContrastAssessment::Behavior(assessment))
                    if assessment.disposition().is_none()) =>
            {
                incomplete_status(&report.status)
            }
            Assessment if report.assessment.is_some() => StageStatus::Complete,
            _ if charge.is_none() => StageStatus::Unstarted,
            _ => incomplete_status(&report.status),
        };
        Stage {
            name: stage_name(stage),
            status,
            work: charge.and_then(|row| row.charged).map(WorkUnits),
        }
    })
    .collect()
}

fn replay_status(
    report: &ContrastReport,
    side: &ContrastSide,
    stage: ContrastStage,
) -> StageStatus {
    if side.trace.is_some() {
        StageStatus::Verified
    } else if report.stages.iter().any(|row| row.stage == stage) {
        incomplete_status(&report.status)
    } else if side
        .check
        .as_ref()
        .and_then(|check| check.result.as_ref().ok())
        .is_some_and(|result| result.outcome == Outcome::Holds)
    {
        StageStatus::NotApplicable
    } else {
        StageStatus::Unstarted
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
