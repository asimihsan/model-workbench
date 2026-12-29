//! Inspect resolved types and possible reads without running a model check.

use model_workbench_protocol::property_observations::{
    ExpressionRole, Field, Influence, Observation, Report, Schema, Section, Type, TypeInventory,
};

use super::{
    Declarations, Lowerer, Phase, QueryKind, Ty, expressions::EXPRESSION_WORK_LIMIT, kids,
    temporal, types::ObservationTypeBudget, word,
};
use crate::{Diagnostic, DiagnosticKind, Document, WorkUnits};

mod influence;
pub(crate) use influence::inspect_influence;

pub(crate) fn inspect(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<Report, Diagnostic> {
    let root = document.tree.root();
    let declarations = Declarations::read(root)?;
    let selected = declarations.select(scenario, property, None)?;
    let structural = matches!(
        selected.query_kind,
        QueryKind::Structural | QueryKind::StructuralInvariant
    );
    let limit = work_limit.min(EXPRESSION_WORK_LIMIT as u64);
    let report = |types, sections, expression_work| Report {
        schema: Schema::V1,
        source_sha256: document.source_sha256().to_owned(),
        model: word(kids(root).at(1)).to_owned(),
        scenario: scenario.to_owned(),
        property: property.to_owned(),
        query_kind: selected.query_kind.public(),
        types,
        sections,
        influence: Influence::NotAnalyzed,
        expression_work: WorkUnits(expression_work),
        expression_work_limit: WorkUnits(limit),
    };
    let mut budget = ObservationTypeBudget::new();
    let mut lower =
        match Lowerer::with_types(&declarations, &selected.atoms, !structural, |label, ty| {
            budget.charge_name(label)?;
            declarations.observation_ty(ty, &mut budget)
        }) {
            Ok(lower) => lower,
            Err(error) if error.kind == DiagnosticKind::Cutoff => {
                let types = TypeInventory::Unknown {
                    reason: error.message.clone(),
                };
                return Ok(report(types, vec![unknown_section(error)], 0));
            }
            Err(error) => return Err(error),
        };
    lower.limit_observation(limit);
    let types = TypeInventory::Known {
        constants: fields(&lower.constants),
        state: fields(&lower.variables),
    };
    let sections = match selected.query_kind {
        QueryKind::Temporal => {
            match temporal::response_form(selected.property_body, &selected.atoms) {
                Ok((binders, trigger, response)) => [
                    (ExpressionRole::Trigger, trigger),
                    (ExpressionRole::Response, response),
                ]
                .into_iter()
                .map(|(role, node)| {
                    Ok(Section {
                        role,
                        observation: lower.observe_expression(Phase::State, &binders, node)?,
                    })
                })
                .collect::<Result<_, Diagnostic>>()?,
                Err(error) if error.kind == DiagnosticKind::Unsupported => {
                    vec![unknown_section(error)]
                }
                Err(error) => return Err(error),
            }
        }
        kind => {
            let phase = match kind {
                QueryKind::Structural | QueryKind::StructuralInvariant => Phase::Static,
                QueryKind::TransitionInvariant => Phase::Relation,
                _ => Phase::State,
            };
            vec![Section {
                role: ExpressionRole::Property,
                observation: lower.observe_expression(phase, &[], selected.property_body)?,
            }]
        }
    };

    Ok(report(
        types,
        sections,
        limit - lower.observation_work_left() as u64,
    ))
}

fn unknown_section(error: Diagnostic) -> Section {
    Section {
        role: ExpressionRole::Property,
        observation: Observation::Unknown {
            diagnostic: error.kind,
            message: error.message,
        },
    }
}

fn fields(named: &[(String, Ty)]) -> Vec<Field> {
    named
        .iter()
        .map(|(name, ty)| Field {
            name: name.clone(),
            ty: shape(ty),
        })
        .collect()
}

fn shape(ty: &Ty) -> Type {
    match ty {
        Ty::Bool => Type::Bool,
        Ty::Nat => Type::Nat,
        Ty::Atom(name) => Type::Atom { name: name.clone() },
        Ty::Record(name, items) => Type::Record {
            name: name.clone(),
            fields: fields(items),
        },
        Ty::Tuple(items) => Type::Tuple {
            items: items.iter().map(shape).collect(),
        },
        Ty::Set(item) => Type::Set {
            item: Box::new(shape(item)),
        },
        Ty::Seq(item, capacity) => Type::Sequence {
            item: Box::new(shape(item)),
            capacity: *capacity,
        },
        Ty::Map(key, value) => Type::TotalMap {
            key: Box::new(shape(key)),
            value: Box::new(shape(value)),
        },
    }
}
