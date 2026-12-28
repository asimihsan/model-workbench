use std::io::{self, Write};

use model_workbench::{
    self as workbench, CheckOptions, CheckReport, Diagnostic, Document, QualityFinding,
    QueryDescription, QueryKind, TriggerCoverage,
};

pub(super) enum Observation {
    Temporal(QualityFinding, TriggerCoverage),
    #[cfg(feature = "branch-coverage")]
    Invariant(workbench::InvariantBranchCoverage),
    #[cfg(not(feature = "branch-coverage"))]
    BranchesUnavailable,
}

pub(super) fn check(
    document: &Document,
    query: &QueryDescription,
    options: &CheckOptions,
) -> (Result<CheckReport, Diagnostic>, Option<Observation>) {
    let scenario = &query.scenario;
    let property = &query.property;
    match query.kind {
        QueryKind::Temporal => {
            let observed =
                workbench::check_with_trigger_coverage(document, scenario, property, None, options);
            let finding = observed.trigger_finding();
            (
                observed.result,
                Some(Observation::Temporal(finding, observed.trigger_coverage)),
            )
        }
        #[cfg(feature = "branch-coverage")]
        QueryKind::Invariant => {
            let (result, coverage) =
                workbench::check_with_branch_coverage(document, scenario, property, options);
            (result, Some(Observation::Invariant(coverage)))
        }
        _ => (
            workbench::check_with_options(document, scenario, property, options),
            #[cfg(feature = "branch-coverage")]
            None,
            #[cfg(not(feature = "branch-coverage"))]
            (query.kind == QueryKind::Invariant).then_some(Observation::BranchesUnavailable),
        ),
    }
}

impl Observation {
    pub(super) fn render(&self, out: &mut impl Write, label: &str) -> io::Result<()> {
        match self {
            Self::Temporal(finding, coverage) => render_trigger(out, label, finding, coverage),
            #[cfg(feature = "branch-coverage")]
            Self::Invariant(coverage) => render_branches(out, label, coverage),
            #[cfg(not(feature = "branch-coverage"))]
            Self::BranchesUnavailable => writeln!(
                out,
                "quality    {label} branches=unsupported (branch coverage unavailable in this build)"
            ),
        }
    }
}

fn render_trigger(
    out: &mut impl Write,
    label: &str,
    finding: &QualityFinding,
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

#[cfg(feature = "branch-coverage")]
fn render_branches(
    out: &mut impl Write,
    label: &str,
    coverage: &workbench::InvariantBranchCoverage,
) -> io::Result<()> {
    use workbench::{BranchKind, InvariantBranchCoverage};

    let (branches, exhaustive) = match coverage {
        InvariantBranchCoverage::Observed {
            branches,
            exhaustive,
        } => (branches, exhaustive),
        InvariantBranchCoverage::Unsupported(reason) => {
            return writeln!(out, "quality    {label} branches=unsupported ({reason})");
        }
    };
    if branches.is_empty() {
        return writeln!(out, "quality    {label} branches=inapplicable");
    }
    writeln!(
        out,
        "quality    {label} branches={} exhaustive={exhaustive}",
        branches.len()
    )?;
    for branch in branches {
        let kind = match branch.kind {
            BranchKind::Conditional => "conditional",
            BranchKind::Match => "match",
            BranchKind::Implication => "implication",
        };
        write!(
            out,
            "  {kind} bytes {}..{}",
            branch.span.start, branch.span.end
        )?;
        for arm in 0..branch.arms {
            let status = if branch.entered & (1u64 << arm) != 0 {
                "observed"
            } else if *exhaustive {
                "absent"
            } else {
                "unknown"
            };
            match (branch.kind, arm) {
                (BranchKind::Implication, 0) => write!(out, " antecedent_false={status}")?,
                (BranchKind::Implication, 1) => write!(out, " antecedent_true={status}")?,
                (BranchKind::Conditional, 0) => write!(out, " then={status}")?,
                (BranchKind::Conditional, 1) => write!(out, " else={status}")?,
                _ => write!(out, " arm_{arm}={status}")?,
            }
        }
        writeln!(out)?;
    }
    Ok(())
}
