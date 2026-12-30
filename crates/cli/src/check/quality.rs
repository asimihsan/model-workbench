#[cfg(feature = "branch-coverage")]
mod passing_actions;
#[cfg(feature = "branch-coverage")]
mod pending_actions;
#[cfg(feature = "branch-coverage")]
pub(super) use passing_actions::PassingActions;

use std::io::{self, Write};

use model_workbench::{
    self as workbench, CheckOptions, CheckReport, Diagnostic, Document, QualityFinding,
    QueryDescription, QueryKind, TriggerCoverage,
};

#[derive(Default)]
pub(super) struct Observation {
    triggers: Option<(QualityFinding, TriggerCoverage)>,
    #[cfg(feature = "branch-coverage")]
    branches: Option<workbench::InvariantBranchCoverage>,
    #[cfg(feature = "branch-coverage")]
    actions: Option<workbench::ActionActivityReport>,
    #[cfg(feature = "branch-coverage")]
    pending_actions: Option<workbench::PendingActionCoverage>,
    #[cfg(feature = "branch-coverage")]
    temporal_cutoff: Option<workbench::TemporalCutoffPhase>,
    #[cfg(feature = "branch-coverage")]
    atom_trigger_absences: Vec<workbench::AtomTriggerExample>,
    #[cfg(not(feature = "branch-coverage"))]
    branches_unavailable: bool,
    #[cfg(not(feature = "branch-coverage"))]
    actions_unavailable: bool,
}

pub(super) fn check(
    document: &Document,
    query: &QueryDescription,
    options: &CheckOptions,
) -> (Result<CheckReport, Diagnostic>, Option<Observation>) {
    #[cfg(feature = "branch-coverage")]
    {
        let (observed, temporal_cutoff) =
            workbench::check_with_quality_progress(document, query, options);
        let finding = observed.check.trigger_finding();
        let triggers = (query.kind == QueryKind::Temporal)
            .then_some((finding, observed.check.trigger_coverage));
        (
            observed.check.result,
            Some(Observation {
                triggers,
                branches: observed.branches,
                actions: observed.actions,
                pending_actions: observed.pending_actions,
                temporal_cutoff,
                atom_trigger_absences: observed.atom_trigger_absences,
            }),
        )
    }
    #[cfg(not(feature = "branch-coverage"))]
    {
        let scenario = &query.scenario;
        let property = &query.property;
        let mut observation = Observation {
            branches_unavailable: query.kind == QueryKind::Invariant,
            actions_unavailable: matches!(
                query.kind,
                QueryKind::Temporal
                    | QueryKind::Invariant
                    | QueryKind::TransitionInvariant
                    | QueryKind::Reachable
            ),
            ..Observation::default()
        };
        let result = if query.kind == QueryKind::Temporal {
            let observed =
                workbench::check_with_trigger_coverage(document, scenario, property, None, options);
            let finding = observed.trigger_finding();
            observation.triggers = Some((finding, observed.trigger_coverage));
            observed.result
        } else {
            workbench::check_with_options(document, scenario, property, options)
        };
        (result, Some(observation))
    }
}

impl Observation {
    #[cfg(feature = "branch-coverage")]
    pub(super) fn actions(&self) -> Option<&workbench::ActionActivityReport> {
        self.actions.as_ref()
    }

    pub(super) fn render(&self, out: &mut impl Write, label: &str) -> io::Result<()> {
        if let Some((finding, coverage)) = &self.triggers {
            render_trigger(out, label, finding, coverage)?;
        }
        #[cfg(feature = "branch-coverage")]
        {
            if let Some(phase) = self.temporal_cutoff {
                writeln!(
                    out,
                    "quality    {label} temporal_cutoff_phase={} graph_complete={}",
                    crate::render::temporal_phase(phase),
                    phase.graph_complete(),
                )?;
            }
            for example in &self.atom_trigger_absences {
                writeln!(
                    out,
                    "  response {} trigger absent for {}.{}",
                    example.clause + 1,
                    example.atom.sort,
                    example.atom.name,
                )?;
            }
            if let Some(coverage) = &self.branches {
                render_branches(out, label, coverage)?;
            }
            if let Some(activity) = &self.actions {
                render_actions(out, label, activity)?;
                if let Some(pending) = &self.pending_actions {
                    pending_actions::render(out, label, activity, pending)?;
                }
            }
        }
        #[cfg(not(feature = "branch-coverage"))]
        {
            if self.branches_unavailable {
                writeln!(
                    out,
                    "quality    {label} branches=unsupported (branch coverage unavailable in this build)"
                )?;
            }
            if self.actions_unavailable {
                writeln!(
                    out,
                    "quality    {label} actions=unsupported (action coverage unavailable in this build)"
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(feature = "branch-coverage")]
fn render_actions(
    out: &mut impl Write,
    label: &str,
    activity: &workbench::ActionActivityReport,
) -> io::Result<()> {
    use workbench::ActionActivityFinding;

    if activity.rows.is_empty() {
        return writeln!(out, "quality    {label} actions=inapplicable");
    }
    writeln!(
        out,
        "quality    {label} actions={} exhaustive={}",
        activity.rows.len(),
        activity.exhaustive
    )?;
    for row in &activity.rows {
        let finding = match row.finding {
            ActionActivityFinding::Changing => "changing",
            ActionActivityFinding::EnabledNoChange => "enabled_no_change",
            ActionActivityFinding::Disabled => "disabled",
            ActionActivityFinding::Unknown => "unknown",
        };
        writeln!(
            out,
            "  action {} status={finding} named={} changing={}",
            row.action, row.named, row.changing
        )?;
    }
    Ok(())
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
    let TriggerCoverage::Observed {
        initialized_instances,
        scans,
        ..
    } = coverage
    else {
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
        if *initialized_instances != 0
            && scans.exhaustive
            && response.no_trigger != 0
            && response.immediate == 0
            && response.pending == 0
        {
            writeln!(
                out,
                "quality    {label} review: response {} was never triggered",
                index + 1
            )?;
        }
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
        if *exhaustive && branch.kind == BranchKind::Implication && branch.entered & 0b10 == 0 {
            let finding = if branch.entered & 0b01 == 0 {
                "implication was never evaluated"
            } else {
                "implication antecedent was never true"
            };
            writeln!(
                out,
                "quality    {label} review: {finding} (bytes {}..{})",
                branch.span.start, branch.span.end
            )?;
        }
    }
    Ok(())
}
