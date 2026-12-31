//! Preserve the quality wire format while converting engine diagnostics and observations.
use model_workbench as engine;
use model_workbench_protocol::{
    WorkUnits,
    quality::v3::{DiagnosticKind, Judgement, ReportDiagnostic, Selection, SourceRange, Verdict},
};

pub(super) fn selection(value: &engine::SelectionInfo) -> Selection {
    Selection {
        model: value.model.clone(),
        scenario: value.scenario.clone(),
        property: value.property.clone(),
        scope: value.scope.clone(),
        bindings: value.bindings.clone(),
    }
}

pub(super) fn diagnostic(error: &engine::Diagnostic) -> ReportDiagnostic {
    use engine::DiagnosticKind as Kind;
    let kind = match error.kind {
        Kind::Input => DiagnosticKind::Input,
        Kind::Unsupported => DiagnosticKind::Unsupported,
        Kind::Evaluation => DiagnosticKind::Evaluation,
        Kind::Cutoff => DiagnosticKind::Cutoff,
        Kind::NoInstance => DiagnosticKind::NoInstance,
        Kind::NoInitialState => DiagnosticKind::NoInitialState,
        Kind::InvalidReplay => DiagnosticKind::InvalidReplay,
    };
    ReportDiagnostic {
        kind,
        message: error.message.clone(),
        span: error.span.as_ref().map(|span| SourceRange {
            start: WorkUnits(span.start as u64),
            end: WorkUnits(span.end as u64),
        }),
    }
}

pub(super) fn judgement(value: engine::Judgement) -> Judgement {
    match value {
        engine::Judgement::Met => Judgement::Met,
        engine::Judgement::Unmet => Judgement::Unmet,
        engine::Judgement::Unresolved => Judgement::Unresolved,
    }
}

pub(super) fn verdict(value: engine::Outcome) -> Verdict {
    use engine::Outcome;
    match value {
        Outcome::Holds => Verdict::Holds,
        Outcome::Found => Verdict::Found,
        Outcome::Violation => Verdict::Violation,
        Outcome::Unreachable => Verdict::Unreachable,
        Outcome::InstanceFound => Verdict::InstanceFound,
        Outcome::InstanceNotFound => Verdict::InstanceNotFound,
        Outcome::Cutoff => Verdict::Cutoff,
    }
}

pub(crate) use model_workbench::wire::trigger_coverage;
