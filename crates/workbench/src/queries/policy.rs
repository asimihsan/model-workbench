use super::*;
use crate::{CheckOptions, GenerationEngine, GenerationMode};

pub(crate) fn configure(
    selected: &mut Selection,
    options: &CheckOptions,
    pinned: bool,
    meter: &core::Meter,
) -> Result<GenerationEngine, Diagnostic> {
    let unsupported = || {
        Diagnostic::new(
            DiagnosticKind::Unsupported,
            "requested generator or canonical keys are not certified for this query",
        )
    };
    if options.generation == GenerationMode::Projected
        && (pinned
            || options.symmetry.is_some()
            || !matches!(selected.plan, SelectedQuery::Structural { .. }))
    {
        return Err(unsupported());
    }
    if pinned {
        if options.symmetry.is_some() || options.generation == GenerationMode::Structured {
            return Err(unsupported());
        }
        return Ok(GenerationEngine::Pinned);
    }
    let mode = match options.generation {
        GenerationMode::Auto | GenerationMode::Projected => core::GenerationMode::Auto,
        GenerationMode::Generic => core::GenerationMode::Generic,
        GenerationMode::Structured => core::GenerationMode::Structured,
    };
    if let Some(rows) = &options.symmetry {
        if rows.keys.len() > selected.constants.len() {
            return Err(unsupported());
        }
        let keys = rows
            .keys
            .iter()
            .map(|key| {
                for (index, (name, _)) in selected.constants.iter().enumerate() {
                    meter
                        .charge()
                        .map_err(|error| policy_error(error, &unsupported))?;
                    if name == key {
                        return Ok(index);
                    }
                }
                Err(unsupported())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let SelectedQuery::Structural {
            model, predicate, ..
        } = &mut selected.plan
        else {
            return Err(unsupported());
        };
        let sort = model
            .set_canonical_rows(&keys, predicate, meter)
            .map_err(|error| {
                policy_error(error, &|| {
                    Diagnostic::new(
                        DiagnosticKind::Unsupported,
                        "canonical keys are not certified for this query. Check that the keys match all the maps in a leading allDistinct fact exactly. Use free maps over the same anonymous identities, or clear the keys to check labeled configurations.",
                    )
                })
            })?;
        if !selected.atoms.get(&sort).is_some_and(|names| {
            names
                .iter()
                .enumerate()
                .all(|(i, name)| name == &format!("@{sort}#{i}"))
        }) {
            return Err(unsupported());
        }
    }
    if options.generation == GenerationMode::Structured
        && let SelectedQuery::Structural { model, .. } = &selected.plan
        && model.generation_axis_error().is_some()
    {
        // Let structural validation retain the axis diagnostic. A cutoff
        // from generation planning means the shared work meter ran out.
        return Ok(GenerationEngine::Structured);
    }
    let structured = match &mut selected.plan {
        SelectedQuery::Structural { model, .. } => model.set_generation(mode, meter),
        SelectedQuery::Behavior { model, .. } => model.set_generation(mode, meter),
        SelectedQuery::Temporal { model, .. } => std::rc::Rc::get_mut(model)
            .expect("new selection")
            .set_generation(mode, meter),
    }
    .map_err(|error| policy_error(error, &unsupported))?;
    Ok(if structured {
        GenerationEngine::Structured
    } else {
        GenerationEngine::Generic
    })
}
fn policy_error(error: core::Diagnostic, unsupported: &impl Fn() -> Diagnostic) -> Diagnostic {
    if error == core::Diagnostic::WorkLimit {
        Diagnostic::new(
            DiagnosticKind::Cutoff,
            "work cutoff while planning generation",
        )
    } else {
        unsupported()
    }
}

pub(crate) fn axis_limit(name: &str, limit: core::DomainError) -> Diagnostic {
    use model_workbench_core::DomainError;
    let (kind, detail) = match limit {
        DomainError::CardinalityOverflow => (
            DiagnosticKind::Unsupported,
            "its domain has more than 4,294,967,295 values".to_owned(),
        ),
        DomainError::Unbounded => (
            DiagnosticKind::Unsupported,
            "its domain is unbounded".to_owned(),
        ),
        DomainError::MaterializationLimit => (
            DiagnosticKind::Cutoff,
            format!(
                "its domain can contain a value larger than {} nodes",
                core::MAX_VALUE_NODES
            ),
        ),
    };
    Diagnostic::new(
        kind,
        format!("cannot enumerate free constant '{name}': {detail}"),
    )
}
