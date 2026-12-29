//! Enumerate a bounded safeguard lattice while preserving exact check evidence.

use model_workbench_protocol::rule_subsets::{
    FailureLocation, Policy, PolicyOutcome, SubsetSummary,
};

use super::{
    RuleInputs, RuleSensitivityEvidence, RuleSensitivityOptions, RuleSensitivityReport,
    derive_rule_setting, invalid,
    matrix::{MAX_CELLS, outcome, validate_activations},
    workers::{RuleSensitivityExecution, run_rows},
};
use crate::{Diagnostic, Document, Outcome, QualityFinding};

#[derive(Debug)]
pub struct RuleSubsetReport {
    pub checked: RuleSensitivityReport,
    pub summary: SubsetSummary,
}

/// Compare every subset in the selected safeguard universe.
///
/// Bounds are checked before enumerating the lattice. The empty removal is
/// checked first in each scenario, followed by increasing removal count and
/// then lexical removal order. Existing total and per-cell allowances include
/// the verification of witnesses. Activation probes consume budget separately
/// and do not count as guarantees.
pub fn compare_rule_subsets(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    rules: &[&str],
    options: RuleSensitivityOptions,
) -> Result<RuleSubsetReport, Diagnostic> {
    compare_rule_subsets_with_jobs(
        document,
        scenarios,
        properties,
        activations,
        rules,
        options.into(),
    )
}

/// Check every selected subset with bounded sensitivity workers.
pub fn compare_rule_subsets_with_jobs(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    rules: &[&str],
    execution: RuleSensitivityExecution,
) -> Result<RuleSubsetReport, Diagnostic> {
    execution.validate()?;
    if execution.limits.pairs {
        return Err(invalid("subset comparison cannot use pair mode"));
    }
    let RuleInputs {
        scenarios,
        properties,
        rules,
    } = RuleInputs::select(scenarios, properties, activations, rules)?;
    let all_cells = (1 << rules.len()) * scenarios.len() * properties.len();
    if all_cells > MAX_CELLS {
        return Err(invalid(format!(
            "sensitivity supports at most {MAX_CELLS} cells"
        )));
    }
    for scenario in &scenarios {
        let setting = derive_rule_setting(document, scenario, &properties, &rules)?;
        validate_activations(&setting, activations)?;
    }

    let guarantees: Vec<_> = properties
        .iter()
        .copied()
        .filter(|name| !activations.contains(name))
        .collect();
    let expected_cells = scenarios.len() * guarantees.len();
    let masks = ordered_subsets(&rules);
    let settings = (0..masks.len() * scenarios.len()).map(|row| {
        let scenario = scenarios[row / masks.len()];
        derive_rule_setting(document, scenario, &properties, &masks[row % masks.len()].1)
    });
    let checked = run_rows(settings, properties.len(), activations, execution)?;
    let universe = masks.len() - 1;
    let mut policies = masks
        .iter()
        .map(|(mask, removed)| Policy {
            enabled: selected_names(&rules, universe ^ mask)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            removed: removed.iter().copied().map(str::to_owned).collect(),
            rows: Vec::with_capacity(scenarios.len()),
            outcome: PolicyOutcome::Unresolved,
            completed_cells: 0,
            expected_cells,
            absent_trigger_cells: 0,
            minimal_sufficient: false,
            maximal_failing: false,
            verified_failure: None,
        })
        .collect::<Vec<_>>();

    for (row_index, row) in checked.rows.iter().enumerate() {
        let policy = &mut policies[row_index % masks.len()];
        policy.rows.push(row_index);
        for (cell_index, cell) in row.cells.iter().enumerate() {
            if cell.activation.is_some() {
                continue;
            }
            match outcome(cell) {
                Some(Outcome::Holds) => policy.completed_cells += 1,
                Some(Outcome::Violation) => {
                    policy.completed_cells += 1;
                    policy.outcome = PolicyOutcome::Failing;
                    if matches!(cell.evidence, RuleSensitivityEvidence::Verified { .. }) {
                        policy.verified_failure.get_or_insert(FailureLocation {
                            row: row_index,
                            cell: cell_index,
                        });
                    }
                }
                _ => {}
            }
            if cell
                .check
                .as_ref()
                .is_some_and(|check| check.trigger_finding() == QualityFinding::TriggerAbsent)
            {
                policy.absent_trigger_cells += 1;
            }
        }
    }
    for policy in &mut policies {
        if policy.outcome == PolicyOutcome::Unresolved && policy.completed_cells == expected_cells {
            policy.outcome = PolicyOutcome::Sufficient;
        }
    }
    certify_boundaries(&masks, &mut policies);

    Ok(RuleSubsetReport {
        checked,
        summary: SubsetSummary {
            rules: rules.into_iter().map(str::to_owned).collect(),
            scenarios: scenarios.into_iter().map(str::to_owned).collect(),
            properties: guarantees.into_iter().map(str::to_owned).collect(),
            policies,
        },
    })
}

