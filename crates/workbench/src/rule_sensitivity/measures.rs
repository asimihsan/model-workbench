use model_workbench_protocol::sensitivity::{
    MeasureChange, RemovalMeasures, RemovalOutcome, RemovalScenario, RuleRemovalComparison,
};

use crate::{Outcome, QualityFinding, TriggerCoverage};

use super::{
    FaultActivation, RuleSensitivityCell, RuleSensitivityEvidence, RuleSensitivityReport,
    matrix::outcome,
};

impl RuleSensitivityReport {
    /// Compare the reported measures of each removal with its own baseline.
    /// This applies to a complete row inventory from direct rule sensitivity.
    /// Individual cells may be unresolved. An unchanged measure makes no
    /// claim about executions, graph structure, or other queries.
    pub fn rule_removals(&self) -> Option<Vec<RuleRemovalComparison>> {
        let first = self.rows.first()?;
        if first.identity.version != 1 || !first.identity.removed.is_empty() {
            return None;
        }
        if first.identity.properties.is_empty()
            || self.rows.iter().any(|row| {
                row.identity.properties != first.identity.properties
                    || row.identity.removed.len() > 2
                    || !row
                        .cells
                        .iter()
                        .map(|cell| &cell.property)
                        .eq(&row.identity.properties)
            })
        {
            return None;
        }
        let width = self
            .rows
            .iter()
            .skip(1)
            .take_while(|row| !row.identity.removed.is_empty())
            .count()
            + 1;
        if width < 2 || !self.rows.len().is_multiple_of(width) {
            return None;
        }
        let mut summaries: Vec<_> = self.rows[1..width]
            .iter()
            .map(|row| RuleRemovalComparison {
                removed: row.identity.removed.clone(),
                outcome: RemovalOutcome::Unchanged,
                complete: true,
                scenarios: Vec::new(),
            })
            .collect();
        for (scenario, rows) in self.rows.chunks_exact(width).enumerate() {
            let baseline = &rows[0];
            if !baseline.identity.removed.is_empty()
                || baseline.cells.is_empty()
                || baseline.cells.len() != first.cells.len()
            {
                return None;
            }
            let baseline_row = scenario * width;
            for (offset, (removal, summary)) in rows[1..].iter().zip(&mut summaries).enumerate() {
                if baseline.identity.version != 1
                    || removal.identity.version != 1
                    || removal.identity.scenario != baseline.identity.scenario
                    || removal.identity.source_sha256 != first.identity.source_sha256
                    || baseline.identity.source_sha256 != first.identity.source_sha256
                    || removal.identity.removed != summary.removed
                    || removal.cells.len() != baseline.cells.len()
                {
                    return None;
                }
                let measures = baseline
                    .cells
                    .iter()
                    .zip(&removal.cells)
                    .zip(&first.cells)
                    .map(|((left, right), initial)| {
                        (left.property == right.property
                            && left.property == initial.property
                            && left.activation.is_some() == right.activation.is_some()
                            && left.activation.is_some() == initial.activation.is_some())
                        .then(|| compare_cells(left, right))
                    })
                    .collect::<Option<Vec<_>>>()?;
                for change in measures
                    .iter()
                    .flat_map(|m| [m.verdict, m.trigger, m.fault_activation])
                {
                    match change {
                        MeasureChange::Changed => summary.outcome = RemovalOutcome::Changed,
                        MeasureChange::Unresolved => summary.complete = false,
                        MeasureChange::Unchanged | MeasureChange::NotApplicable => {}
                    }
                }
                summary.scenarios.push(RemovalScenario {
                    baseline_row,
                    removal_row: baseline_row + offset + 1,
                    measures,
                });
            }
        }
        for summary in &mut summaries {
            if !summary.complete && summary.outcome == RemovalOutcome::Unchanged {
                summary.outcome = RemovalOutcome::Unresolved;
            }
        }
        Some(summaries)
    }
}

fn compare_cells(baseline: &RuleSensitivityCell, removal: &RuleSensitivityCell) -> RemovalMeasures {
    let both_complete = verified_outcome(baseline).zip(verified_outcome(removal));
    if baseline.activation.is_some() {
        return RemovalMeasures {
            verdict: MeasureChange::NotApplicable,
            trigger: MeasureChange::NotApplicable,
            fault_activation: match (both_complete, baseline.activation, removal.activation) {
                (
                    Some(_),
                    Some(left @ (FaultActivation::Exercised | FaultActivation::Unexercised)),
                    Some(right @ (FaultActivation::Exercised | FaultActivation::Unexercised)),
                ) => compare(left, right),
                _ => MeasureChange::Unresolved,
            },
        };
    }
    let trigger = match (&baseline.check, &removal.check) {
        (Some(left), Some(right))
            if left.trigger_coverage == TriggerCoverage::NotApplicable
                && right.trigger_coverage == TriggerCoverage::NotApplicable =>
        {
            MeasureChange::NotApplicable
        }
        (Some(left), Some(right)) if both_complete.is_some() => {
            match (left.trigger_finding(), right.trigger_finding()) {
                (
                    left @ (QualityFinding::TriggerPresent | QualityFinding::TriggerAbsent),
                    right @ (QualityFinding::TriggerPresent | QualityFinding::TriggerAbsent),
                ) => compare(left, right),
                _ => MeasureChange::Unresolved,
            }
        }
        _ => MeasureChange::Unresolved,
    };
    RemovalMeasures {
        verdict: both_complete.map_or(MeasureChange::Unresolved, |(left, right)| {
            compare(left, right)
        }),
        trigger,
        fault_activation: MeasureChange::NotApplicable,
    }
}

fn verified_outcome(cell: &RuleSensitivityCell) -> Option<Outcome> {
    match outcome(cell)? {
        Outcome::Holds => Some(Outcome::Holds),
        Outcome::Violation if matches!(cell.evidence, RuleSensitivityEvidence::Verified { .. }) => {
            Some(Outcome::Violation)
        }
        _ => None,
    }
}

fn compare<T: Eq>(baseline: T, removal: T) -> MeasureChange {
    if baseline == removal {
        MeasureChange::Unchanged
    } else {
        MeasureChange::Changed
    }
}
