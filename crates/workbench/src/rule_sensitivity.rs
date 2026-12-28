//! Derive one bounded safeguard setting and bind its evidence to the original source.

mod matrix;

pub use matrix::{
    FaultActivation, RuleInteraction, RuleSensitivityCell, RuleSensitivityEvidence,
    RuleSensitivityOptions, RuleSensitivityReport, RuleSensitivityRow, check_rule_sensitivity,
    compare_rule_sensitivity, compare_rule_sensitivity_with_activations,
};

use std::{collections::BTreeSet, fmt::Write as _};

use model_workbench_core as core;
use serde::{Deserialize, Serialize};

use crate::{
    Diagnostic, DiagnosticKind, Document, ReplayReport, SelectionInfo, StorageMode, Value,
    append_checks, append_model_declarations,
    elaborate::{Elaboration, SelectedQuery, rule_query_names},
    prepare, replay,
    report::selection,
};

const MAX_PROPERTIES: usize = 16;
const MAX_REMOVALS: usize = 16;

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
}

#[derive(Debug)]
#[non_exhaustive]
pub struct DerivedRuleSetting {
    pub source: String,
    pub document: Document,
    pub identity: RuleSettingIdentity,
}

fn invalid(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}

/// Derive an isolated child scenario for an explicitly selected set of enabled
/// Boolean safeguards. An empty removal set describes the baseline.
pub fn derive_rule_setting(
    document: &Document,
    scenario: &str,
    properties: &[&str],
    removed: &[&str],
) -> Result<DerivedRuleSetting, Diagnostic> {
    if properties.is_empty() || properties.len() > MAX_PROPERTIES {
        return Err(invalid(format!("select 1 to {MAX_PROPERTIES} properties")));
    }
    if removed.len() > MAX_REMOVALS {
        return Err(invalid(format!("select at most {MAX_REMOVALS} rules")));
    }
    let properties = unique_sorted(properties, "property")?;
    let removed = unique_sorted(removed, "rule")?;
    let names = rule_query_names(document, scenario, &properties)?;
    let original = document.tree.source();
    let baseline = if names.missing.is_empty() {
        None
    } else {
        Some(append_checks(original, document, &names.missing)?)
    };
    let baseline_document = baseline.as_ref().map_or(document, |(_, prepared)| prepared);
    let base = Elaboration::read(baseline_document.tree.root())?;
    let expected = select_setting(&base, scenario, &properties, &removed)?;
    let (derived_scenario, source, derived) = if removed.is_empty() {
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
            for rule in &removed {
                writeln_with(output, newline, format_args!("    bind {rule} = false"));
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
        let mut derived_selection = select_setting(&elaboration, &child, &properties, &[])?;
        derived_selection.scenario = scenario.to_owned();
        if derived_selection != expected {
            return Err(invalid(
                "derived scenario changed bindings or scope outside the selected rules",
            ));
        }
        (child, source, derived)
    };

    Ok(DerivedRuleSetting {
        identity: RuleSettingIdentity {
            version: 1,
            source_sha256: document.source_sha256().to_owned(),
            derived_source_sha256: derived.source_sha256().to_owned(),
            scenario: scenario.to_owned(),
            derived_scenario,
            properties: properties.into_iter().map(str::to_owned).collect(),
            removed: removed.into_iter().map(str::to_owned).collect(),
        },
        document: derived,
        source,
    })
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

fn select_setting(
    elaboration: &Elaboration<'_>,
    scenario: &str,
    properties: &[&str],
    removed: &[&str],
) -> Result<SelectionInfo, Diagnostic> {
    let mut effective = None;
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
        if !removed.is_empty()
            && let SelectedQuery::Temporal { query, .. } = &selected.plan
        {
            let changed: Vec<_> = selected
                .constants
                .iter()
                .map(|(name, _)| removed.contains(&name.as_str()))
                .collect();
            if !query.fairness_ignores_constants(&changed) {
                return Err(Diagnostic::new(
                    DiagnosticKind::Unsupported,
                    format!("cannot certify unchanged fairness arguments for {property}"),
                ));
            }
        }
        if effective.is_none() {
            effective = Some(selection(&selected, scenario, property));
        }
    }
    let mut effective = effective.expect("at least one property was validated");
    for &rule in removed {
        let binding = effective
            .bindings
            .iter_mut()
            .find(|binding| binding.name == rule)
            .ok_or_else(|| invalid(format!("unknown rule {rule}")))?;
        match binding.value {
            Value::Bool(true) => binding.value = Value::Bool(false),
            Value::Bool(false) => return Err(invalid(format!("rule {rule} is already disabled"))),
            _ => return Err(invalid(format!("rule {rule} must be Boolean"))),
        }
    }
    Ok(effective)
}

fn writeln_with(output: &mut String, newline: &str, line: std::fmt::Arguments<'_>) {
    write!(output, "{line}{newline}").expect("infallible String write");
}

/// Reconstruct the setting and replay only evidence of a selected query.
pub fn replay_rule_setting(
    document: &Document,
    identity: &RuleSettingIdentity,
    trace: &[u8],
    limit: Option<u64>,
) -> Result<ReplayReport, Diagnostic> {
    let mismatch = || {
        Diagnostic::new(
            DiagnosticKind::InvalidReplay,
            "rule setting identity does not match",
        )
    };
    if identity.version != 1 || identity.source_sha256 != document.source_sha256() {
        return Err(mismatch());
    }
    let properties: Vec<_> = identity.properties.iter().map(String::as_str).collect();
    let removed: Vec<_> = identity.removed.iter().map(String::as_str).collect();
    let derived = derive_rule_setting(document, &identity.scenario, &properties, &removed)
        .map_err(|_| mismatch())?;
    if &derived.identity != identity {
        return Err(mismatch());
    }
    let result = replay(&derived.document, trace, limit)?;
    if result.selection.scenario != identity.derived_scenario
        || !identity.properties.contains(&result.selection.property)
    {
        return Err(mismatch());
    }
    Ok(result)
}
