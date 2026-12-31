use std::io::{self, Write};

use model_workbench::{
    Diagnostic, DiagnosticKind, WorkUnits, inspect_reduced_safety_with_analysis_limit,
    wire::reduction_decision,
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
        Ok(result) => (result.work, reduction_decision(&result.decision)?),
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
            if omitted_state.is_empty() && report.request.classes.is_empty() {
                writeln!(
                    out,
                    "This plan keeps every state variable and uses no symmetry classes. Try ordinary checking first."
                )?;
            }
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
        "(no variables)".into()
    } else {
        values.join(", ")
    }
}