pub(super) fn ordered_subsets<'a>(rules: &[&'a str]) -> Vec<(usize, Vec<&'a str>)> {
    let mut masks = (0..1 << rules.len())
        .map(|mask| (mask, selected_names(rules, mask)))
        .collect::<Vec<_>>();
    masks.sort_unstable_by(|(_, left), (_, right)| {
        left.len().cmp(&right.len()).then(left.cmp(right))
    });
    masks
}

fn selected_names<'a>(rules: &[&'a str], mask: usize) -> Vec<&'a str> {
    rules
        .iter()
        .enumerate()
        .filter_map(|(position, &rule)| (mask & (1 << position) != 0).then_some(rule))
        .collect()
}

fn certify_boundaries(masks: &[(usize, Vec<&str>)], policies: &mut [Policy]) {
    let complete = |policy: &Policy, outcome| {
        policy.outcome == outcome && policy.completed_cells == policy.expected_cells
    };
    for (index, (removed, _)) in masks.iter().enumerate() {
        // More removals means fewer enabled rules. Check every proper
        // inclusion, because removing rules can conceal a failure.
        policies[index].minimal_sufficient = complete(&policies[index], PolicyOutcome::Sufficient)
            && masks
                .iter()
                .zip(policies.iter())
                .all(|((other, _), policy)| {
                    removed == other
                        || removed & other != *removed
                        || complete(policy, PolicyOutcome::Failing)
                });
        policies[index].maximal_failing = complete(&policies[index], PolicyOutcome::Failing)
            && policies[index].verified_failure.is_some()
            && masks
                .iter()
                .zip(policies.iter())
                .all(|((other, _), policy)| {
                    removed == other
                        || removed & other != *other
                        || complete(policy, PolicyOutcome::Sufficient)
                });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn boundaries_match_independent_set_inclusion_with_unknowns() {
        let rules = ["left", "right"];
        let masks = ordered_subsets(&rules);
        let universe = masks.len() - 1;
        let outcomes = [
            PolicyOutcome::Sufficient,
            PolicyOutcome::Failing,
            PolicyOutcome::Unresolved,
        ];
        // Enumerate every two-rule assignment of holding, failing, and
        // unfinished outcomes. Compare every conclusion with an explicit
        // strict set inclusion check over the enabled rule names.
        for encoded in 0usize..81 {
            for replay_available in [false, true] {
                let mut policies = masks
                    .iter()
                    .enumerate()
                    .map(|(row, (mask, removed))| {
                        let verdict = outcomes[(encoded / 3usize.pow(row as u32)) % 3];
                        Policy {
                            enabled: selected_names(&rules, universe ^ mask)
                                .into_iter()
                                .map(str::to_owned)
                                .collect(),
                            removed: removed.iter().copied().map(str::to_owned).collect(),
                            rows: vec![row],
                            outcome: verdict,
                            completed_cells: usize::from(verdict != PolicyOutcome::Unresolved),
                            expected_cells: 1,
                            absent_trigger_cells: 0,
                            minimal_sufficient: false,
                            maximal_failing: false,
                            verified_failure: (verdict == PolicyOutcome::Failing
                                && replay_available)
                                .then_some(FailureLocation { row, cell: 0 }),
                        }
                    })
                    .collect::<Vec<_>>();
                certify_boundaries(&masks, &mut policies);
                for policy in &policies {
                    let enabled = policy.enabled.iter().collect::<BTreeSet<_>>();
                    let mut minimal = policy.outcome == PolicyOutcome::Sufficient;
                    let mut maximal = policy.outcome == PolicyOutcome::Failing && replay_available;
                    for other in &policies {
                        let candidate = other.enabled.iter().collect::<BTreeSet<_>>();
                        if candidate != enabled && candidate.is_subset(&enabled) {
                            minimal &= other.outcome == PolicyOutcome::Failing;
                        }
                        if candidate != enabled && candidate.is_superset(&enabled) {
                            maximal &= other.outcome == PolicyOutcome::Sufficient;
                        }
                    }
                    assert_eq!(policy.minimal_sufficient, minimal, "{policies:?}");
                    assert_eq!(policy.maximal_failing, maximal, "{policies:?}");
                }
            }
        }
    }
}
