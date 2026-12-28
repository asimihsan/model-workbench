//! Publish replayable artifacts from a completed check.

use std::path::Path;

use model_workbench::{
    CheckReport, Diagnostic, QueryDescription, SolverCheckReport, SolverEvidence,
    encode_solver_instance, encode_trace,
};
pub(super) use model_workbench_protocol::check::v2::ArtifactPublication as Publication;

use super::diagnostic;
use crate::{files, result_json};

pub(super) type Export = Result<Option<String>, Diagnostic>;

pub(super) fn publication(export: &Export) -> Publication<'_> {
    match export {
        Ok(Some(sha256)) => Publication::Saved {
            sha256: sha256.as_str().into(),
        },
        Ok(None) => Publication::Unavailable,
        Err(diagnostic_error) => Publication::Failed {
            diagnostic: diagnostic(diagnostic_error),
        },
    }
}

pub(super) fn trace(path: &Path, report: Option<&SolverCheckReport>) -> Export {
    let Some(report) = trace_report(report) else {
        return Ok(None);
    };
    publish(path, encode_trace(report)?)
}

pub(super) fn batch_trace(
    directory: &Path,
    query: &QueryDescription,
    report: Option<&SolverCheckReport>,
) -> Export {
    let Some(report) = trace_report(report) else {
        return Ok(None);
    };
    let filename = format!("{}-{}.trace.json", query.scenario, query.property);
    let bytes = encode_trace(report)?;
    files::replace(&directory.join(filename), &bytes)?;
    Ok(Some(result_json::sha256(&bytes)))
}

fn trace_report(report: Option<&SolverCheckReport>) -> Option<&CheckReport> {
    let SolverEvidence::Exhaustive(report) = &report?.evidence else {
        return None;
    };
    report.witness.as_ref().map(|_| report.as_ref())
}

pub(super) fn configuration(path: &Path, report: Option<&SolverCheckReport>) -> Export {
    let Some(report) = report.filter(|report| report.instance().is_some()) else {
        return Ok(None);
    };
    publish(path, encode_solver_instance(report)?)
}

fn publish(path: &Path, bytes: Vec<u8>) -> Export {
    files::publish(path, &bytes)?;
    Ok(Some(result_json::sha256(&bytes)))
}
