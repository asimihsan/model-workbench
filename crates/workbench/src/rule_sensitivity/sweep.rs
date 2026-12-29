//! Prepare typed parameter settings and preserve their original sweep order.

use std::collections::BTreeSet;

use crate::{Diagnostic, Document};

use super::{
    Changes, MAX_ENVIRONMENTS, MAX_PROPERTIES, RuleSensitivityOptions, RuleSensitivityReport,
    RuleSettingIdentity, derive_setting, invalid,
    matrix::{MAX_CELLS, validate_activations},
    parameter_values, recreate_rule_setting, unique_sorted,
    workers::{RuleSensitivityExecution, run_rows},
};

const MAX_SWEEP_VALUES: usize = 16;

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
    sweep_rule_parameter_with_jobs(
        document,
        scenarios,
        properties,
        activations,
        constant,
        labels,
        options.into(),
    )
}

/// Compare parameter settings using the shared sensitivity worker budget.
pub fn sweep_rule_parameter_with_jobs(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    constant: &str,
    labels: &[&str],
    execution: RuleSensitivityExecution,
) -> Result<RuleSensitivityReport, Diagnostic> {
    execution.validate()?;
    let identities = sweep_identities(
        document,
        scenarios,
        properties,
        activations,
        constant,
        labels,
        execution.limits,
    )?;
    let settings = identities
        .iter()
        .map(|identity| recreate_rule_setting(document, identity));
    run_rows(
        settings,
        properties.len() + activations.len(),
        activations,
        execution,
    )
}

fn sweep_identities(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    constant: &str,
    labels: &[&str],
    options: RuleSensitivityOptions,
) -> Result<Vec<RuleSettingIdentity>, Diagnostic> {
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
    Ok(identities)
}
