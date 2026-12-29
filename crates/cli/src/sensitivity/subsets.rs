//! Present bounded policy comparisons independently of the per-cell verdicts.

use std::{
    io::{self, Write},
    path::Path,
};

use model_workbench_protocol::rule_subsets::PolicyOutcome;

use super::{Report, explain::write_evidence};

pub(super) fn write(
    out: &mut impl Write,
    report: &Report<'_>,
    trace_dir: Option<&Path>,
) -> io::Result<()> {
    let Some(summary) = report.subsets else {
        return Ok(());
    };
    writeln!(
        out,
        "\nSelected safeguards {}\nEnvironments {}\nGuarantees {}",
        summary.rules.join(", "),
        summary.scenarios.join(", "),
        summary.properties.join(", "),
    )?;
    writeln!(
        out,
        "Enabled safeguards\tResult\tCompleted checks\tAbsent triggers"
    )?;
    for policy in &summary.policies {
        let names = if policy.enabled.is_empty() {
            "(none)".into()
        } else {
            policy.enabled.join(", ")
        };
        let result = match policy.outcome {
            PolicyOutcome::Sufficient if policy.minimal_sufficient => "Minimal sufficient",
            PolicyOutcome::Failing if policy.maximal_failing => "Maximal failing",
            PolicyOutcome::Sufficient => "Sufficient",
            PolicyOutcome::Failing => "Failing",
            PolicyOutcome::Unresolved => "Unresolved",
        };
        writeln!(
            out,
            "{names}\t{result}\t{}/{}\t{}",
            policy.completed_cells, policy.expected_cells, policy.absent_trigger_cells
        )?;
        if policy.maximal_failing {
            let location = policy.verified_failure.expect("certified failing boundary");
            let row = &report.rows[location.row];
            let cell = &row.cells[location.cell];
            writeln!(out, "  {} in {}", cell.property, row.identity.scenario)?;
            write_evidence(out, &cell.evidence, trace_dir)?;
        }
    }
    Ok(())
}
