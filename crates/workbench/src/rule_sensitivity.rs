//! Derive one bounded safeguard setting and bind its evidence to the original source.

mod effects;
mod events;
pub use effects::{ConditionalEffects, compare_effect_suppressions, conditional_effects};
mod matrix;
mod measures;
mod progress;
mod subsets;
mod sweep;
mod workers;

pub use events::{
    EventParameterSweep, EventSubsetReport, EventSwitch, compare_event_parameter,
    compare_event_subsets,
};
pub use matrix::{
    FaultActivation, RuleInteraction, RuleSensitivityCell, RuleSensitivityEvidence,
    RuleSensitivityOptions, RuleSensitivityReport, RuleSensitivityRow, check_rule_sensitivity,
    compare_rule_sensitivity, compare_rule_sensitivity_with_activations,
    compare_rule_sensitivity_with_jobs,
};

pub use progress::{RuleSensitivityProgress, with_rule_sensitivity_progress};
pub use subsets::{RuleSubsetReport, compare_rule_subsets, compare_rule_subsets_with_jobs};
pub use sweep::{sweep_rule_parameter, sweep_rule_parameter_with_jobs};
pub use workers::{MAX_SENSITIVITY_JOBS, RuleSensitivityExecution};

use std::{collections::BTreeSet, fmt::Write as _};

use model_workbench_core as core;
use serde::{Deserialize, Serialize};

use crate::{
    Binding, Diagnostic, DiagnosticKind, Document, Instance, ReplayReport, SelectionInfo,
    StorageMode, Value, append_checks, append_model_declarations,
    elaborate::{Elaboration, SelectedQuery, parameter_values, rule_query_names},
    prepare, replay,
    report::selection,
};

const MAX_PROPERTIES: usize = 16;
const MAX_REMOVALS: usize = 16;
const MAX_ENVIRONMENTS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct RuleSettingIdentity {
    pub version: u8,
    pub source_sha256: String,
    pub derived_source_sha256: String,
    pub scenario: String,
    pub derived_scenario: String,
    pub properties: Vec<String>,
    pub removed: Vec<String>,
    /// Complete selected Boolean assignment for a version 3 event setting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub event_bindings: Vec<Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter: Option<Binding>,
    /// The action declaration and assignments changed by a version 4 setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect_suppression: Option<model_workbench_protocol::sensitivity::EffectSuppression>,
}

#[derive(Debug)]
#[non_exhaustive]
pub struct DerivedRuleSetting {
    pub source: String,
    pub document: Document,
    pub identity: RuleSettingIdentity,
    effective: Option<Instance>,
}

fn invalid(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}

#[derive(Clone, Copy)]
enum Changes<'a> {
    Rules(&'a [&'a str]),
    Events {
        switches: &'a [Binding],
        parameter: Option<&'a Binding>,
    },
    Parameter {
        name: &'a str,
        value: Option<&'a Value>,
    },
}

/// Derive an isolated child scenario for an explicitly selected set of enabled
/// Boolean safeguards. An empty removal set describes the baseline.
pub fn derive_rule_setting(
    document: &Document,
    scenario: &str,
    properties: &[&str],
    removed: &[&str],
) -> Result<DerivedRuleSetting, Diagnostic> {
    if removed.len() > MAX_REMOVALS {
        return Err(invalid(format!("select at most {MAX_REMOVALS} rules")));
    }
    let removed = unique_sorted(removed, "rule")?;
    derive_setting(document, scenario, properties, Changes::Rules(&removed))
}

