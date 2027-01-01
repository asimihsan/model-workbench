//! Explain the comparisons behind a pair classification and identify its evidence.

use std::{
    io::{self, Write},
    path::Path,
    slice::from_ref,
};

use super::{Cell, Evidence, Report, Status, Trigger};
use model_workbench::RuleInteraction;

pub(super) fn label(interaction: RuleInteraction) -> &'static str {
    match interaction {
        RuleInteraction::JointViolation => "joint violation",
        RuleInteraction::MaskedViolation => "masked violation",
    }
}

pub(super) fn write(
    out: &mut impl Write,
    report: &Report<'_>,
    trace_dir: Option<&Path>,
) -> io::Result<()> {
    for pair in &report.rows {
        let [first, second] = pair.identity.removed.as_slice() else {
            continue;
        };
        let environment = pair.identity.scenario.as_str();
        for cell in &pair.cells {
            let Some(interaction) = cell.interaction else {
                continue;
            };
            writeln!(
                out,
                "\n{} in {} ({})",
                cell.property,
                environment,
                label(interaction),
            )?;
            for removed in [
                &[][..],
                from_ref(first),
                from_ref(second),
                &pair.identity.removed,
            ] {
                let compared = comparison(report, environment, removed, cell.property);
                write_comparison(out, removed, compared, trace_dir)?;
            }
        }
    }
    Ok(())
}

fn comparison<'a>(
    report: &'a Report<'_>,
    environment: &str,
    removed: &[String],
    property: &str,
) -> &'a Cell<'a> {
    // A pair has a same-environment baseline and both single removals.
    // Every setting in that environment uses the same ordered property list.
    report
        .rows
        .iter()
        .find(|row| row.identity.scenario == environment && row.identity.removed == removed)
        .and_then(|row| row.cells.iter().find(|cell| cell.property == property))
        .expect("classified pair comparison")
}

fn write_comparison(
    out: &mut impl Write,
    removed: &[String],
    cell: &Cell<'_>,
    trace_dir: Option<&Path>,
) -> io::Result<()> {
    if removed.is_empty() {
        write!(out, "  Baseline")?;
    } else {
        write!(out, "  Remove {}", removed.join(", "))?;
    }
    write!(out, "\t{}", cell.status.label())?;
    if matches!(cell.trigger, Trigger::Absent) {
        write!(out, " (trigger absent)")?;
    }
    writeln!(out)?;
    if !matches!(cell.status, Status::Violation) {
        return Ok(());
    }
    write_evidence(out, &cell.evidence, trace_dir)
}

pub(super) fn write_evidence(
    out: &mut impl Write,
    evidence: &Evidence,
    trace_dir: Option<&Path>,
) -> io::Result<()> {
    match evidence {
        Evidence::Verified {
            model_file,
            trace_file,
            artifact_error,
            ..
        } => match (trace_dir, model_file, trace_file, artifact_error) {
            (Some(directory), Some(model), Some(trace), None) => writeln!(
                out,
                "    Counterexample verified\n    Model {:?}\n    Trace {:?}",
                directory.join(model),
                directory.join(trace),
            ),
            (_, _, _, Some(_)) => writeln!(out, "    Counterexample verified. Saving failed."),
            _ => writeln!(
                out,
                "    Counterexample verified. Use --trace-dir to save it."
            ),
        },
        Evidence::Incomplete { .. } => writeln!(out, "    Counterexample verification incomplete"),
        Evidence::NotApplicable => writeln!(out, "    No counterexample to replay"),
    }
}
