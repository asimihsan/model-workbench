use std::{io::Write, path::Path};

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, FairnessRelaxation, FairnessTrace, Outcome,
    RelaxationEvent, RelaxationReplay, RelaxationResult, decode_instance,
    visit_fairness_relaxations,
};

use super::Request;
use crate::{args::input, files, output_error, render};

const INSPECTION_WORK_LIMIT: u64 = DEFAULT_WORK_LIMIT;

pub(super) fn run(
    out: &mut impl Write,
    request: &Request,
    scenario: &str,
) -> Result<u8, Diagnostic> {
    let source = files::source_bytes(&request.model)?;
    let document = files::prepare_source(&request.model, &source)?;
    let pin = request
        .instance
        .as_deref()
        .map(|path| decode_instance(&document, &files::instance(path)?))
        .transpose()?;
    let property = &request.property;
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let mut publication_failed = false;
    let mut baseline_holds = false;
    let mut errors = false;
    let summary = visit_fairness_relaxations(
        &document,
        scenario,
        property,
        pin.as_ref(),
        INSPECTION_WORK_LIMIT,
        limit,
        |event| {
            let (ordinal, change, work, result) = match event {
                RelaxationEvent::Inspection(baseline) => {
                    let labeled = baseline
                        .groups
                        .iter()
                        .filter(|group| group.label().is_some())
                        .count();
                    let unlabeled = baseline.groups.len() - labeled;
                    if let Some(directory) = &request.trace_dir {
                        std::fs::create_dir_all(directory).map_err(|error| {
                            input(format!("cannot create {}: {error}", directory.display()))
                        })?;
                    }
                    writeln!(
                        out,
                        "scenario={scenario} property={property} combinations=untested labeled_assumptions={labeled} unlabeled_untested={unlabeled} inspection_work={} inspection_work_limit={INSPECTION_WORK_LIMIT}",
                        baseline.work,
                    )
                    .map_err(output_error)?;
                    return Ok(());
                }
                RelaxationEvent::Row {
                    ordinal,
                    change,
                    work,
                    result,
                } => (ordinal, change, work, result),
            };
            write!(out, "row={ordinal:02}").map_err(output_error)?;
            if let Some(change) = change {
                let operation = match change.operation {
                    FairnessRelaxation::Drop => "drop",
                    FairnessRelaxation::Weaken => "weaken",
                };
                write!(
                    out,
                    " operation={operation} label={} unchanged_grounded_obligations={}",
                    change.label, change.unchanged,
                )
                .map_err(output_error)?;
            } else {
                write!(out, " operation=baseline").map_err(output_error)?;
            }
            let (outcome, coverage, replay, source) = match result {
                RelaxationResult::Unstarted => {
                    return writeln!(out, " verdict=unstarted").map_err(output_error);
                }
                RelaxationResult::Failed(error) => {
                    errors |= error.kind != DiagnosticKind::Cutoff;
                    return write_diagnostic(out, work, error);
                }
                RelaxationResult::Checked {
                    outcome,
                    coverage,
                    replay,
                    source,
                } => (outcome, coverage, replay, source),
            };
            write!(
                out,
                " verdict={} work={} triggers={}",
                render::verdict(outcome),
                work,
                super::trigger_status(coverage),
            )
            .map_err(output_error)?;
            if change.is_none() {
                baseline_holds = outcome == Outcome::Holds;
            }
            if let Some(replay) = replay {
                if change.is_some() && baseline_holds {
                    write!(out, " single_relaxation=violates_from_holding_baseline")
                        .map_err(output_error)?;
                }
                match replay {
                    RelaxationReplay::Verified(FairnessTrace { bytes: trace, .. }) => {
                        write!(out, " evidence=replayed").map_err(output_error)?;
                        if let Some(directory) = &request.trace_dir
                            && let Err(error) =
                                publish(out, directory, ordinal, source.as_bytes(), &trace)
                        {
                            errors = true;
                            publication_failed = true;
                            write!(out, " publication_error={error}").map_err(output_error)?;
                        }
                    }
                    RelaxationReplay::Unstarted => {
                        write!(out, " evidence=unstarted").map_err(output_error)?
                    }
                    RelaxationReplay::Failed(error) => {
                        let cutoff = error.kind == DiagnosticKind::Cutoff;
                        let status = if cutoff { "cutoff" } else { "error" };
                        errors |= !cutoff;
                        write!(out, " evidence={status} detail={error}").map_err(output_error)?;
                    }
                }
            }
            writeln!(out).map_err(output_error)
        },
    )?;
    let check_work = summary.check_work;
    let comparison_partial = summary.comparison_partial;
    let comparison = if comparison_partial {
        "partial"
    } else {
        "complete"
    };
    let evidence_status = if publication_failed || summary.replay_incomplete {
        "partial"
    } else {
        "complete"
    };
    writeln!(
        out,
        "comparison={comparison} evidence={evidence_status} check_work={check_work} verified_replay_work={} work_limit={limit} budget_remaining={}",
        summary.verified_replay_work, summary.remaining,
    )
    .map_err(output_error)?;
    Ok(if errors {
        2
    } else if comparison_partial || publication_failed || summary.replay_incomplete {
        3
    } else {
        u8::from(!baseline_holds)
    })
}

fn write_diagnostic(out: &mut impl Write, work: u64, error: &Diagnostic) -> Result<(), Diagnostic> {
    let verdict = if error.kind == DiagnosticKind::Cutoff {
        "cutoff"
    } else {
        "error"
    };
    writeln!(out, " verdict={verdict} work={work} detail={error}").map_err(output_error)
}

fn publish(
    out: &mut impl Write,
    directory: &Path,
    ordinal: usize,
    source: &[u8],
    trace: &[u8],
) -> Result<(), Diagnostic> {
    let model_path = directory.join(format!("{ordinal:02}.model"));
    let trace_path = directory.join(format!("{ordinal:02}.trace.json"));
    files::publish(&model_path, source)?;
    write!(out, " model={model_path:?}").map_err(output_error)?;
    files::publish(&trace_path, trace)?;
    write!(out, " trace={trace_path:?}").map_err(output_error)
}