fn derive_setting(
    document: &Document,
    scenario: &str,
    properties: &[&str],
    changes: Changes<'_>,
) -> Result<DerivedRuleSetting, Diagnostic> {
    if properties.is_empty() || properties.len() > MAX_PROPERTIES {
        return Err(invalid(format!("select 1 to {MAX_PROPERTIES} properties")));
    }
    let properties = unique_sorted(properties, "property")?;
    let names = rule_query_names(document, scenario, &properties)?;
    let original = document.tree.source();
    let baseline = if names.missing.is_empty() {
        None
    } else {
        Some(append_checks(original, document, &names.missing)?)
    };
    let baseline_document = baseline.as_ref().map_or(document, |(_, prepared)| prepared);
    let base = Elaboration::read(baseline_document.tree.root())?;
    let (expected, changed) = select_setting(&base, scenario, &properties, changes)?;
    let parameter = match changes {
        Changes::Parameter { name, .. } => expected
            .bindings
            .iter()
            .find(|binding| binding.name == name)
            .cloned(),
        Changes::Events { parameter, .. } => parameter.cloned(),
        Changes::Rules(_) => None,
    };
    let (derived_scenario, source, derived) = if changed.is_empty() {
        let (source, prepared) = match baseline {
            Some(pair) => pair,
            None => (original.to_owned(), prepare(original)?),
        };
        (scenario.to_owned(), source, prepared)
    } else {
        let child = names.child;
        let source = append_model_declarations(original, document, |output, newline| {
            writeln_with(
                output,
                newline,
                format_args!("  scenario {child} extends {scenario} {{"),
            );
            match changes {
                Changes::Rules(removed) => {
                    for rule in removed {
                        writeln_with(output, newline, format_args!("    bind {rule} = false"));
                    }
                }
                Changes::Events {
                    switches,
                    parameter,
                } => {
                    for binding in switches.iter().chain(parameter) {
                        if changed.contains(&binding.name.as_str()) {
                            writeln_with(
                                output,
                                newline,
                                format_args!("    bind {} = {}", binding.name, binding.value),
                            );
                        }
                    }
                }
                Changes::Parameter { .. } => {
                    let binding = parameter.as_ref().expect("validated parameter binding");
                    writeln_with(
                        output,
                        newline,
                        format_args!("    bind {} = {}", binding.name, binding.value),
                    );
                }
            }
            writeln_with(output, newline, format_args!("  }}"));
            for property in &properties {
                writeln_with(
                    output,
                    newline,
                    format_args!("  check {property} in {child}"),
                );
            }
        })?;
        let derived = prepare(&source)?;
        let elaboration = Elaboration::read(derived.tree.root())?;
        let (mut derived_selection, _) =
            select_setting(&elaboration, &child, &properties, Changes::Rules(&[]))?;
        derived_selection.scenario = scenario.to_owned();
        if derived_selection != expected {
            return Err(invalid(
                "derived scenario changed bindings or scope outside the selected setting",
            ));
        }
        (child, source, derived)
    };

    let event_bindings = match changes {
        Changes::Events { switches, .. } => switches.to_vec(),
        _ => vec![],
    };
    let effective = (parameter.is_some() || !event_bindings.is_empty()).then_some(Instance {
        scope: expected.scope,
        bindings: expected.bindings,
    });
    Ok(DerivedRuleSetting {
        effective,
        identity: RuleSettingIdentity {
            version: match changes {
                Changes::Rules(_) => 1,
                Changes::Parameter { .. } => 2,
                Changes::Events {
                    parameter: None, ..
                } => 3,
                Changes::Events {
                    parameter: Some(_), ..
                } => 5,
            },
            event_bindings,
            source_sha256: document.source_sha256().to_owned(),
            derived_source_sha256: derived.source_sha256().to_owned(),
            scenario: scenario.to_owned(),
            derived_scenario,
            properties: properties.into_iter().map(str::to_owned).collect(),
            removed: match changes {
                Changes::Rules(rules) => rules.iter().map(|&rule| rule.to_owned()).collect(),
                Changes::Parameter { .. } | Changes::Events { .. } => Vec::new(),
            },
            parameter,
            effect_suppression: None,
        },
        document: derived,
        source,
    })
}

struct RuleInputs<'a> {
    scenarios: Vec<&'a str>,
    properties: Vec<&'a str>,
    rules: Vec<&'a str>,
}

