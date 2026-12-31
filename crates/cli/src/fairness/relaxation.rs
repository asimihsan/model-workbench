use std::{io::Write, path::Path};

use model_workbench::{
    CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, FAIRNESS_PROBE_LIMIT,
    FairnessAssumptions, FairnessBudget, FairnessKind, FairnessRelaxation, FairnessTrace, Outcome,
    check_with_trigger_coverage, decode_instance, derive_fairness_relaxation,
    inspect_fairness_assumptions, prepare,
};

use super::Request;
use crate::{args::input, files, output_error, render};

const INSPECTION_WORK_LIMIT: u64 = DEFAULT_WORK_LIMIT;

#[derive(Clone, Copy)]
struct Change<'a> {
    label: &'a str,
    operation: FairnessRelaxation,
    unchanged: bool,
}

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
    let baseline = inspect_fairness_assumptions(
        &document,
        scenario,
        property,
        pin.as_ref(),
        Some(INSPECTION_WORK_LIMIT),
    )?;
    let labeled = baseline
        .groups
        .iter()
        .filter(|group| group.label().is_some())
        .count();
    let unlabeled = baseline.groups.len() - labeled;
    let changes = changes(&baseline)?;
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let mut evidence = FairnessBudget::new(limit);
    let mut publication_failed = false;
    let mut baseline_holds = false;
    let mut check_work = 0;
    let mut comparison_partial = false;
    let mut errors = false;
    if let Some(directory) = &request.trace_dir {
        std::fs::create_dir_all(directory)
            .map_err(|error| input(format!("cannot create {}: {error}", directory.display())))?;
    }
    writeln!(
        out,
        "scenario={scenario} property={property} combinations=untested labeled_assumptions={labeled} unlabeled_untested={unlabeled} inspection_work={} inspection_work_limit={INSPECTION_WORK_LIMIT}",
        baseline.work,
    )
    .map_err(output_error)?;

    for (ordinal, change) in std::iter::once(None)
        .chain(changes.into_iter().map(Some))
        .enumerate()
    {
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
        if comparison_partial || evidence.remaining() == 0 {
            comparison_partial = true;
            writeln!(out, " verdict=unstarted").map_err(output_error)?;
            continue;
        }

        let derived = change
            .map(|change| {
                let derived = derive_fairness_relaxation(
                    &document,
                    scenario,
                    property,
                    change.label,
                    change.operation,
                )?;
                let prepared = prepare(&derived.source)?;
                Ok::<_, Diagnostic>((derived, prepared))
            })
            .transpose();
        let derived = match derived {
            Ok(derived) => derived,
            Err(error) => {
                comparison_partial = true;
                errors |= error.kind != DiagnosticKind::Cutoff;
                write_diagnostic(out, 0, &error)?;
                continue;
            }
        };
        let (source, selected) = derived
            .as_ref()
            .map_or((source.as_slice(), &document), |(derived, prepared)| {
                (derived.source.as_bytes(), prepared)
            });
        let checked = check_with_trigger_coverage(
            selected,
            scenario,
            property,
            Some(&baseline.instance),
            &CheckOptions {
                work_limit: Some(evidence.remaining()),
                ..Default::default()
            },
        );
        evidence.charge_checks(checked.work)?;
        check_work += checked.work;
        let report = match checked.result {
            Ok(report) => report,
            Err(error) => {
                comparison_partial = true;
                errors |= error.kind != DiagnosticKind::Cutoff;
                write_diagnostic(out, checked.work, &error)?;
                continue;
            }
        };
        write!(
            out,
            " verdict={} work={} triggers={}",
            render::verdict(report.outcome),
            checked.work,
            super::trigger_status(&checked.trigger_coverage),
        )
        .map_err(output_error)?;
        if change.is_none() {
            baseline_holds = report.outcome == Outcome::Holds;
        }
        if report.outcome == Outcome::Cutoff {
            comparison_partial = true;
        }
        if report.outcome == Outcome::Violation {
            if change.is_some() && baseline_holds {
                write!(out, " single_relaxation=violates_from_holding_baseline")
                    .map_err(output_error)?;
            }
            match evidence.recheck(selected, &report) {
                Ok(Some(FairnessTrace { bytes: trace, .. })) => {
                    write!(out, " evidence=replayed").map_err(output_error)?;
                    if let Some(directory) = &request.trace_dir
                        && let Err(error) = publish(out, directory, ordinal, source, &trace)
                    {
                        errors = true;
                        publication_failed = true;
                        write!(out, " publication_error={error}").map_err(output_error)?;
                    }
                }
                Ok(None) => write!(out, " evidence=unstarted").map_err(output_error)?,
                Err(error) => {
                    let cutoff = error.kind == DiagnosticKind::Cutoff;
                    let status = if cutoff { "cutoff" } else { "error" };
                    errors |= !cutoff;
                    write!(out, " evidence={status} detail={error}").map_err(output_error)?;
                }
            }
        }
        writeln!(out).map_err(output_error)?;
    }

    let comparison = if comparison_partial {
        "partial"
    } else {
        "complete"
    };
    let evidence_status = if publication_failed || evidence.replay_incomplete() {
        "partial"
    } else {
        "complete"
    };
    writeln!(
        out,
        "comparison={comparison} evidence={evidence_status} check_work={check_work} verified_replay_work={} work_limit={limit} budget_remaining={}",
        evidence.verified_work(), evidence.remaining(),
    )
    .map_err(output_error)?;
    Ok(if errors {
        2
    } else if comparison_partial || publication_failed || evidence.replay_incomplete() {
        3
    } else {
        u8::from(!baseline_holds)
    })
}

fn changes(report: &FairnessAssumptions) -> Result<Vec<Change<'_>>, Diagnostic> {
    let count = 1 + report
        .groups
        .iter()
        .filter(|group| group.label().is_some())
        .map(|group| {
            if group.kind == FairnessKind::Strong {
                2
            } else {
                1
            }
        })
        .sum::<usize>();
    if count > FAIRNESS_PROBE_LIMIT {
        return Err(input(format!(
            "fairness relaxation allows at most {FAIRNESS_PROBE_LIMIT} rows including the baseline"
        )));
    }
    let mut changes = Vec::with_capacity(count - 1);
    for (index, group) in report.groups.iter().enumerate() {
        let Some(label) = group.label() else { continue };
        // An exact duplicate within this group still disappears when it is dropped.
        let retained = group.obligation_indices.iter().all(|obligation| {
            report.groups.iter().enumerate().any(|(other, group)| {
                other != index && group.obligation_indices.contains(obligation)
            })
        });
        if group.kind == FairnessKind::Strong {
            let weak_already_present = group.obligation_indices.iter().all(|&index| {
                let strong = &report.obligations[index];
                report.obligations.iter().any(|weak| {
                    weak.kind == FairnessKind::Weak
                        && weak.action == strong.action
                        && weak.arguments == strong.arguments
                })
            });
            changes.push(Change {
                label,
                operation: FairnessRelaxation::Weaken,
                unchanged: retained && weak_already_present,
            });
        }
        changes.push(Change {
            label,
            operation: FairnessRelaxation::Drop,
            unchanged: retained,
        });
    }
    Ok(changes)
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
