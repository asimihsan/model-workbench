//! Entity coverage for direct equality tests on a named state map.

use std::collections::BTreeSet;

use model_workbench_core::{Expr, Read, Sort};
use serde::{Deserialize, Serialize};

use crate::{
    Atom, Diagnostic, DiagnosticKind, Value,
    elaborate::{SelectedQuery, Selection},
    report::named,
};

use super::input;

/// Expected interpretation of one quantified progress obligation. The entity
/// list must name the complete selected population of the one outer binder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityCoverageProjection {
    pub sort: String,
    pub entities: Vec<String>,
    pub map: String,
    pub pending: Value,
    pub completed: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityProjectionFinding {
    Matches,
    Mismatch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EntityProjectionKey {
    BoundEntity,
    Literal { entity: Atom },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EntityProjectionComparison {
    pub map: String,
    pub key: EntityProjectionKey,
    pub value: Value,
    /// Named entities missing from this comparison, independent of pending scans.
    pub missing_entities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EntityProjectionReport {
    pub finding: EntityProjectionFinding,
    pub trigger: EntityProjectionComparison,
    pub response: EntityProjectionComparison,
}

pub(super) fn inspect(
    selection: &Selection,
    pinned: bool,
    expected: &EntityCoverageProjection,
) -> Result<EntityProjectionReport, Diagnostic> {
    if !pinned && selection.constants.iter().any(|(_, value)| value.is_none()) {
        return Err(unsupported(
            "entity coverage requires a complete fixed or pinned instance",
        ));
    }
    let SelectedQuery::Temporal { query, model, .. } = &selection.plan else {
        return Err(unsupported("entity coverage requires a temporal response"));
    };
    let [response] = query.responses.as_slice() else {
        return Err(unsupported("entity coverage requires exactly one response"));
    };
    let [Sort::Atom { name, .. }] = response.binders.as_slice() else {
        return Err(unsupported(
            "entity coverage requires exactly one outer atom binder",
        ));
    };
    if name.as_ref() != expected.sort {
        return Err(input("entity coverage sort differs from the outer binder"));
    }
    let domain = &selection.atoms[name.as_ref()];
    let names: BTreeSet<_> = expected.entities.iter().collect();
    if names.is_empty()
        || names.len() != expected.entities.len()
        || names != domain.iter().collect()
    {
        return Err(input(
            "entity coverage must name each member of the selected population once",
        ));
    }
    if expected.pending == expected.completed {
        return Err(input(
            "entity coverage requires different pending and completed values",
        ));
    }
    let Some(index) = selection
        .variables
        .iter()
        .position(|name| name == &expected.map)
    else {
        return Err(input("entity coverage names an unknown state variable"));
    };
    let Sort::Map(key, value) = &model.variable_sorts()[index] else {
        return Err(input("entity coverage requires a state map"));
    };
    if key.as_ref() != &response.binders[0] {
        return Err(input(
            "entity coverage binder sort differs from the map key sort",
        ));
    }
    validate_literal(selection, value, &expected.pending)?;
    validate_literal(selection, value, &expected.completed)?;
    let trigger = map_equality(&response.trigger, selection, expected, &expected.pending)?;
    let response = map_equality(&response.response, selection, expected, &expected.completed)?;
    let finding = if trigger.key == EntityProjectionKey::BoundEntity
        && response.key == EntityProjectionKey::BoundEntity
        && trigger.missing_entities.is_empty()
        && response.missing_entities.is_empty()
    {
        EntityProjectionFinding::Matches
    } else {
        EntityProjectionFinding::Mismatch
    };
    Ok(EntityProjectionReport {
        finding,
        trigger,
        response,
    })
}

fn validate_literal(selection: &Selection, sort: &Sort, value: &Value) -> Result<(), Diagnostic> {
    let legal = match (sort, value) {
        (Sort::Bool, Value::Bool(_)) => true,
        (Sort::Atom { name, .. }, Value::Atom(atom)) if name.as_ref() == atom.sort => {
            selection.atoms[name.as_ref()].contains(&atom.name)
        }
        (Sort::Bool | Sort::Atom { .. }, _) => false,
        _ => {
            return Err(unsupported(
                "entity coverage requires a Boolean or atom map value",
            ));
        }
    };
    if !legal {
        return Err(input(
            "entity coverage value is outside the selected map value domain",
        ));
    }
    Ok(())
}

fn map_equality(
    expression: &Expr,
    selection: &Selection,
    expected: &EntityCoverageProjection,
    expected_value: &Value,
) -> Result<EntityProjectionComparison, Diagnostic> {
    let unsupported =
        || unsupported("entity coverage supports direct state map lookups compared to literals");
    let Expr::Eq(left, right) = expression else {
        return Err(unsupported());
    };
    let (variable, key, value) = match (left.as_ref(), right.as_ref()) {
        (Expr::Get(variable, key), Expr::Literal(_, value))
        | (Expr::Literal(_, value), Expr::Get(variable, key)) => (variable, key, value),
        _ => return Err(unsupported()),
    };
    let Expr::Read(Read::Current(index)) = variable.as_ref() else {
        return Err(unsupported());
    };
    let key = match key.as_ref() {
        Expr::Read(Read::Binding(0)) => EntityProjectionKey::BoundEntity,
        Expr::Literal(Sort::Atom { .. }, value) => {
            let Value::Atom(entity) = named(&selection.atoms, value.clone()) else {
                return Err(unsupported());
            };
            EntityProjectionKey::Literal { entity }
        }
        _ => return Err(unsupported()),
    };
    let map = selection.variables[*index].clone();
    let value = named(&selection.atoms, value.clone());
    let missing_entities = expected
        .entities
        .iter()
        .filter(|name| {
            map != expected.map
                || value != *expected_value
                || match &key {
                    EntityProjectionKey::BoundEntity => false,
                    EntityProjectionKey::Literal { entity } => {
                        entity.sort != expected.sort || &entity.name != *name
                    }
                }
        })
        .cloned()
        .collect();
    let observation = EntityProjectionComparison {
        key,
        map,
        value,
        missing_entities,
    };
    Ok(observation)
}

fn unsupported(message: &str) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Unsupported, message)
}