impl<'a> RuleInputs<'a> {
    fn select(
        scenarios: &[&'a str],
        properties: &[&'a str],
        activations: &[&'a str],
        rules: &[&'a str],
    ) -> Result<Self, Diagnostic> {
        if scenarios.is_empty() || scenarios.len() > MAX_ENVIRONMENTS {
            return Err(invalid(format!("select 1 to {MAX_ENVIRONMENTS} scenarios")));
        }
        if properties.is_empty()
            || properties.len().saturating_add(activations.len()) > MAX_PROPERTIES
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
        Ok(Self {
            scenarios,
            properties,
            rules,
        })
    }
}

fn unique_sorted<'a>(names: &[&'a str], kind: &str) -> Result<Vec<&'a str>, Diagnostic> {
    let mut seen = BTreeSet::new();
    for &name in names {
        if !seen.insert(name) {
            return Err(invalid(format!("duplicate {kind} {name}")));
        }
    }
    Ok(seen.into_iter().collect())
}

fn select_setting<'a>(
    elaboration: &Elaboration<'_>,
    scenario: &str,
    properties: &[&str],
    changes: Changes<'a>,
) -> Result<(SelectionInfo, Vec<&'a str>), Diagnostic> {
    let mut effective = None;
    let mut changed_names = Vec::new();
    for &property in properties {
        let selected = elaboration.select(scenario, property, StorageMode::Auto)?;
        if !matches!(
            selected.plan,
            SelectedQuery::Behavior {
                query: core::Query::Invariant(_) | core::Query::TransitionInvariant(_),
                ..
            } | SelectedQuery::Temporal { .. }
        ) {
            return Err(invalid(
                "sensitivity requires a state invariant, action invariant, or temporal property",
            ));
        }
        if selected.constants.iter().any(|(_, value)| value.is_none()) {
            return Err(invalid("sensitivity requires a fully bound scenario"));
        }
        if effective.is_none() {
            let mut chosen = selection(&selected, scenario, property);
            changed_names = apply_changes(&mut chosen, changes)?;
            effective = Some(chosen);
        }
        if !changed_names.is_empty()
            && let SelectedQuery::Temporal { query, .. } = &selected.plan
        {
            let changed: Vec<_> = selected
                .constants
                .iter()
                .map(|(name, _)| changed_names.contains(&name.as_str()))
                .collect();
            if !query.fairness_ignores_constants(&changed) {
                return Err(Diagnostic::new(
                    DiagnosticKind::Unsupported,
                    format!("cannot certify unchanged fairness arguments for {property}"),
                ));
            }
        }
    }
    Ok((
        effective.expect("at least one property was validated"),
        changed_names,
    ))
}

fn apply_changes<'a>(
    effective: &mut SelectionInfo,
    changes: Changes<'a>,
) -> Result<Vec<&'a str>, Diagnostic> {
    match changes {
        Changes::Rules(removed) => {
            for &rule in removed {
                let binding = effective
                    .bindings
                    .iter_mut()
                    .find(|binding| binding.name == rule)
                    .ok_or_else(|| invalid(format!("unknown rule {rule}")))?;
                match binding.value {
                    Value::Bool(true) => binding.value = Value::Bool(false),
                    Value::Bool(false) => {
                        return Err(invalid(format!("rule {rule} is already disabled")));
                    }
                    _ => return Err(invalid(format!("rule {rule} must be Boolean"))),
                }
            }
            Ok(removed.to_vec())
        }
        Changes::Events {
            switches,
            parameter,
        } => {
            let mut changed = Vec::new();
            for requested in switches {
                let binding = effective
                    .bindings
                    .iter_mut()
                    .find(|b| b.name == requested.name)
                    .ok_or_else(|| invalid(format!("unknown event switch {}", requested.name)))?;
                if !matches!(
                    (&binding.value, &requested.value),
                    (Value::Bool(_), Value::Bool(_))
                ) {
                    return Err(invalid(format!(
                        "event switch {} must be Boolean",
                        requested.name
                    )));
                }
                if binding.value != requested.value {
                    binding.value = requested.value.clone();
                    changed.push(requested.name.as_str());
                }
            }
            if let Some(requested) = parameter {
                let binding = effective
                    .bindings
                    .iter_mut()
                    .find(|b| b.name == requested.name)
                    .ok_or_else(|| {
                        invalid(format!("unknown event parameter {}", requested.name))
                    })?;
                if !matches!(
                    (&binding.value, &requested.value),
                    (Value::Atom(current), Value::Atom(next)) if current.sort == next.sort
                ) {
                    return Err(invalid(format!(
                        "event parameter {} must use its declared fieldless enum",
                        requested.name
                    )));
                }
                if binding.value != requested.value {
                    binding.value = requested.value.clone();
                    changed.push(requested.name.as_str());
                }
            }
            Ok(changed)
        }
        Changes::Parameter { name, value } => {
            let binding = effective
                .bindings
                .iter_mut()
                .find(|binding| binding.name == name)
                .ok_or_else(|| invalid(format!("parameter {name} must be bound")))?;
            if let Some(value) = value
                && binding.value != *value
            {
                binding.value = value.clone();
                return Ok(vec![name]);
            }
            Ok(Vec::new())
        }
    }
}

