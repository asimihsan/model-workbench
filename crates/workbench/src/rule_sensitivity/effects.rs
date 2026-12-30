use std::sync::Arc;

use model_workbench_protocol::sensitivity::EffectSuppression;

use crate::{
    Diagnostic, Document, StorageMode,
    elaborate::{Elaboration, SelectedQuery},
    prepare,
};

use super::{
    Changes, DerivedRuleSetting, MAX_ENVIRONMENTS, MAX_PROPERTIES, RuleSensitivityExecution,
    RuleSensitivityReport, derive_rule_setting, invalid, matrix::MAX_CELLS, select_setting,
    unique_sorted, workers::run_rows,
};

const MAX_EFFECT_LABEL_BYTES: usize = 1024 * 1024;

/// Conditional Boolean effects selected by their elaborated action and targets.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConditionalEffects {
    pub action: Arc<str>,
    pub targets: Vec<String>,
}

/// Inspect supported groups of updates for an exact behavioral selection.
///
/// The inventory covers Boolean assignments whose fallback reads their
/// original target and whose condition fits the supported expression fragment.
/// Calls, quantifiers and conditions beyond the discovery bounds are omitted.
/// A match describes a source condition. Reachability, successful effects and
/// the consequences of losing an effect require separate verification.
pub fn conditional_effects(
    document: &Document,
    scenario: &str,
    property: &str,
) -> Result<Vec<ConditionalEffects>, Diagnostic> {
    let selection =
        Elaboration::read(document.tree.root())?.select(scenario, property, StorageMode::Auto)?;
    let model = match &selection.plan {
        SelectedQuery::Behavior { model, .. } => model.as_ref(),
        SelectedQuery::Temporal { model, .. } => model.as_ref(),
        SelectedQuery::Structural { .. } => {
            return Err(invalid("conditional effects require a behavioral property"));
        }
    };
    let names = selection
        .actions
        .iter()
        .map(|action| Arc::<str>::from(action.name.as_str()))
        .collect::<Vec<_>>();
    Ok(model
        .conditional_effect_groups()
        .into_iter()
        .map(|group| ConditionalEffects {
            action: Arc::clone(&names[group.action]),
            targets: group
                .targets
                .into_iter()
                .map(|slot| selection.variables[slot].clone())
                .collect(),
        })
        .collect())
}

/// Compare the original design and each supported lost effect, individually
/// and for all writes in a group, under the selected scenarios.
pub fn compare_effect_suppressions(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    execution: RuleSensitivityExecution,
) -> Result<RuleSensitivityReport, Diagnostic> {
    execution.validate()?;
    if !(1..=MAX_ENVIRONMENTS).contains(&scenarios.len())
        || !(1..=MAX_PROPERTIES).contains(&properties.len())
        || execution.limits.pairs
    {
        return Err(invalid(format!(
            "select 1 to {MAX_ENVIRONMENTS} scenarios and 1 to {MAX_PROPERTIES} properties without pairwise rule removal"
        )));
    }
    let scenarios = unique_sorted(scenarios, "scenario")?;
    let properties = unique_sorted(properties, "property")?;
    let baseline = derive_rule_setting(document, scenarios[0], &properties, &[])?;
    let groups = conditional_effects(&baseline.document, scenarios[0], properties[0])?;
    if groups.is_empty() {
        return Err(invalid(
            "no supported conditional effect groups: expected Boolean writes sharing a simple condition and retaining their own values on failure",
        ));
    }
    let rows_per_scenario = 1 + groups
        .iter()
        .map(|group| group.targets.len() + 1)
        .sum::<usize>();
    if rows_per_scenario > MAX_CELLS / scenarios.len() / properties.len() {
        return Err(invalid(format!(
            "sensitivity supports at most {MAX_CELLS} cells"
        )));
    }
    let label_bytes = groups
        .iter()
        .map(|group| {
            (group.targets.len() + 1) * group.action.len()
                + 2 * group.targets.iter().map(String::len).sum::<usize>()
        })
        .sum::<usize>();
    if label_bytes > MAX_EFFECT_LABEL_BYTES / scenarios.len() {
        return Err(invalid(
            "conditional effect labels exceed the report size limit",
        ));
    }
    let mut settings = vec![None];
    for group in groups {
        for target in &group.targets {
            settings.push(Some(EffectSuppression {
                action: group.action.to_string(),
                targets: vec![target.clone()],
            }));
        }
        settings.push(Some(EffectSuppression {
            action: group.action.to_string(),
            targets: group.targets,
        }));
    }
    // Validate each selection and each complete group's replacement before
    // charging search work. A single loss uses the same validated replacement
    // at one of those sites, with at most the full group's source growth.
    for &scenario in &scenarios {
        for group in settings
            .iter()
            .flatten()
            .filter(|loss| loss.targets.len() > 1)
        {
            let baseline = derive_rule_setting(document, scenario, &properties, &[])?;
            derive_effect_setting(baseline, group)?;
        }
    }
    let rows = (0..rows_per_scenario * scenarios.len()).map(|index| {
        let scenario = scenarios[index / rows_per_scenario];
        let baseline = derive_rule_setting(document, scenario, &properties, &[])?;
        match &settings[index % rows_per_scenario] {
            Some(suppression) => derive_effect_setting(baseline, suppression),
            None => Ok(baseline),
        }
    });
    run_rows(rows, properties.len(), &[], execution)
}

