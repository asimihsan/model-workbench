use std::io::{self, Write};

use model_workbench::{
    Diagnostic, DiagnosticKind, ProjectionCutoff, ReductionDecision, ReductionDecline, WorkUnits,
    inspect_reduced_safety_with_analysis_limit,
};
use model_workbench_protocol::{reduced_safety::AtomClass, reduction_plan as wire};

use crate::{
    check::{reduced::with_class_refs, versioned},
    output_error, result_json,
};

use super::{Request, write_json};

pub(super) fn run(
    out: &mut impl Write,
    request: &Request,
    classes: &[(String, Vec<String>)],
    analysis_work_limit: Option<u64>,
) -> Result<u8, Diagnostic> {
    let mut digest = None;
    let result = result_json::source(&request.model, Some(&mut digest)).and_then(|document| {
        with_class_refs(classes, |groups| {
            inspect_reduced_safety_with_analysis_limit(
                &document,
                &request.scenario,
                &request.property,
                groups,
                request.allowance,
                analysis_work_limit,
            )
        })
    });
    let (work, decision) = match &result {
        Ok(result) => (result.work, wire_decision(&result.decision)?),
        Err(error) => (
            0,
            wire::Decision::Error {
                diagnostic: versioned::diagnostic(error),
            },
        ),
    };
    let report = wire::Report {
        schema: wire::Schema::V1,
        engine: versioned::engine(),
        source_sha256: digest.as_deref().map(Into::into),
        request: wire::Request {
            scenario: request.scenario.as_str().into(),
            property: request.property.as_str().into(),
            work_limit: WorkUnits(request.allowance),
            analysis_work_limit: analysis_work_limit.map(WorkUnits),
            classes: classes
                .iter()
                .map(|(sort, members)| AtomClass {
                    sort: sort.as_str().into(),
                    members: members.iter().map(|name| name.as_str().into()).collect(),
                })
                .collect(),
        },
        decision,
        work: WorkUnits(work),
    };
    if request.json {
        write_json(out, &report)?;
    } else {
        render(out, &report).map_err(output_error)?;
    }
    Ok(match report.decision {
        wire::Decision::Ready { .. } => 0,
        wire::Decision::Cutoff { .. } => 3,
        wire::Decision::Error { diagnostic } if diagnostic.kind == DiagnosticKind::Cutoff => 3,
        _ => 2,
    })
}

fn wire_decision(decision: &ReductionDecision) -> Result<wire::Decision<'_>, Diagnostic> {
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
            diagnostic: versioned::diagnostic(error),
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

fn render(out: &mut impl Write, report: &wire::Report<'_>) -> io::Result<()> {
    writeln!(
        out,
        "{} in {}",
        report.request.property, report.request.scenario
    )?;
    match &report.decision {
        wire::Decision::Ready {
            required_state,
            omitted_state,
        } => {
            writeln!(
                out,
                "Reduced search can start for this model, scenario, and property."
            )?;
            write!(
                out,
                "Check flags: --reduce-safety --work-limit {}",
                report.request.work_limit.0
            )?;
            if let Some(cap) = report.request.analysis_work_limit {
                write!(out, " --analysis-work-limit {}", cap.0)?;
            }
            for class in &report.request.classes {
                write!(
                    out,
                    " --symmetry-class {}={}",
                    class.sort,
                    class.members.join(",")
                )?;
            }
            writeln!(out)?;
            writeln!(out, "Required state: {}", names(required_state))?;
            writeln!(out, "Omitted state: {}", names(omitted_state))?;
            for class in &report.request.classes {
                writeln!(
                    out,
                    "Certified class {}={}",
                    class.sort,
                    class.members.join(",")
                )?;
            }
        }
        wire::Decision::Declined { reason, detail } => {
            writeln!(out, "Reduction declined: {}", reason.description())?;
            if let Some(detail) = detail {
                writeln!(out, "{detail}")?;
            }
        }
        wire::Decision::Cutoff { phase } => {
            let phase = match phase {
                wire::Phase::Planning => "planning",
                wire::Phase::DependencyAnalysis => "dependency analysis",
            };
            writeln!(out, "Reduction inspection reached a limit during {phase}.")?;
        }
        wire::Decision::NoAdmissibleConfiguration => {
            writeln!(out, "The fixed bindings fail a model fact.")?
        }
        wire::Decision::Error { diagnostic } => writeln!(out, "{}", diagnostic.message)?,
    }
    if let Some(cap) = report.request.analysis_work_limit {
        writeln!(out, "Dependency analysis limit {}", cap.0)?;
    }
    writeln!(
        out,
        "Planning work {} of {}",
        report.work.0, report.request.work_limit.0
    )
}

fn names(values: &[String]) -> String {
    if values.is_empty() {
        "none".into()
    } else {
        values.join(", ")
    }
}