fn writeln_with(output: &mut String, newline: &str, line: std::fmt::Arguments<'_>) {
    write!(output, "{line}{newline}").expect("infallible String write");
}

fn mismatch() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::InvalidReplay,
        "rule setting identity does not match",
    )
}

/// Recreate a setting, verifying its version and exact source identities.
pub fn recreate_rule_setting(
    document: &Document,
    identity: &RuleSettingIdentity,
) -> Result<DerivedRuleSetting, Diagnostic> {
    if identity.source_sha256 != document.source_sha256() {
        return Err(mismatch());
    }
    let properties: Vec<_> = identity.properties.iter().map(String::as_str).collect();
    let derived = match (identity.version, &identity.parameter) {
        (1, None) => {
            let removed: Vec<_> = identity.removed.iter().map(String::as_str).collect();
            derive_rule_setting(document, &identity.scenario, &properties, &removed)
        }
        (2, Some(parameter)) if identity.removed.is_empty() => {
            let label = match &parameter.value {
                Value::Bool(true) => "true",
                Value::Bool(false) => "false",
                Value::Atom(atom) => atom.name.as_str(),
                _ => return Err(mismatch()),
            };
            let values =
                parameter_values(document, &parameter.name, &[label]).map_err(|_| mismatch())?;
            if values.as_slice() != std::slice::from_ref(&parameter.value) {
                return Err(mismatch());
            }
            derive_setting(
                document,
                &identity.scenario,
                &properties,
                Changes::Parameter {
                    name: &parameter.name,
                    value: Some(&parameter.value),
                },
            )
        }
        (3, None) | (5, Some(_))
            if identity.removed.is_empty()
                && (1..=MAX_REMOVALS).contains(&identity.event_bindings.len())
                && identity
                    .event_bindings
                    .windows(2)
                    .all(|pair| pair[0].name < pair[1].name) =>
        {
            if let Some(parameter) = &identity.parameter {
                let Value::Atom(atom) = &parameter.value else {
                    return Err(mismatch());
                };
                let values = parameter_values(document, &parameter.name, &[atom.name.as_str()])
                    .map_err(|_| mismatch())?;
                if values.as_slice() != std::slice::from_ref(&parameter.value) {
                    return Err(mismatch());
                }
            }
            derive_setting(
                document,
                &identity.scenario,
                &properties,
                Changes::Events {
                    switches: &identity.event_bindings,
                    parameter: identity.parameter.as_ref(),
                },
            )
        }
        (4, None) => {
            let suppression = identity.effect_suppression.as_ref().ok_or_else(mismatch)?;
            derive_rule_setting(document, &identity.scenario, &properties, &[])
                .and_then(|baseline| effects::derive_effect_setting(baseline, suppression))
        }
        _ => return Err(mismatch()),
    }
    .map_err(|_| mismatch())?;
    if &derived.identity != identity {
        return Err(mismatch());
    }
    Ok(derived)
}

/// Reconstruct the setting and replay only evidence of a selected query.
pub fn replay_rule_setting(
    document: &Document,
    identity: &RuleSettingIdentity,
    trace: &[u8],
    limit: Option<u64>,
) -> Result<ReplayReport, Diagnostic> {
    let derived = recreate_rule_setting(document, identity)?;
    let result = replay(&derived.document, trace, limit)?;
    if result.selection.scenario != identity.derived_scenario
        || !identity.properties.contains(&result.selection.property)
    {
        return Err(mismatch());
    }
    Ok(result)
}