pub(super) fn derive_effect_setting(
    mut baseline: DerivedRuleSetting,
    suppression: &EffectSuppression,
) -> Result<DerivedRuleSetting, Diagnostic> {
    let scenario = &baseline.identity.scenario;
    let properties: Vec<_> = baseline
        .identity
        .properties
        .iter()
        .map(String::as_str)
        .collect();
    let groups = conditional_effects(&baseline.document, scenario, properties[0])?;
    let supported = groups.iter().any(|group| {
        *group.action == suppression.action
            && (group.targets == suppression.targets
                || matches!(suppression.targets.as_slice(), [target] if group.targets.contains(target)))
    });
    if !supported {
        return Err(invalid(
            "effect selection does not identify one supported group or a single member",
        ));
    }

    let elaboration = Elaboration::read(baseline.document.tree.root())?;
    let writes = elaboration
        .action_write_spans(&suppression.action)
        .ok_or_else(|| invalid("suppressed action does not have named writes"))?;
    let mut spans = writes
        .filter(|(target, _)| suppression.targets.iter().any(|name| name == target))
        .collect::<Vec<_>>();
    if spans.len() != suppression.targets.len() {
        return Err(invalid(
            "could not locate every selected write in the model source",
        ));
    }
    spans.sort_unstable_by_key(|(_, span)| std::cmp::Reverse(span.start));
    let mut source = baseline.source.clone();
    for (target, span) in spans {
        // Evaluate the original expression once, including any error on its
        // selected branch. Both outcomes then retain the current value.
        let replacement = format!(
            "if ({}) then {target} else ({target})",
            &source[span.clone()]
        );
        source.replace_range(span, &replacement);
    }

    let document = prepare(&source)?;
    let (expected, _) = select_setting(&elaboration, scenario, &properties, Changes::Rules(&[]))?;
    let derived = Elaboration::read(document.tree.root())?;
    let (actual, _) = select_setting(&derived, scenario, &properties, Changes::Rules(&[]))?;
    if expected != actual {
        return Err(invalid(
            "derived effect setting changed selected bindings or scope",
        ));
    }
    baseline.identity.version = 4;
    baseline.identity.derived_source_sha256 = document.source_sha256().to_owned();
    baseline.identity.effect_suppression = Some(suppression.clone());
    baseline.document = document;
    baseline.source = source;
    Ok(baseline)
}
