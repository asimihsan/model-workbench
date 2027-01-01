//! JSON evidence shared by native and browser contrast consumers.
use crate::{BehaviorAssessment, ContrastReport, ContrastStatus, FairnessKind};
use model_workbench_protocol::wire::WireDiagnostic;
use std::borrow::Cow;

use model_workbench_protocol::wire::contrast::{
    ContrastArguments, ContrastKind, ContrastReplay, ContrastReport as WireReport,
    ContrastSide as WireSide, SearchResult,
};
use model_workbench_protocol::{
    WorkUnits,
    check::v2::Span,
    contrast::v1::{
        AssumptionGroup, Assumptions, FairnessChanges, Mode, Obligation, Origin, ReportStatus,
        StageStatus, Strength,
    },
};
use serde_json::Value;

mod assessment;
mod step;
pub use assessment::contrast_evidence;

const INLINE_TRACE_LIMIT: usize = 1024 * 1024;

/// Canonical encoding of the typed contrast report after borrowed evidence
/// is projected from the analysis.
#[derive(serde::Serialize)]
#[serde(transparent)]
pub(super) struct ContrastResult(Value);

pub(super) fn execute(
    session: &mut super::Session,
    request: ContrastArguments<'_>,
) -> Result<ContrastResult, crate::Diagnostic> {
    let ContrastArguments {
        source,
        mode,
        property,
        baseline,
        alternative,
        instance,
        baseline_trace,
        observables,
        state,
        work_limit,
    } = request;
    let document = session.document(&source)?;
    let instance = instance
        .map(|json| crate::decode_instance(document, json.as_bytes()))
        .transpose()?;
    let options = &crate::ContrastOptions {
        work_limit: work_limit.map(|limit| limit.0),
        instance: instance.as_ref(),
        baseline_trace: baseline_trace.as_deref().map(str::as_bytes),
        observables: &observables,
    };
    let report = match mode {
        Mode::Fairness => crate::assess_fairness_contrast_with_options(
            document,
            &property,
            &baseline,
            &alternative,
            options,
        ),
        Mode::Behavior => crate::contrast::assess_behavior_contrast_at(
            document,
            &property,
            &baseline,
            &alternative,
            options,
            state.map(|index| index as usize),
        ),
    }?;
    let (status, diagnostic) = match &report.status {
        ContrastStatus::Complete => (ReportStatus::Complete, None),
        ContrastStatus::Cutoff(diagnostic) => (ReportStatus::Cutoff, diagnostic.clone()),
        ContrastStatus::Error(diagnostic) => (ReportStatus::Error, Some(diagnostic.clone())),
    };
    let evidence = WireReport {
        kind: ContrastKind::Contrast,
        mode,
        source_sha256: &report.source_sha256,
        property: &report.property,
        status,
        diagnostic: diagnostic.map(WireDiagnostic::from),
        work: WorkUnits(report.work),
        work_limit: WorkUnits(report.work_limit),
        work_is_lower_bound: report.stages.iter().any(|stage| stage.charged.is_none()),
        instance: report.instance.as_ref(),
        baseline: side(&report.baseline),
        alternative: side(&report.alternative),
        binding_changes: &report.binding_changes,
        fairness_changes: report
            .fairness_changes
            .as_ref()
            .map(|changes| FairnessChanges {
                added: Cow::Borrowed(&changes.added),
                removed: Cow::Borrowed(&changes.removed),
            }),
        assessment: contrast_evidence(&report),
        selected_state: state.map(|index| step::encode(&report, index as usize)),
        observables: options.observables,
    };
    serde_json::to_value(evidence)
        .map(ContrastResult)
        .map_err(|error| {
            crate::Diagnostic::new(
                crate::DiagnosticKind::Evaluation,
                format!("encode contrast reply: {error}"),
            )
        })
}

fn side(side: &crate::ContrastSide) -> WireSide<'_> {
    let origin = match side.origin {
        crate::ContrastOrigin::Generated => Origin::Search,
        crate::ContrastOrigin::Supplied => Origin::Supplied,
    };
    let (search_status, result, diagnostic) = match side.check.as_ref().map(|check| &check.result) {
        None if origin == Origin::Supplied => (StageStatus::NotApplicable, None, None),
        None => (StageStatus::Unstarted, None, None),
        Some(Ok(report)) => (
            if report.outcome == crate::Outcome::Cutoff {
                StageStatus::Cutoff
            } else {
                StageStatus::Complete
            },
            Some(SearchResult {
                outcome: super::ordinary::outcome(report.outcome),
                selection: &report.selection,
                stats: report.stats.into(),
            }),
            None,
        ),
        Some(Err(error)) => (
            if error.kind == crate::DiagnosticKind::Cutoff {
                StageStatus::Cutoff
            } else {
                StageStatus::Error
            },
            None,
            Some(WireDiagnostic::from(error.clone())),
        ),
    };
    WireSide {
        scenario: &side.scenario,
        origin,
        search_status,
        result,
        diagnostic,
        assumptions: side.assumptions.as_ref().map(contrast_assumptions),
        replay: side.trace.as_ref().map(|trace| {
            let bytes = trace.bytes();
            let replay = trace.replay();
            let trace_omitted = bytes.len() > INLINE_TRACE_LIMIT;
            ContrastReplay::Verified {
                work: WorkUnits(replay.work),
                calls: replay.witness.steps.len(),
                lasso: replay.lasso.as_ref(),
                trace_omitted,
                trace: (!trace_omitted)
                    .then(|| std::str::from_utf8(bytes).expect("trace JSON is UTF-8")),
            }
        }),
    }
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
    match incomplete_stage(status) {
        StageStatus::Cutoff => "cutoff",
        StageStatus::Error => "error",
        _ => unreachable!("incomplete contrast stage status"),
    }
}

fn incomplete_stage(status: &ContrastStatus) -> StageStatus {
    match status {
        ContrastStatus::Complete => unreachable!("incomplete attempted stage in complete report"),
        ContrastStatus::Cutoff(_) => StageStatus::Cutoff,
        ContrastStatus::Error(_) => StageStatus::Error,
    }
}

pub(super) fn fairness_strength(kind: FairnessKind) -> Strength {
    match kind {
        FairnessKind::Weak => Strength::Weak,
        FairnessKind::Strong => Strength::Strong,
    }
}

pub fn behavior_status(assessment: &BehaviorAssessment) -> (&'static str, Option<&'static str>) {
    (assessment.path.status().as_str(), assessment.disposition())
}

pub fn contrast_assessment(report: &ContrastReport) -> Value {
    serde_json::to_value(contrast_evidence(report)).expect("serialize the contrast assessment")
}

impl super::Session {
    /// Validate the tool's compact observation evidence before presenting it.
    pub fn matches_observations(&self, names: &str, assessment: &str, calls: Option<u32>) -> bool {
        use model_workbench_protocol::contrast::v1::Assessment;
        if names.len() > super::WIRE_BYTE_LIMIT || assessment.len() > super::WIRE_BYTE_LIMIT {
            return false;
        }
        let Ok(names) = serde_json::from_str::<Vec<String>>(names) else {
            return false;
        };
        serde_json::from_str::<Assessment<'_>>(assessment)
            .is_ok_and(|result| result.matches_observations(&names, calls.map(|n| n as usize)))
    }
}
