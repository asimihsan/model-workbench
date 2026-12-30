use std::sync::Arc;

use crate::{
    Diagnostic, Document, StorageMode,
    elaborate::{Elaboration, SelectedQuery},
};

use super::invalid;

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
