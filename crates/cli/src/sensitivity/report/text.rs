use super::{
    Diagnostic, Evidence, FaultActivation, Report, Trigger, explain, output_error, subsets,
};
use model_workbench_protocol::event_subsets::{EventGroup, EventSummary, MatchedOutcome};
use model_workbench_protocol::sensitivity::{MeasureChange, RemovalOutcome};
use std::io::{self, Write};

pub(super) fn write(
    out: &mut impl Write,
    report: &Report<'_>,
    trace_dir: Option<&std::path::Path>,
) -> Result<(), Diagnostic> {
    let effects = report
        .rows
        .iter()
        .any(|row| row.identity.effect_suppression.is_some());
    let column = if effects {
        "Hypothetical lost effects"
    } else if let Some(events) = report.events {
        for switch in &events.switches {
            writeln!(
                out,
                "{} enabled when {}={}",
                switch.name, switch.name, switch.enabled_when
            )
            .map_err(output_error)?;
        }
        "Enabled events"
    } else if report.rows[0].identity.parameter.is_some() {
        "Setting"
    } else {
        "Disabled"
    };
    write!(out, "Scenario\t{column}").map_err(output_error)?;
    for cell in &report.rows[0].cells {
        write!(out, "\t{}", cell.property).map_err(output_error)?;
    }
    writeln!(out).map_err(output_error)?;
    for (index, row) in report.rows.iter().enumerate() {
        let removed = &row.identity.removed;
        let label = if let Some(events) = report.events {
            if let Some(sweep) = report.event_parameter {
                let baseline = if sweep.baseline_rows.contains(&index) {
                    " (baseline)"
                } else {
                    ""
                };
                let parameter = row
                    .identity
                    .parameter
                    .as_ref()
                    .expect("event sweep parameter");
                let events = if row.identity.event_bindings.is_empty() {
                    "as modeled".to_owned()
                } else {
                    event_setting(events, row)
                };
                format!("{}={}, {events}{baseline}", parameter.name, parameter.value)
            } else {
                event_setting(events, row)
            }
        } else if let Some(suppression) = &row.identity.effect_suppression {
            format!("{}: {}", suppression.action, suppression.targets.join(", "))
        } else if let Some(parameter) = &row.identity.parameter {
            let baseline = if row.identity.scenario == row.identity.derived_scenario {
                " (baseline)"
            } else {
                ""
            };
            format!("{}={}{baseline}", parameter.name, parameter.value)
        } else if removed.is_empty() {
            "Baseline".to_owned()
        } else {
            removed.join(", ")
        };
        write!(out, "{}\t{label}", row.identity.scenario).map_err(output_error)?;
        for cell in &row.cells {
            let label = match cell.fault_activation {
                Some(FaultActivation::Exercised) => "Fault exercised",
                Some(FaultActivation::Unexercised) => "Fault unexercised",
                _ => cell.status.label(),
            };
            write!(out, "\t{label}").map_err(output_error)?;
            if cell.fault_activation == Some(FaultActivation::Unknown) {
                write!(out, " (fault activation unknown)").map_err(output_error)?;
            }
            if matches!(cell.evidence, Evidence::Incomplete { .. }) {
                write!(out, " (evidence incomplete)").map_err(output_error)?;
            }
            if matches!(cell.trigger, Trigger::Absent) {
                write!(out, " (trigger absent)").map_err(output_error)?;
            }
            if let Some(interaction) = cell.interaction {
                write!(out, " ({})", explain::label(interaction)).map_err(output_error)?;
            }
        }
        writeln!(out).map_err(output_error)?;
    }
    for row in &report.rows {
        for cell in &row.cells {
            if let Evidence::Verified {
                artifact_error: Some(error),
                ..
            } = &cell.evidence
            {
                writeln!(
                    out,
                    "{} in {}: {error}",
                    cell.property, row.identity.derived_scenario
                )
                .map_err(output_error)?;
            }
            if effects && matches!(cell.status, super::Status::Violation) {
                let setting = match &row.identity.effect_suppression {
                    Some(loss) => format!("{}: {}", loss.action, loss.targets.join(", ")),
                    None => "Baseline".to_owned(),
                };
                writeln!(
                    out,
                    "{} in {} ({setting})",
                    cell.property, row.identity.scenario
                )
                .map_err(output_error)?;
                explain::write_evidence(out, &cell.evidence, trace_dir).map_err(output_error)?;
            }
        }
    }
    explain::write(out, report, trace_dir).map_err(output_error)?;
    write_removals(out, report).map_err(output_error)?;
    subsets::write(out, report, trace_dir).map_err(output_error)?;
    write_events(out, report, trace_dir).map_err(output_error)?;
    if let (Some(events), Some(comparisons)) = (report.events, report.event_comparisons) {
        for comparison in comparisons {
            let unresolved = comparison
                .assignments
                .iter()
                .filter(|assignment| assignment.outcome == MatchedOutcome::Unresolved)
                .count();
            let setting = comparison
                .parameter
                .as_ref()
                .map_or_else(String::new, |parameter| {
                    format!(" with {}={}", parameter.name, parameter.value)
                });
            writeln!(
                out,
                "{} in {} and {}{setting} ({} matched settings, {unresolved} unresolved)",
                comparison.property,
                comparison.first,
                comparison.second,
                comparison.assignments.len(),
            )
            .map_err(output_error)?;
            for assignment in &comparison.assignments {
                let violation = match assignment.outcome {
                    MatchedOutcome::FirstOnlyViolates => assignment.first_row,
                    MatchedOutcome::SecondOnlyViolates => assignment.second_row,
                    _ => continue,
                };
                let row = &report.rows[violation];
                writeln!(
                    out,
                    "  {} violates only in {}",
                    event_setting(events, row),
                    row.identity.scenario,
                )
                .map_err(output_error)?;
                explain::write_evidence(out, &row.cells[comparison.cell].evidence, trace_dir)
                    .map_err(output_error)?;
            }
        }
    }
    writeln!(
        out,
        "Charged work {} of {}",
        report.charged_work.0, report.work_limit.0
    )
    .map_err(output_error)
}

