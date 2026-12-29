//! Lift a source enum transposition through the lowered payload domains.
use std::collections::BTreeMap;

use model_workbench_core::{CheckedTemplate, Meter, OrderedAtomSwap, Query, StorageMode};
use model_workbench_syntax::Node;

use super::enums::{EnumShape, Field, digits, ordinal};
use super::{Elaboration, SelectedQuery};
use crate::{Diagnostic, DiagnosticKind};

pub(crate) fn with_payload_transposition<R>(
    root: Node<'_>,
    scenario: &str,
    property: &str,
    sort: &str,
    variants: [&str; 2],
    meter: &Meter,
    run: impl FnOnce(
        &CheckedTemplate,
        &Query,
        &[OrderedAtomSwap<'_>],
        &Meter,
    ) -> Result<R, model_workbench_core::Diagnostic>,
) -> Result<R, Diagnostic> {
    let declarations = Elaboration::read(root)?;
    let selected = declarations.lower(scenario, property, StorageMode::Auto)?;
    let SelectedQuery::Behavior {
        model,
        query: query @ Query::Invariant(_),
    } = selected.plan
    else {
        return Err(unsupported("a declared state invariant is required"));
    };
    if selected.constants.iter().any(|(_, value)| value.is_none()) {
        return Err(unsupported("scenario constants must all be fixed"));
    }
    let shapes = &declarations.declarations.enums;
    let Some((base, shape)) = shapes.get_key_value(sort) else {
        return Err(unsupported(format!("unknown enum {sort}")));
    };
    if variants[0] == variants[1] {
        return Err(unsupported("select two distinct variants"));
    }
    let variant_index = |name| {
        shape
            .variant(name)
            .filter(|variant| variant.fields.is_empty())
            .map(|variant| variant.first)
            .ok_or_else(|| unsupported(format!("{name} must be a nullary variant of {sort}")))
    };
    let pair = [variant_index(variants[0])?, variant_index(variants[1])?];
    let images = lifted_images(shapes, &model, base, pair, meter).map_err(core_diagnostic)?;
    let mut exchanges = Vec::new();
    for (sort, image) in &images {
        if model.has_ordered_atom_sort(sort) {
            for (first, &second) in image.iter().enumerate() {
                if first < second {
                    meter.charge().map_err(core_diagnostic)?;
                    exchanges.push(OrderedAtomSwap {
                        sort,
                        first,
                        second,
                    });
                }
            }
        }
    }
    if exchanges.is_empty() {
        return Err(unsupported(
            "the swap does not affect a sort used by the model",
        ));
    }
    run(&model, &query, &exchanges, meter).map_err(core_diagnostic)
}

fn lifted_images<'a>(
    shapes: &BTreeMap<&'a str, EnumShape<'_>>,
    model: &CheckedTemplate,
    base: &'a str,
    pair: [usize; 2],
    meter: &Meter,
) -> Result<BTreeMap<&'a str, Vec<usize>>, model_workbench_core::Diagnostic> {
    let mut images = BTreeMap::new();
    let mut remaining = 16_384;
    reserve(&mut remaining, shapes[base].atoms.len())?;
    let mut permutation = Vec::new();
    for index in 0..shapes[base].atoms.len() {
        meter.charge()?;
        permutation.push(index);
    }
    permutation.swap(pair[0], pair[1]);
    images.insert(base, permutation);
    for &sort in shapes.keys() {
        meter.charge()?;
        if model.has_ordered_atom_sort(sort) {
            lift(sort, shapes, &mut images, meter, 0, &mut remaining)?;
        }
    }
    Ok(images)
}

fn lift<'a>(
    sort: &'a str,
    shapes: &BTreeMap<&'a str, EnumShape<'_>>,
    images: &mut BTreeMap<&'a str, Vec<usize>>,
    meter: &Meter,
    depth: usize,
    remaining: &mut usize,
) -> Result<(), model_workbench_core::Diagnostic> {
    meter.charge()?;
    if depth == 32 {
        return Err(model_workbench_core::Diagnostic::StateLimit);
    }
    if images.contains_key(sort) {
        return Ok(());
    }
    // Flattening already rejects cyclic dependencies. Bound the actual
    // traversal by the same allowance that will be used by the graph audit.
    for variant in &shapes[sort].variants {
        for field in &variant.fields {
            meter.charge()?;
            if let Field::Enum(name) = field {
                let (dependency, _) = shapes
                    .get_key_value(name.as_str())
                    .expect("typed enum field");
                lift(dependency, shapes, images, meter, depth + 1, remaining)?;
            }
        }
    }
    reserve(remaining, shapes[sort].atoms.len())?;
    let mut image = Vec::new();
    for variant in &shapes[sort].variants {
        for local in 0..variant.count {
            meter.charge()?;
            for _ in &variant.fields {
                meter.charge()?;
            }
            let mut fields = digits(&variant.fields, local, shapes);
            for (digit, field) in fields.iter_mut().zip(&variant.fields) {
                if let Field::Enum(name) = field {
                    *digit = images[name.as_str()][*digit];
                }
            }
            image.push(variant.first + ordinal(&variant.fields, &fields, shapes));
        }
    }
    images.insert(sort, image);
    Ok(())
}

fn reserve(remaining: &mut usize, slots: usize) -> Result<(), model_workbench_core::Diagnostic> {
    *remaining = remaining
        .checked_sub(slots)
        .ok_or(model_workbench_core::Diagnostic::StateLimit)?;
    Ok(())
}

fn unsupported(reason: impl std::fmt::Display) -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Unsupported,
        format!("payload symmetry audit: {reason}"),
    )
}

fn core_diagnostic(error: model_workbench_core::Diagnostic) -> Diagnostic {
    let kind = match error {
        model_workbench_core::Diagnostic::WorkLimit => DiagnosticKind::Cutoff,
        model_workbench_core::Diagnostic::InvalidRead => DiagnosticKind::Unsupported,
        other => crate::evaluation_kind(other),
    };
    Diagnostic::new(kind, format!("payload symmetry audit: {error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_radix_lift_renames_each_boolean_payload_variant() {
        let source =
            include_str!("../../../../examples/approval-recording/approval_recording.model");
        let document = crate::prepare(source).unwrap();
        let elaboration = Elaboration::read(document.tree.root()).unwrap();
        let selected = elaboration
            .lower("Review", "RecordedMatchesEndorsement", StorageMode::Auto)
            .unwrap();
        let SelectedQuery::Behavior { model, .. } = selected.plan else {
            panic!("expected a state invariant");
        };
        let images = lifted_images(
            &elaboration.declarations.enums,
            &model,
            "Reviewer",
            [1, 2],
            &Meter::new(Some(10_000)),
        )
        .unwrap();
        assert_eq!(images["Endorsement"], [0, 1, 2, 5, 6, 3, 4]);
        assert_eq!(
            images["Receipt"],
            [0, 1, 2, 3, 4, 5, 6, 11, 12, 13, 14, 7, 8, 9, 10]
        );
    }
}
