use std::{borrow::Cow, io::Write};

use model_workbench::{
    ContrastAssessment, ContrastMode, ContrastOrigin, ContrastReport, ContrastSide, ContrastStage,
    ContrastStatus, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Instance, Outcome,
};
use model_workbench_protocol::{
    WorkUnits,
    contrast::v1::{self as wire, Stage, StageStatus},
};
use serde_json::Value;

use super::{Request, publication::Publication, stage_name};
use crate::{check::versioned, output_error, result_json};
use model_workbench::wire::{contrast_assumptions, contrast_evidence};

pub(super) fn document(
    request: &Request,
    source_sha256: Option<String>,
    original_sha256: Option<String>,
    instance: Option<&Instance>,
    result: Result<&ContrastReport, &Diagnostic>,
    publication: &Publication,
    diagram: Option<wire::DiagramPublication<'_>>,
) -> Value {
    serde_json::to_value(typed(
        request,
        source_sha256,
        original_sha256,
        instance,
        result,
        publication,
        diagram,
    ))
    .expect("serialize the contrast wire report")
}

pub(super) fn typed<'a>(
    request: &'a Request,
    source_sha256: Option<String>,
    original_sha256: Option<String>,
    instance: Option<&'a Instance>,
    result: Result<&'a ContrastReport, &'a Diagnostic>,
    publication: &'a Publication,
    diagram: Option<wire::DiagramPublication<'a>>,
) -> wire::Report<'a> {
    let (status, diagnostic) = match result {
        Ok(report) => match &report.status {
            ContrastStatus::Complete => (wire::ReportStatus::Complete, None),
            ContrastStatus::Cutoff(error) => (wire::ReportStatus::Cutoff, error.as_ref()),
            ContrastStatus::Error(error) => (wire::ReportStatus::Error, Some(error)),
        },
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            (wire::ReportStatus::Cutoff, Some(error))
        }
        Err(error) => (wire::ReportStatus::Error, Some(error)),
    };
    let report = result.ok();
    let mode = match request.mode {
        ContrastMode::Fairness => wire::Mode::Fairness,
        ContrastMode::Behavior => wire::Mode::Behavior,
    };
    let baseline_origin = report.map_or_else(
        || {
            if request.baseline_trace.is_some() {
                ContrastOrigin::Supplied
            } else {
                ContrastOrigin::Generated
            }
        },
        |report| report.baseline.origin,
    );
    wire::Report {
        schema: wire::Schema::ContrastV1,
        engine: versioned::engine(),
        source_sha256: source_sha256.map(Cow::Owned),
        request: wire::Request {
            mode,
            property: request.property.as_str().into(),
            baseline: request.baseline.as_str().into(),
            alternative: request.alternative.as_str().into(),
            instance: instance.map(Cow::Borrowed),
            instance_requested: request.instance.is_some(),
            baseline_origin: origin(baseline_origin),
            work_limit: WorkUnits(report.map_or_else(
                || request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
                |r| r.work_limit,
            )),
            trace_publication_requested: publication.requested,
            derived_source: request.ad_hoc.then_some(wire::AdHoc {
                ad_hoc: true,
                baseline_source_sha256: original_sha256.map(Cow::Owned),
            }),
            observables: Cow::Borrowed(&request.observables),
        },
        status,
        diagnostic: diagnostic.map(versioned::diagnostic),
        work: WorkUnits(report.map_or(0, |report| report.work)),
        work_is_lower_bound: report
            .is_some_and(|report| report.stages.iter().any(|stage| stage.charged.is_none())),
        stages: report.map(stages).unwrap_or_default(),
        baseline: report.map(|report| {
            side(
                report,
                &report.baseline,
                ContrastStage::BaselineReplay,
                trace_publication(publication.requested, &publication.baseline),
            )
        }),
        alternative: report.map(|report| {
            side(
                report,
                &report.alternative,
                ContrastStage::AlternativeReplay,
                trace_publication(publication.requested, &publication.alternative),
            )
        }),
        input_changes: report.and_then(input_changes),
        assessment: report.map(contrast_evidence),
        diagram,
    }
}