fn write_removals(out: &mut impl Write, report: &Report<'_>) -> io::Result<()> {
    let Some(removals) = report.rule_removals else {
        return Ok(());
    };
    writeln!(
        out,
        "Rule removals compared with their baselines (work limit {}, per-cell limit {})",
        report.work_limit.0, report.cell_work_limit.0,
    )?;
    for removal in removals {
        let finding = match (removal.outcome, removal.complete) {
            (RemovalOutcome::Unchanged, _) => "Selected verdicts and observations unchanged",
            (RemovalOutcome::Unresolved, _) => "Unresolved",
            (RemovalOutcome::Changed, true) => "Changed",
            (RemovalOutcome::Changed, false) => "Changed, with unresolved comparisons",
        };
        writeln!(out, "  Remove {}: {finding}", removal.removed.join(", "))?;
        for environment in &removal.scenarios {
            let row = &report.rows[environment.removal_row];
            for (cell, measures) in row.cells.iter().zip(&environment.measures) {
                for (name, change) in [
                    ("verdict", measures.verdict),
                    ("trigger observation", measures.trigger),
                    ("fault activation", measures.fault_activation),
                ] {
                    let status = match change {
                        MeasureChange::Changed => "changed",
                        MeasureChange::Unresolved => "unresolved",
                        MeasureChange::Unchanged | MeasureChange::NotApplicable => continue,
                    };
                    writeln!(
                        out,
                        "    {} in {}: {name} {status}",
                        cell.property, row.identity.scenario
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn event_label(names: &[String]) -> String {
    if names.is_empty() {
        "(none)".into()
    } else {
        names.join(", ")
    }
}

fn event_setting(events: &EventSummary, row: &super::Row<'_>) -> String {
    let names = row
        .identity
        .event_bindings
        .iter()
        .zip(&events.switches)
        .filter(|(binding, switch)| {
            binding.value == model_workbench::Value::Bool(switch.enabled_when)
        })
        .map(|(binding, _)| binding.name.clone())
        .collect::<Vec<_>>();
    event_label(&names)
}

fn write_events(
    out: &mut impl Write,
    report: &Report<'_>,
    trace_dir: Option<&std::path::Path>,
) -> io::Result<()> {
    let Some(events) = report.events else {
        return Ok(());
    };
    writeln!(
        out,
        "Enabled events are permitted. Inspect the trace to see which occurred."
    )?;
    write_event_groups(out, report, trace_dir, &events.groups)?;
    if let Some(sweep) = report.event_parameter {
        for setting in &sweep.settings {
            writeln!(
                out,
                "{}={}",
                setting.parameter.name, setting.parameter.value
            )?;
            write_event_groups(out, report, trace_dir, &setting.groups)?;
        }
    }
    Ok(())
}

fn write_event_groups(
    out: &mut impl Write,
    report: &Report<'_>,
    trace_dir: Option<&std::path::Path>,
    groups: &[EventGroup],
) -> io::Result<()> {
    for group in groups {
        let status = if group.complete {
            "complete"
        } else {
            "partial"
        };
        writeln!(out, "{} in {} ({status})", group.property, group.scenario)?;
        if group.minimal_failing.is_empty() {
            writeln!(out, "  No minimal failing set established.")?;
        }
        for failure in &group.minimal_failing {
            writeln!(
                out,
                "  Minimal failing set: {}",
                event_label(&failure.enabled)
            )?;
            if failure.absent_trigger_subsets > 0 {
                writeln!(
                    out,
                    "    Proper subsets with absent trigger: {}",
                    failure.absent_trigger_subsets
                )?;
            }
            let location = &failure.evidence;
            explain::write_evidence(
                out,
                &report.rows[location.row].cells[location.cell].evidence,
                trace_dir,
            )?;
        }
    }
    Ok(())
}
