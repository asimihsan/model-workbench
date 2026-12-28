use std::collections::BTreeSet;

use crate::{
    CheckOptions, CheckReport, Coverage, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document,
    Instance, ObservedCheck, Outcome, StorageMode, check_with_trigger_coverage, encode_trace,
    replay,
};

use crate::elaborate::{SelectedQuery, elaborate_with_storage};
use model_workbench_core::Query;

use super::{
    Changes, DerivedRuleSetting, MAX_PROPERTIES, MAX_REMOVALS, RuleSettingIdentity,
    derive_rule_setting, derive_setting, invalid, parameter_values, recreate_rule_setting,
    unique_sorted,
};

const MAX_ENVIRONMENTS: usize = 8;
const MAX_CELLS: usize = 512;
const MAX_SWEEP_VALUES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleSensitivityOptions {
    pub total_work_limit: u64,
    pub cell_work_limit: u64,
    pub pairs: bool,
}

impl Default for RuleSensitivityOptions {
    fn default() -> Self {
        Self {
            total_work_limit: DEFAULT_WORK_LIMIT,
            cell_work_limit: DEFAULT_WORK_LIMIT,
            pairs: false,
        }
    }
}

#[derive(Debug)]
pub struct RuleSensitivityReport {
    pub rows: Vec<RuleSensitivityRow>,
    /// Search work, verified replay work and allowances reserved by failed replays.
    pub charged_work: u64,
}

#[derive(Debug)]
pub struct RuleSensitivityRow {
    pub identity: RuleSettingIdentity,
    pub effective: Option<Instance>,
    pub cells: Vec<RuleSensitivityCell>,
}

