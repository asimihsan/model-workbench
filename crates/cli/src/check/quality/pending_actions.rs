use std::io::{self, Write};

use model_workbench::{ActionActivityReport, PendingActionCoverage};

pub(super) fn render(
    out: &mut impl Write,
    label: &str,
    activity: &ActionActivityReport,
    coverage: &PendingActionCoverage,
) -> io::Result<()> {
    let Some(responses) = &coverage.0 else {
        return writeln!(
            out,
            "quality    {label} pending_actions=unsupported (too many response and action pairs)"
        );
    };
    for (index, rows) in responses.iter().enumerate() {
        if rows.is_empty() {
            continue;
        }
        writeln!(
            out,
            "quality    {label} response {} pending_actions={} exhaustive={}",
            index + 1,
            rows.len(),
            activity.exhaustive,
        )?;
        for (action, count) in activity.rows.iter().zip(rows) {
            let finding = if count.named != 0 {
                "observed"
            } else if activity.exhaustive {
                "absent"
            } else {
                "unknown"
            };
            let scope = if activity.exhaustive && count.named == 0 && action.named != 0 {
                " outside_pending_only=true"
            } else {
                ""
            };
            writeln!(
                out,
                "  action {} while_pending={finding} named={} discharging={}{scope}",
                action.action, count.named, count.discharging
            )?;
        }
    }
    Ok(())
}
