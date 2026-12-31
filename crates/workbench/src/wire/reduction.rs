//! The CLI and browser use one reduction-plan decision contract.
use crate::{
    Diagnostic, DiagnosticKind, Document, ProjectionCutoff, ReductionDecision, ReductionDecline,
    WorkUnits, inspect_reduced_safety_with_analysis_limit,
};
use model_workbench_protocol::{check::v2::Engine, reduction_plan as wire};
use serde_json::Value;

pub(super) fn inspect(
    document: &Document,
    request: wire::Request<'static>,
) -> Result<Value, Diagnostic> {
    let plan = with_groups(&request, |groups| {
        inspect_reduced_safety_with_analysis_limit(
            document,
            &request.scenario,
            &request.property,
            groups,
            request.work_limit.0,
            request.analysis_work_limit.map(|limit| limit.0),
        )
    })?;
    let report = wire::Report {
        schema: wire::Schema::V1,
        engine: Engine {
            version: env!("CARGO_PKG_VERSION").into(),
            revision: option_env!("MODEL_WORKBENCH_REVISION").map(Into::into),
        },
        source_sha256: Some(document.source_sha256().into()),
        request,
        decision: reduction_decision(&plan.decision)?,
        work: WorkUnits(plan.work),
    };
    let mut bytes = super::Capped::<{ wire::REPORT_BYTE_LIMIT }>(Vec::new());
    serde_json::to_writer(&mut bytes, &report).map_err(|_| {
        Diagnostic::new(
            DiagnosticKind::Cutoff,
            "reduction plan exceeds its byte limit",
        )
    })?;
    serde_json::from_slice(&bytes.0).map_err(|_| {
        Diagnostic::new(
            DiagnosticKind::Evaluation,
            "invalid serialized reduction plan",
        )
    })
}

/// Translate a certified planning outcome without claiming a traversal verdict.
pub fn reduction_decision(decision: &ReductionDecision) -> Result<wire::Decision<'_>, Diagnostic> {
    Ok(match decision {
        ReductionDecision::Ready {
            required_state,
            omitted_state,
        } => wire::Decision::Ready {
            required_state: required_state.clone(),
            omitted_state: omitted_state.clone(),
        },
        ReductionDecision::Declined { reason, detail } => wire::Decision::Declined {
            reason: wire_decline(*reason),
            detail: detail.as_ref().map(|error| error.message.as_str().into()),
        },
        ReductionDecision::Cutoff(ProjectionCutoff::Planning) => wire::Decision::Cutoff {
            phase: wire::Phase::Planning,
        },
        ReductionDecision::Cutoff(ProjectionCutoff::DependencyAnalysis) => wire::Decision::Cutoff {
            phase: wire::Phase::DependencyAnalysis,
        },
        ReductionDecision::Cutoff(_) => {
            return Err(Diagnostic {
                kind: DiagnosticKind::Evaluation,
                message: "reduction inspection returned a traversal phase".into(),
                span: None,
            });
        }
        ReductionDecision::NoAdmissibleConfiguration => wire::Decision::NoAdmissibleConfiguration,
        ReductionDecision::Error(error) => wire::Decision::Error {
            diagnostic: super::comparison::diagnostic(error),
        },
    })
}

fn wire_decline(reason: ReductionDecline) -> wire::Decline {
    match reason {
        ReductionDecline::ObservationMode => wire::Decline::ObservationMode,
        ReductionDecline::QueryKind => wire::Decline::QueryKind,
        ReductionDecline::FixedConfiguration => wire::Decline::FixedConfiguration,
        ReductionDecline::TransitionForm => wire::Decline::TransitionForm,
        ReductionDecline::DependencyFootprint => wire::Decline::DependencyFootprint,
        ReductionDecline::ArgumentLayout => wire::Decline::ArgumentLayout,
        ReductionDecline::SymmetryClass => wire::Decline::SymmetryClass,
        ReductionDecline::SymmetryLayout => wire::Decline::SymmetryLayout,
        ReductionDecline::SymmetryLift => wire::Decline::SymmetryLift,
        ReductionDecline::SymmetryCertificate => wire::Decline::SymmetryCertificate,
    }
}

pub(super) fn with_groups<R>(
    request: &wire::Request<'_>,
    run: impl FnOnce(&[(&str, &[&str])]) -> Result<R, Diagnostic>,
) -> Result<R, Diagnostic> {
    // Bound allocation of the planner's borrowed class tables even for
    // non-invariants, where analysis would decline before checking classes.
    if request.classes.len() > 16 || request.classes.iter().any(|group| group.members.len() > 17) {
        return Err(super::bad(
            "reduction supports up to 16 classes of at most 17 members",
        ));
    }
    let members: Vec<Vec<_>> = request
        .classes
        .iter()
        .map(|class| class.members.iter().map(|member| member.as_ref()).collect())
        .collect();
    let groups: Vec<_> = request
        .classes
        .iter()
        .zip(&members)
        .map(|(class, values)| (class.sort.as_ref(), values.as_slice()))
        .collect();
    run(&groups)
}
