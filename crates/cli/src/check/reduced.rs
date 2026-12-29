//! Opt-in certified reduction of a declared fixed-scenario state invariant.

use std::{io::Write, path::PathBuf};

use model_workbench::{DEFAULT_WORK_LIMIT, Diagnostic, ProjectionCutoff, check_reduced_safety};

use crate::{args::input, exit::Status, files, output_error, render};

use super::trace_output;

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) scenario: String,
    pub(crate) property: String,
    pub(crate) work_limit: Option<u64>,
    pub(crate) classes: Vec<(String, Vec<String>)>,
    pub(crate) trace: Option<PathBuf>,
    pub(crate) replace_trace: bool,
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let doc = files::source(&request.model)?;
    if request.replace_trace
        && let Some(path) = request.trace.as_deref()
    {
        trace_output::check_aliases(path, [request.model.as_path()])?;
    }
    let members = request
        .classes
        .iter()
        .map(|(sort, members)| {
            (
                sort.as_str(),
                members.iter().map(String::as_str).collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
    let classes = members
        .iter()
        .map(|(sort, members)| (*sort, members.as_slice()))
        .collect::<Vec<_>>();
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let report = check_reduced_safety(
        &doc,
        &request.scenario,
        &request.property,
        &classes,
        limit,
        request.trace.is_some(),
    )?;
    let outcome = report.outcome()?;
    let stats = &report.projection.stats;
    writeln!(
        out,
        "{} in {}: {}",
        request.property,
        request.scenario,
        render::verdict(outcome)
    )
    .map_err(output_error)?;
    let method = if classes.is_empty() {
        "dependency projection"
    } else {
        "dependency projection and ordered symmetry"
    };
    writeln!(out, "Reduced safety search ({method})").map_err(output_error)?;
    writeln!(
        out,
        "Representatives: {}. Generated named edges: {}.",
        stats.states, stats.named_edges
    )
    .map_err(output_error)?;
    writeln!(
        out,
        "Work: {} of {limit} (analysis {}, concrete replay {}).",
        stats.work, report.projection.analysis_work, report.projection.replay_work
    )
    .map_err(output_error)?;
    if let Some(cutoff) = report.projection.cutoff {
        let reason = match cutoff {
            ProjectionCutoff::Planning => "resource limit during planning",
            ProjectionCutoff::DependencyAnalysis => "dependency analysis limit",
            ProjectionCutoff::Traversal => "work limit during traversal",
            ProjectionCutoff::Retention => "representative retention limit",
            ProjectionCutoff::Replay => "work limit during concrete replay",
        };
        writeln!(out, "Stopped at {reason}.").map_err(output_error)?;
    }
    let judgement = report.expectation.map(|expected| expected.judge(outcome));
    if let (Some(expected), Some(judgement)) = (report.expectation, judgement) {
        writeln!(
            out,
            "Expected {} ({}).",
            expected.word(),
            render::judgement(judgement)
        )
        .map_err(output_error)?;
    }
    if let Some(path) = request.trace.as_deref() {
        match report.trace {
            Some(Ok(bytes)) => {
                trace_output::publish(
                    path,
                    &bytes,
                    request.replace_trace,
                    [request.model.as_path()],
                )?;
            }
            Some(Err(error)) => {
                // A completed check with failed evidence publication uses
                // the same error status as the versioned ordinary check.
                crate::note(&format!("trace encoding failed: {error}"));
                return Ok(2);
            }
            None => trace_output::note_existing(path),
        }
    }
    Ok(Status::from_verdict(outcome, judgement).code())
}

pub(crate) fn class(value: &str) -> Result<(String, Vec<String>), Diagnostic> {
    let (sort, names) = value
        .split_once('=')
        .ok_or_else(|| input("--symmetry-class requires SORT=MEMBER,MEMBER"))?;
    let members = names.split(',').map(str::to_owned).collect::<Vec<_>>();
    if sort.is_empty() || members.len() < 2 || members.iter().any(String::is_empty) {
        return Err(input(
            "--symmetry-class requires SORT and at least two nonempty members",
        ));
    }
    Ok((sort.to_owned(), members))
}
