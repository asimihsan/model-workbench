//! Offer literal replacements only for locally owned scalar bindings.
//! Bound the optional editor inventory independently of ordinary checking.
use super::super::{Declarations, scenario_directives, scenario_name, word};
use super::{Declaration, Diagnostic, Node, Target, kids, list, span};
use std::collections::BTreeMap;

pub(super) fn collect(root: Node<'_>, source: &str) -> Result<Vec<Declaration>, Diagnostic> {
    let model = Declarations::read(root)?;
    if model.scenarios.len() > 64 || model.constants.len() > 128 {
        return Ok(vec![]);
    }
    let mut locals = BTreeMap::new();
    for (&owner, &node) in &model.scenarios {
        for directive in list(scenario_directives(node), "directives") {
            let parts = kids(directive);
            if word(parts.at(0)) != "bind" {
                continue;
            }
            let key = (owner, word(parts.at(1)));
            if locals.insert(key, directive).is_some() || locals.len() > 128 {
                // An ambiguous override also makes descendant previews unreliable.
                return Ok(vec![]);
            }
        }
    }
    let mut inherits: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (&child, &node) in &model.scenarios {
        let chain = model.lineage(node)?;
        for (constant, _) in &model.constants {
            let key = word(*constant);
            if let Some(owner) = chain
                .iter()
                .rev()
                .map(|&n| scenario_name(n))
                .find(|&s| locals.contains_key(&(s, key)))
                && owner != child
            {
                inherits.entry((owner, key)).or_default().push(child);
            }
        }
    }
    let mut rows = vec![];
    let mut remaining = 65536usize;
    for ((owner, key), directive) in locals {
        let Some((_, ty)) = model.constants.iter().find(|(name, _)| word(*name) == key) else {
            continue;
        };
        if kids(*ty).len() != 1 {
            continue;
        }
        let choices = match word(*ty) {
            "Bool" => vec!["false".to_owned(), "true".to_owned()],
            sort if let Some(shape) = model.enums.get(sort)
                && (2..=16).contains(&shape.variants.len())
                && shape.variants.iter().all(|v| v.fields.is_empty()) =>
            {
                shape.atoms.clone()
            }
            _ => continue,
        };
        let parts = kids(directive);
        let value = span(parts.at(3))?;
        if !choices
            .iter()
            .any(|v| Some(v.as_str()) == value.text(source))
        {
            continue;
        }
        let children = inherits.remove(&(owner, key)).unwrap_or_default();
        let size = owner.len()
            + children.iter().map(|s| s.len()).sum::<usize>()
            + choices.iter().map(String::len).sum::<usize>();
        let Some(left) = remaining.checked_sub(size) else {
            return Ok(vec![]);
        };
        remaining = left;
        rows.push(Declaration {
            span: span(directive)?,
            name: span(parts.at(1))?,
            target: Target::Binding {
                owner: owner.into(),
                value,
                choices,
                inherited_by: children.into_iter().map(str::to_owned).collect(),
            },
        });
    }
    Ok(rows)
}
