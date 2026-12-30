//! Discover branches and observe actions together under a single work limit.
use super::*;
use crate::{BranchKind, InvariantBranchCoverage, Outcome, WorkUnits};
use model_workbench_protocol::quality::{
    live::{Branches, Construct, Kind, Report, Site, Verdict},
    v3::{ActionActivity, ActionActivityRow},
};

pub(super) fn inspect(
    document: &crate::Document,
    scenario: &str,
    property: &str,
    work_limit: WorkUnits,
    storage: crate::StorageMode,
) -> Result<Json, Diagnostic> {
    let query = crate::describe_query(document, scenario, property)?;
    if query.kind != crate::QueryKind::Invariant {
        return Err(bad("Choose a state invariant to measure branch coverage."));
    }
    let options = CheckOptions {
        work_limit: Some(work_limit.0),
        storage,
        ..Default::default()
    };
    let observed = crate::check_with_quality_coverage(document, &query, &options);
    let result = observed.check.result?;
    let verdict = match result.outcome {
        Outcome::Holds => Verdict::Holds,
        Outcome::Violation => Verdict::Violation,
        Outcome::Cutoff => Verdict::Cutoff,
        _ => return Err(bad("Expected an invariant result")),
    };
    let branches = match observed
        .branches
        .ok_or_else(|| bad("Missing branch observation"))?
    {
        InvariantBranchCoverage::Unsupported(reason) => Branches::Unsupported { reason },
        InvariantBranchCoverage::Observed {
            branches,
            exhaustive,
        } => Branches::Observed {
            exhaustive,
            sites: branches
                .into_iter()
                .map(|b| Site {
                    start: b.span.start,
                    end: b.span.end,
                    kind: match b.kind {
                        BranchKind::Implication => Construct::Implication,
                        BranchKind::Conditional => Construct::Conditional,
                        BranchKind::Match => Construct::Match,
                    },
                    entered: (0..b.arms).map(|i| b.entered & (1 << i) != 0).collect(),
                })
                .collect(),
        },
    };
    let activity = observed
        .actions
        .ok_or_else(|| bad("Missing action observation"))?;
    let actions = ActionActivity::new(
        activity.exhaustive,
        WorkUnits(activity.initialized_instances),
        activity
            .rows
            .into_iter()
            .map(|r| ActionActivityRow {
                action: r.action,
                named: WorkUnits(r.named),
                changing: WorkUnits(r.changing),
                finding: r.finding,
            })
            .collect(),
    )
    .map_err(|e| bad(e.to_string()))?;
    let report = Report {
        kind: Kind::InvariantCoverage,
        source_sha256: document.source_sha256().into(),
        scenario: scenario.into(),
        property: property.into(),
        work_limit,
        work: WorkUnits(observed.check.work),
        states: WorkUnits(result.stats.states),
        verdict,
        branches,
        actions,
    };
    if !report.consistent(document.tree.source()) {
        return Err(bad("Inconsistent invariant coverage evidence"));
    }
    serde_json::to_value(report).map_err(|e| bad(e.to_string()))
}

pub(super) fn pending(
    document: &crate::Document,
    scenario: &str,
    property: &str,
    work_limit: WorkUnits,
    storage: crate::StorageMode,
) -> Result<Json, Diagnostic> {
    use model_workbench_protocol::quality::live::{PendingKind, PendingReport, PendingRow};
    let query = crate::describe_query(document, scenario, property)?;
    if query.kind != crate::QueryKind::Temporal {
        return Err(bad(
            "Choose a temporal response to measure pending actions.",
        ));
    }
    let options = CheckOptions {
        work_limit: Some(work_limit.0),
        storage,
        ..Default::default()
    };
    let observed = crate::check_with_quality_coverage(document, &query, &options);
    let result = observed.check.result?;
    let verdict = match result.outcome {
        Outcome::Holds => Verdict::Holds,
        Outcome::Violation => Verdict::Violation,
        Outcome::Cutoff => Verdict::Cutoff,
        _ => return Err(bad("Expected a temporal result")),
    };
    let activity = observed
        .actions
        .ok_or_else(|| bad("Missing action observation"))?;
    let table = observed.pending_actions.and_then(|p| p.0);
    let (exhaustive, counts) = match observed.check.trigger_coverage {
        crate::TriggerCoverage::NotStarted if verdict == Verdict::Cutoff => (false, None),
        crate::TriggerCoverage::Observed { scans, .. } => {
            let table = table.as_deref().ok_or_else(|| {
                bad("Pending coverage unavailable. The action table exceeds its limit.")
            })?;
            let [counts] = table else {
                return Err(bad(
                    "Pending coverage requires exactly one response clause.",
                ));
            };
            if counts.len() != activity.rows.len() || scans.responses.len() != 1 {
                return Err(bad("Incomplete response table."));
            }
            (scans.exhaustive && activity.exhaustive, Some(counts))
        }
        _ => return Err(bad("No response coverage available.")),
    };
    let report = PendingReport {
        kind: PendingKind::PendingCoverage,
        source_sha256: document.source_sha256().into(),
        scenario: scenario.into(),
        property: property.into(),
        work_limit,
        work: WorkUnits(observed.check.work),
        states: WorkUnits(result.stats.states),
        verdict,
        exhaustive,
        rows: activity
            .rows
            .into_iter()
            .enumerate()
            .map(|(index, action)| PendingRow {
                action: action.action,
                named: WorkUnits(action.named),
                pending: WorkUnits(counts.map_or(0, |rows| rows[index].named)),
                discharging: WorkUnits(counts.map_or(0, |rows| rows[index].discharging)),
            })
            .collect(),
    };
    if !report.consistent() {
        return Err(bad("Inconsistent response coverage evidence"));
    }
    serde_json::to_value(report).map_err(|e| bad(e.to_string()))
}
