use std::collections::BTreeSet;

use crate::{Diagnostic, DiagnosticKind, Document};

use super::{Declarations, kids, list, word};

pub(crate) struct RuleQueryNames<'a> {
    pub missing: Vec<(&'a str, &'a str)>,
    pub child: String,
}

pub(crate) fn rule_query_names<'a>(
    document: &'a Document,
    scenario: &'a str,
    properties: &[&'a str],
) -> Result<RuleQueryNames<'a>, Diagnostic> {
    let root = document.tree.root();
    let declarations = Declarations::read(root)?;
    let mut missing = Vec::new();
    for &property in properties {
        if declarations.declared_query(scenario, property).is_none() {
            missing.push(declarations.ad_hoc_names(scenario, property)?);
        }
    }

    let occupied: BTreeSet<_> = list(kids(root).at(2), "declarations")
        .into_iter()
        .map(kids)
        .filter(|parts| word(parts.at(0)) == "scenario")
        .map(|parts| word(parts.at(1)))
        .collect();
    let child = (0..=occupied.len())
        .map(|index| format!("SensitivityVariant{index}"))
        .find(|candidate| !occupied.contains(candidate.as_str()))
        .expect("a fresh name exists for the finite set");
    Ok(RuleQueryNames { missing, child })
}

/// Resolve user labels in the declared type, before any child source is written.
pub(crate) fn parameter_values(
    document: &Document,
    constant: &str,
    labels: &[&str],
) -> Result<Vec<crate::Value>, Diagnostic> {
    use super::{input, types::Ty};
    use crate::Value;

    let declarations = Declarations::read(document.tree.root())?;
    let &(node, ty) = declarations
        .constants
        .iter()
        .find(|(name, _)| word(*name) == constant)
        .ok_or_else(|| {
            Diagnostic::new(
                DiagnosticKind::Input,
                format!("unknown constant {constant}"),
            )
        })?;
    let invalid = |label| {
        input(
            node,
            format!("invalid value {label:?} for parameter {constant}"),
        )
    };
    match declarations.ty(ty)? {
        Ty::Bool => labels
            .iter()
            .map(|&label| match label {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                _ => Err(invalid(label)),
            })
            .collect(),
        Ty::Atom(sort)
            if let Some(shape) = declarations.enums.get(sort.as_str())
                && shape
                    .variants
                    .iter()
                    .all(|variant| variant.fields.is_empty()) =>
        {
            labels
                .iter()
                .map(|&label| {
                    shape
                        .variant(label)
                        .map(|variant| Value::atom(&sort, variant.name))
                        .ok_or_else(|| invalid(label))
                })
                .collect()
        }
        _ => Err(input(
            node,
            format!("parameter {constant} must have type Bool or a fieldless enum"),
        )),
    }
}
