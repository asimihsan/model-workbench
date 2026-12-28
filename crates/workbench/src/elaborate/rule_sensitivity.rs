use std::collections::BTreeSet;

use crate::{Diagnostic, DiagnosticKind, Document};

use super::{Declarations, QueryKind, kids, list, word};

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
        if declarations.declared_query(scenario, property).is_some() {
            let query = declarations.select(scenario, property, None)?;
            if !matches!(query.query_kind, QueryKind::Invariant | QueryKind::Temporal) {
                return Err(Diagnostic::new(
                    DiagnosticKind::Input,
                    "select invariants or temporal properties",
                ));
            }
        } else {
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