pub(super) fn write(mut out: impl Write, document: &Value) -> Result<(), Diagnostic> {
    serde_json::to_writer(&mut out, document).map_err(|error| output_error(error.into()))?;
    writeln!(out).map_err(output_error)
}

fn input_changes(report: &ContrastReport) -> Option<wire::InputChanges<'_>> {
    let fairness = report
        .fairness_changes
        .as_ref()
        .map(|changes| wire::FairnessChanges {
            added: Cow::Borrowed(&changes.added),
            removed: Cow::Borrowed(&changes.removed),
        });
    let bindings = (report.mode == ContrastMode::Behavior).then(|| {
        report
            .binding_changes
            .iter()
            .map(|change| wire::BindingChange {
                name: change.name.as_str().into(),
                baseline: Cow::Borrowed(&change.baseline),
                alternative: Cow::Borrowed(&change.alternative),
            })
            .collect()
    });
    if fairness.is_none() && bindings.is_none() {
        return None;
    }
    let transition_system = if report.binding_changes.is_empty() {
        wire::TransitionSystem::Identical
    } else {
        wire::TransitionSystem::MayDiffer
    };
    Some(wire::InputChanges {
        transition_system,
        bindings,
        fairness,
    })
}

fn origin(origin: ContrastOrigin) -> wire::Origin {
    match origin {
        ContrastOrigin::Generated => wire::Origin::Search,
        ContrastOrigin::Supplied => wire::Origin::Supplied,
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

fn trace_publication(
    requested: bool,
    saved: &Result<Option<result_json::SavedTrace>, Diagnostic>,
) -> wire::TracePublication<'_> {
    match saved {
        Ok(Some(trace)) => wire::TracePublication::Saved {
            name: trace.name.as_str().into(),
            sha256: trace
                .sha256
                .as_deref()
                .expect("verified contrast trace digest")
                .into(),
        },
        Ok(None) if requested => wire::TracePublication::Unavailable {},
        Ok(None) => wire::TracePublication::NotRequested {},
        Err(error) => wire::TracePublication::Failed {
            diagnostic: versioned::diagnostic(error),
        },
    }
}

fn side<'a>(
    report: &ContrastReport,
    side: &'a ContrastSide,
    replay_stage: ContrastStage,
    publication: wire::TracePublication<'a>,
) -> wire::Side<'a> {
    let check = side.check.as_ref();
    let state = if let Some(trace) = &side.trace {
        let evidence = trace.replay();
        wire::ReplayState::Verified {
            sha256: result_json::sha256(trace.bytes()).into(),
            work: WorkUnits(evidence.work),
            lasso: evidence.lasso.as_ref().map(Cow::Borrowed),
            calls: evidence.witness.steps.len(),
        }
    } else {
        match replay_status(report, side, replay_stage) {
            StageStatus::Cutoff => wire::ReplayState::Cutoff {},
            StageStatus::Error => wire::ReplayState::Error {},
            StageStatus::NotApplicable => wire::ReplayState::NotApplicable {},
            StageStatus::Unstarted => wire::ReplayState::Unstarted {},
            StageStatus::Complete | StageStatus::Verified => {
                unreachable!("a verified replay requires a trace")
            }
        }
    };
    wire::Side {
        scenario: side.scenario.as_str().into(),
        origin: origin(side.origin),
        search_status: checked_status(side),
        result: check
            .and_then(|check| check.result.as_ref().ok())
            .map(result_json::embedded_report),
        diagnostic: check
            .and_then(|check| check.result.as_ref().err())
            .map(versioned::diagnostic),
        trigger_coverage: check
            .map(|check| crate::quality::trigger_coverage(&check.trigger_coverage)),
        replay: wire::Replay { state, publication },
        assumptions: side.assumptions.as_ref().map(contrast_assumptions),
    }
}