#[derive(Debug)]
pub struct RuleSensitivityCell {
    pub property: String,
    /// An absent check means the shared or per-cell budget left it unstarted.
    pub check: Option<ObservedCheck>,
    pub evidence: RuleSensitivityEvidence,
    pub interaction: Option<RuleInteraction>,
    /// Present for a selected negative invariant that probes fault activation.
    pub activation: Option<FaultActivation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleInteraction {
    JointViolation,
    MaskedViolation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultActivation {
    Exercised,
    Unexercised,
    Unknown,
    Unstarted,
}

#[derive(Debug)]
pub enum RuleSensitivityEvidence {
    NotApplicable,
    Verified {
        trace: Vec<u8>,
        work: u64,
    },
    Incomplete {
        diagnostic: Diagnostic,
        /// Failed replay does not return an exact charge. Conservatively debit
        /// the remaining allowance so it cannot be spent on another cell.
        reserved_work: u64,
    },
}

/// Check the baseline and every single removal in lexical rule and property
/// order. Each attempted cell shares its allowance between search and replay.
pub fn check_rule_sensitivity(
    document: &Document,
    scenario: &str,
    properties: &[&str],
    rules: &[&str],
    options: RuleSensitivityOptions,
) -> Result<RuleSensitivityReport, Diagnostic> {
    compare_rule_sensitivity(document, &[scenario], properties, rules, options)
}

/// Compare the same removals in each listed scenario under one shared allowance.
pub fn compare_rule_sensitivity(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    rules: &[&str],
    options: RuleSensitivityOptions,
) -> Result<RuleSensitivityReport, Diagnostic> {
    compare_rule_sensitivity_with_activations(document, scenarios, properties, &[], rules, options)
}

/// Probe fault activation with explicitly authored state invariants. A probe
/// must assert that the fault has not occurred. Its violation witnesses
/// exercise of the fault and is distinct from a failed design guarantee.
pub fn compare_rule_sensitivity_with_activations(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    rules: &[&str],
    options: RuleSensitivityOptions,
) -> Result<RuleSensitivityReport, Diagnostic> {
    if scenarios.is_empty() || scenarios.len() > MAX_ENVIRONMENTS {
        return Err(invalid(format!("select 1 to {MAX_ENVIRONMENTS} scenarios")));
    }
    if properties.is_empty() || properties.len().saturating_add(activations.len()) > MAX_PROPERTIES
    {
        return Err(invalid(format!(
            "select at least one guarantee and at most {MAX_PROPERTIES} guarantees and activation invariants in total"
        )));
    }
    let properties = [properties, activations].concat();
    let properties = unique_sorted(&properties, "property")?;
    if rules.is_empty() || rules.len() > MAX_REMOVALS {
        return Err(invalid(format!("select 1 to {MAX_REMOVALS} rules")));
    }
    let scenarios = unique_sorted(scenarios, "scenario")?;
    let rules = unique_sorted(rules, "rule")?;
    let pairs = if options.pairs {
        rules.len() * (rules.len() - 1) / 2
    } else {
        0
    };
    let rows_per_scenario = 1 + rules.len() + pairs;
    if rows_per_scenario * scenarios.len() * properties.len() > MAX_CELLS {
        return Err(invalid(format!(
            "sensitivity supports at most {MAX_CELLS} cells"
        )));
    }
    let mut removals = Vec::with_capacity(rows_per_scenario);
    removals.push(Vec::new());
    removals.extend(rules.iter().map(|&rule| vec![rule]));
    let mut singles = Vec::with_capacity(pairs);
    if options.pairs {
        for (first, &a) in rules.iter().enumerate() {
            for (second, &b) in rules.iter().enumerate().skip(first + 1) {
                removals.push(vec![a, b]);
                singles.push((first + 1, second + 1));
            }
        }
    }
    // Validate all requested names and fairness dependencies before doing any search.
    for &scenario in &scenarios {
        let validation = derive_rule_setting(document, scenario, &properties, &rules)?;
        validate_activations(&validation, activations)?;
    }
    let mut charged_work = 0;
    let mut rows = Vec::with_capacity(rows_per_scenario * scenarios.len());
    for scenario in scenarios {
        let start = rows.len();
        for removed in &removals {
            let setting = derive_rule_setting(document, scenario, &properties, removed)?;
            rows.push(run_row(setting, activations, options, &mut charged_work)?);
        }
        classify_pairs(&mut rows[start..], rules.len() + 1, &singles);
    }
    Ok(RuleSensitivityReport { rows, charged_work })
}

/// Compare one typed parameter across scenarios. Each scenario is checked at
/// its baseline first, then at the other requested values in caller order.
pub fn sweep_rule_parameter(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    constant: &str,
    labels: &[&str],
    options: RuleSensitivityOptions,
) -> Result<RuleSensitivityReport, Diagnostic> {
    if scenarios.is_empty() || scenarios.len() > MAX_ENVIRONMENTS {
        return Err(invalid(format!("select 1 to {MAX_ENVIRONMENTS} scenarios")));
    }
    if properties.is_empty() || properties.len().saturating_add(activations.len()) > MAX_PROPERTIES
    {
        return Err(invalid(format!(
            "select at least one guarantee and at most {MAX_PROPERTIES} guarantees and activation invariants in total"
        )));
    }
    if options.pairs || labels.is_empty() || labels.len() > MAX_SWEEP_VALUES {
        return Err(invalid(format!(
            "select 1 to {MAX_SWEEP_VALUES} parameter values without rule pairs"
        )));
    }
    let values = parameter_values(document, constant, labels)?;
    if values.iter().collect::<BTreeSet<_>>().len() != values.len() {
        return Err(invalid(format!("duplicate value for parameter {constant}")));
    }
    let scenarios = unique_sorted(scenarios, "scenario")?;
    let properties = [properties, activations].concat();
    let properties = unique_sorted(&properties, "property")?;
    let mut baselines = Vec::with_capacity(scenarios.len());
    for scenario in scenarios {
        let baseline = derive_setting(
            document,
            scenario,
            &properties,
            Changes::Parameter {
                name: constant,
                value: None,
            },
        )?;
        validate_activations(&baseline, activations)?;
        baselines.push(baseline.identity);
    }
    let cell_count = baselines
        .iter()
        .map(|identity| {
            let baseline = &identity
                .parameter
                .as_ref()
                .expect("validated parameter")
                .value;
            (values.len() + usize::from(!values.contains(baseline))) * properties.len()
        })
        .sum::<usize>();
    if cell_count > MAX_CELLS {
        return Err(invalid(format!(
            "sensitivity supports at most {MAX_CELLS} cells"
        )));
    }

    // Validate each derived source and its fairness dependencies before starting
    // the metered search, retaining only its replay recipe.
    let mut identities = Vec::new();
    for baseline in baselines {
        let original = baseline
            .parameter
            .as_ref()
            .expect("validated parameter")
            .value
            .clone();
        let scenario = baseline.scenario.clone();
        identities.push(baseline);
        for value in values.iter().filter(|value| **value != original) {
            identities.push(
                derive_setting(
                    document,
                    &scenario,
                    &properties,
                    Changes::Parameter {
                        name: constant,
                        value: Some(value),
                    },
                )?
                .identity,
            );
        }
    }
    let mut charged_work = 0;
    let mut rows = Vec::with_capacity(identities.len());
    for identity in identities {
        let setting = recreate_rule_setting(document, &identity)?;
        rows.push(run_row(setting, activations, options, &mut charged_work)?);
    }
    Ok(RuleSensitivityReport { rows, charged_work })
}

fn validate_activations(
    setting: &DerivedRuleSetting,
    activations: &[&str],
) -> Result<(), Diagnostic> {
    for &property in activations {
        let selected = elaborate_with_storage(
            setting.document.tree.root(),
            &setting.identity.derived_scenario,
            property,
            StorageMode::Auto,
        )?;
        if !matches!(
            selected.plan,
            SelectedQuery::Behavior {
                query: Query::Invariant(_),
                ..
            }
        ) {
            return Err(invalid(format!(
                "activation probe {property} requires a state invariant"
            )));
        }
    }
    Ok(())
}

fn run_row(
    setting: DerivedRuleSetting,
    activations: &[&str],
    options: RuleSensitivityOptions,
    charged_work: &mut u64,
) -> Result<RuleSensitivityRow, Diagnostic> {
    let mut cells = Vec::with_capacity(setting.identity.properties.len());
    for property in &setting.identity.properties {
        let allowance = options
            .cell_work_limit
            .min(options.total_work_limit - *charged_work);
        let mut cell = RuleSensitivityCell {
            property: property.clone(),
            check: None,
            evidence: RuleSensitivityEvidence::NotApplicable,
            interaction: None,
            activation: activations
                .contains(&property.as_str())
                .then_some(FaultActivation::Unstarted),
        };
        if allowance != 0 {
            let observed = check_with_trigger_coverage(
                &setting.document,
                &setting.identity.derived_scenario,
                property,
                None,
                &CheckOptions {
                    work_limit: Some(allowance),
                    ..Default::default()
                },
            );
            *charged_work += observed.work;
            if let Ok(result) = &observed.result
                && result.witness.is_some()
            {
                let (evidence, charge) =
                    verify_evidence(&setting.document, result, allowance - observed.work)?;
                cell.evidence = evidence;
                *charged_work += charge;
            }
            if cell.activation.is_some() {
                cell.activation = Some(match &observed.result {
                    Ok(report) if report.outcome == Outcome::Violation => {
                        FaultActivation::Exercised
                    }
                    Ok(report)
                        if report.outcome == Outcome::Holds
                            && report.coverage == Coverage::Labeled
                            && report.stats.states != 0 =>
                    {
                        FaultActivation::Unexercised
                    }
                    _ => FaultActivation::Unknown,
                });
            }
            cell.check = Some(observed);
        }
        cells.push(cell);
    }
    Ok(RuleSensitivityRow {
        identity: setting.identity,
        effective: setting.effective,
        cells,
    })
}

fn classify_pairs(rows: &mut [RuleSensitivityRow], singles_len: usize, pairs: &[(usize, usize)]) {
    let (singles, combined) = rows.split_at_mut(singles_len);
    for (row, &(a, b)) in combined.iter_mut().zip(pairs) {
        for (index, cell) in row.cells.iter_mut().enumerate() {
            if cell.activation.is_some()
                || outcome(&singles[0].cells[index]) != Some(Outcome::Holds)
            {
                continue;
            }
            let a = outcome(&singles[a].cells[index]);
            let b = outcome(&singles[b].cells[index]);
            cell.interaction = match (a, b, outcome(cell)) {
                (Some(Outcome::Holds), Some(Outcome::Holds), Some(Outcome::Violation)) => {
                    Some(RuleInteraction::JointViolation)
                }
                (
                    Some(Outcome::Violation),
                    Some(Outcome::Holds | Outcome::Violation),
                    Some(Outcome::Holds),
                )
                | (Some(Outcome::Holds), Some(Outcome::Violation), Some(Outcome::Holds)) => {
                    Some(RuleInteraction::MaskedViolation)
                }
                _ => None,
            };
        }
    }
}

fn outcome(cell: &RuleSensitivityCell) -> Option<Outcome> {
    cell.check
        .as_ref()?
        .result
        .as_ref()
        .ok()
        .map(|result| result.outcome)
}

fn verify_evidence(
    document: &Document,
    result: &CheckReport,
    allowance: u64,
) -> Result<(RuleSensitivityEvidence, u64), Diagnostic> {
    let trace = match encode_trace(result) {
        Ok(trace) => trace,
        Err(diagnostic) if diagnostic.kind == DiagnosticKind::Cutoff => {
            return Ok((
                RuleSensitivityEvidence::Incomplete {
                    diagnostic,
                    reserved_work: 0,
                },
                0,
            ));
        }
        Err(diagnostic) => return Err(diagnostic),
    };
    match replay(document, &trace, Some(allowance)) {
        Ok(verified) => Ok((
            RuleSensitivityEvidence::Verified {
                trace,
                work: verified.work,
            },
            verified.work,
        )),
        Err(diagnostic) if diagnostic.kind == DiagnosticKind::Cutoff => Ok((
            RuleSensitivityEvidence::Incomplete {
                diagnostic,
                reserved_work: allowance,
            },
            allowance,
        )),
        Err(diagnostic) => Err(diagnostic),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Outcome, TRACE_BYTE_LIMIT, check, prepare};

    #[test]
    fn oversized_evidence_is_unresolved_without_reserving_replay_work() {
        let document = prepare(
            "model Example { var bit: Bool init { bit == false } invariant Enabled = bit scenario S {} check Enabled in S }",
        ).unwrap();
        let mut result = check(&document, "S", "Enabled", None).unwrap();
        result.selection.model = "x".repeat(TRACE_BYTE_LIMIT);
        let (evidence, charge) = verify_evidence(&document, &result, 1_000).unwrap();
        assert_eq!(result.outcome, Outcome::Violation);
        assert_eq!(charge, 0);
        assert!(matches!(
            evidence,
            RuleSensitivityEvidence::Incomplete {
                reserved_work: 0,
                ..
            }
        ));
    }
}
