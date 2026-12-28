use std::io::{self, Write};

use model_workbench::{QualityFinding, TriggerCoverage};

pub(super) fn render(
    out: &mut impl Write,
    label: &str,
    finding: QualityFinding,
    coverage: &TriggerCoverage,
) -> io::Result<()> {
    let trigger = match finding {
        QualityFinding::TriggerPresent => "observed",
        QualityFinding::TriggerAbsent => "absent",
        _ => "unknown",
    };
    let TriggerCoverage::Observed { scans, .. } = coverage else {
        return writeln!(out, "quality    {label} trigger={trigger} scan=unstarted");
    };
    writeln!(
        out,
        "quality    {label} trigger={trigger} exhaustive={}",
        scans.exhaustive
    )?;
    for (index, response) in scans.responses.iter().enumerate() {
        writeln!(
            out,
            "  response {} absent={} immediate={} pending={} pending_seeds={}",
            index + 1,
            response.no_trigger,
            response.immediate,
            response.pending,
            response.pending_seeds
        )?;
    }
    Ok(())
}
