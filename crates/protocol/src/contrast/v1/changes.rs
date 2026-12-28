//! Changes to the inputs of two scenarios selected for contrast.

use std::{borrow::Cow, collections::BTreeSet};

use serde::{Deserialize, Serialize};

use super::{Assumptions, Mode, Obligation};
use crate::{Instance, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TransitionSystem {
    Identical,
    MayDiffer,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct BindingChange<'a> {
    pub name: Cow<'a, str>,
    pub baseline: Cow<'a, Value>,
    pub alternative: Cow<'a, Value>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct FairnessChanges<'a> {
    pub added: Cow<'a, [usize]>,
    pub removed: Cow<'a, [usize]>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct InputChanges<'a> {
    pub transition_system: TransitionSystem,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bindings: Option<Vec<BindingChange<'a>>>,
    pub fairness: Option<FairnessChanges<'a>>,
}

pub(super) fn coherent(
    changes: Option<&InputChanges<'_>>,
    mode: Mode,
    baseline: Option<&Assumptions<'_>>,
    alternative: Option<&Assumptions<'_>>,
) -> bool {
    let inspected = baseline.zip(alternative);
    let Some(changes) = changes else {
        return mode == Mode::Fairness && inspected.is_none();
    };
    match (mode, &changes.bindings) {
        (Mode::Fairness, None) => {
            if changes.transition_system != TransitionSystem::Identical || inspected.is_none() {
                return false;
            }
        }
        (Mode::Behavior, Some(bindings)) => {
            if (changes.transition_system == TransitionSystem::Identical) != bindings.is_empty() {
                return false;
            }
            let mut names = BTreeSet::new();
            if bindings.iter().any(|change| {
                change.baseline == change.alternative || !names.insert(change.name.as_ref())
            }) {
                return false;
            }
        }
        _ => return false,
    }
    if let Some((baseline, alternative)) = inspected
        && !bindings_match(
            &baseline.instance,
            &alternative.instance,
            changes.bindings.as_deref(),
        )
    {
        return false;
    }
    match (inspected, &changes.fairness) {
        (Some((baseline, alternative)), Some(fairness)) => {
            let baseline_keys: Vec<_> = baseline.obligations.iter().map(Obligation::key).collect();
            let alternative_keys: Vec<_> = alternative
                .obligations
                .iter()
                .map(Obligation::key)
                .collect();
            let baseline_set: BTreeSet<_> = baseline_keys.iter().collect();
            let alternative_set: BTreeSet<_> = alternative_keys.iter().collect();
            let added = alternative_keys
                .iter()
                .enumerate()
                .filter_map(|(index, rule)| (!baseline_set.contains(rule)).then_some(index));
            let removed = baseline_keys
                .iter()
                .enumerate()
                .filter_map(|(index, rule)| (!alternative_set.contains(rule)).then_some(index));
            added.eq(fairness.added.iter().copied()) && removed.eq(fairness.removed.iter().copied())
        }
        (None, None) => true,
        _ => false,
    }
}

fn bindings_match(
    baseline: &Instance,
    alternative: &Instance,
    changes: Option<&[BindingChange<'_>]>,
) -> bool {
    let Some(changes) = changes else {
        return baseline == alternative;
    };
    if baseline.scope != alternative.scope
        || !baseline
            .bindings
            .iter()
            .map(|binding| &binding.name)
            .eq(alternative.bindings.iter().map(|binding| &binding.name))
    {
        return false;
    }
    baseline
        .bindings
        .iter()
        .zip(&alternative.bindings)
        .filter_map(|(baseline, alternative)| {
            (baseline.value != alternative.value).then_some((
                baseline.name.as_str(),
                &baseline.value,
                &alternative.value,
            ))
        })
        .eq(changes.iter().map(|change| {
            (
                change.name.as_ref(),
                change.baseline.as_ref(),
                change.alternative.as_ref(),
            )
        }))
}
