// SPDX-License-Identifier: MPL-2.0
//! Untrusted candidates only. The ordered-class checker still verifies
//! every generator against the actual lowered model before traversal.
use std::collections::BTreeSet;

use model_workbench_core::{Meter, StorageMode};
use model_workbench_syntax::SyntaxNode;

use super::{Diagnostic, Elaboration, SelectedQuery, Selection, lower_selected};

pub(crate) type Candidates<'a> = Vec<(&'a str, Vec<&'a str>)>;

impl<'a> Elaboration<'a> {
    // Keep this preparation lookup bounded. Even one three-owner field
    // can yield a useful class after fixing the initial owner.
    pub(crate) fn small_enum_layout(&self, max_variants: usize) -> bool {
        let enums = &self.declarations.enums;
        enums.len() <= 4
            && enums
                .values()
                .all(|shape| shape.variants.len() <= max_variants)
    }

    pub(crate) fn select_with_candidates(
        &self,
        scenario: &str,
        property: &str,
        meter: &Meter,
        skip_partial_queries: bool,
        skip_layout: impl FnOnce((usize, u64), bool) -> bool,
    ) -> Result<(Selection, Option<Candidates<'a>>), Diagnostic> {
        let d = &self.declarations;
        let request = d.select(scenario, property, None)?;
        // Follow only referenced helpers, at most once per declaration. Include
        // effective inherited bindings, but not other properties or scenarios.
        let property_body = request.property_body;
        let bindings: Vec<_> = request.binds.values().copied().collect();
        let selected = lower_selected(self.root, d, request, StorageMode::Auto)?;
        let SelectedQuery::Behavior {
            model,
            query: model_workbench_core::Query::Invariant(_),
        } = &selected.plan
        else {
            return Ok((selected, Some(Vec::new())));
        };
        if (skip_partial_queries && selected.partial_queue_query)
            || selected.constants.iter().any(|(_, value)| value.is_none())
            || model
                .varying_layout()
                .is_some_and(|layout| skip_layout(layout, model.has_ordered_field_kinds()))
            || d.enums.is_empty()
            || !model.has_ordered_atom_sorts()
        {
            return Ok((selected, Some(Vec::new())));
        }
        // An empty partition checks just the ordered layout. A single
        // unordered field excludes this route even if projection drops it.
        // Registration already rules out InvalidRead on ordered field kinds.
        // Actual partition certification still checks size and depth in full.
        if !model.has_ordered_field_kinds() {
            match model.ordered_orbit_plan(&[], meter) {
                Err(model_workbench_core::Diagnostic::WorkLimit) => return Ok((selected, None)),
                Err(model_workbench_core::Diagnostic::InvalidRead) => {
                    return Ok((selected, Some(Vec::new())));
                }
                // Preserve other diagnostics on the full certification path.
                _ => {}
            }
        }
        let roots = d
            .facts
            .iter()
            .chain(&d.actions)
            .chain(d.init.iter())
            .chain(&bindings)
            .chain(std::iter::once(&property_body));
        let candidates = (|| {
            let mut mentioned = BTreeSet::new();
            let mut stack = Vec::new();
            for &root in roots {
                stack.push(root);
                while let Some(node) = stack.pop() {
                    meter.charge()?;
                    match node.syntax() {
                        SyntaxNode::Token { text, .. } => {
                            if mentioned.insert(text)
                                && let Some(&helper) = d.helpers.get(text)
                            {
                                stack.push(helper);
                            }
                        }
                        SyntaxNode::Production { children, .. } => stack.extend(children.iter()),
                    }
                }
            }
            let mut candidates = Vec::new();
            let mut remaining = 16;
            for (&sort, shape) in &d.enums {
                meter.charge()?;
                if !model.fits_ordered_axis(sort) {
                    continue;
                }
                let mut class = Vec::new();
                for variant in &shape.variants {
                    meter.charge()?;
                    if variant.fields.is_empty() && !mentioned.contains(variant.name) {
                        class.push(variant.name);
                        if class.len() > remaining {
                            break;
                        }
                    }
                }
                if class.len() >= 2 {
                    remaining -= class.len() - 1;
                    candidates.push((sort, class));
                    if remaining == 0 {
                        break;
                    }
                }
            }
            Ok::<_, model_workbench_core::Diagnostic>(candidates)
        })();
        // Only meter charges can fail in the scan. Never use a partial list.
        Ok((selected, candidates.ok()))
    }
}
