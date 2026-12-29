//! Translate checked Core slot identities to portable property evidence.

use std::collections::BTreeSet;

use model_workbench_core::{
    ActionInfluence, PROPERTY_INFLUENCE_WORK_LIMIT, PropertyInfluence, ReadSlots,
};
use model_workbench_protocol::{
    check::v2::QueryKind,
    property_influence::{Action, Influence, Reads, Report, Schema, Write},
    property_observations::Observation,
};

use super::inspect;
use crate::elaborate::{SelectedQuery, Selection, elaborate_with_storage};
use crate::{Diagnostic, DiagnosticKind, Document, WorkUnits};

pub(crate) fn inspect_influence(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<Report, Diagnostic> {
    let observations = inspect(document, scenario, property, work_limit)?;
    let limit = (work_limit - observations.expression_work.0).min(PROPERTY_INFLUENCE_WORK_LIMIT);
    let mut analysis_work = 0;
    let influence = if let Some((diagnostic, message)) =
        observations
            .sections
            .iter()
            .find_map(|section| match &section.observation {
                Observation::Unknown {
                    diagnostic,
                    message,
                } => Some((*diagnostic, message.clone())),
                Observation::Known { .. } => None,
            }) {
        Influence::Unknown {
            diagnostic,
            message,
        }
    } else if matches!(
        observations.query_kind,
        QueryKind::Structural | QueryKind::StructuralInvariant | QueryKind::Temporal
    ) {
        Influence::Unknown {
            diagnostic: DiagnosticKind::Unsupported,
            message: "Influence analysis currently supports behavioral state and action checks"
                .into(),
        }
    } else if limit == 0 {
        Influence::Unknown {
            diagnostic: DiagnosticKind::Cutoff,
            message: "No work remains for property influence analysis".into(),
        }
    } else {
        match elaborate_with_storage(document.tree.root(), scenario, property, Default::default()) {
            Ok(selected) => {
                if let SelectedQuery::Behavior { model, query } = &selected.plan {
                    let (result, used) = model.inspect_property_influence(query, limit);
                    analysis_work = used;
                    match result {
                        Ok(reads) => named_influence(&selected, reads).unwrap_or_else(|error| {
                            Influence::Unknown {
                                diagnostic: error.kind,
                                message: error.message,
                            }
                        }),
                        Err(model_workbench_core::Diagnostic::WorkLimit) => Influence::Unknown {
                            diagnostic: DiagnosticKind::Cutoff,
                            message: "Property influence analysis exhausted its work allowance"
                                .into(),
                        },
                        Err(_) => Influence::Unknown {
                            diagnostic: DiagnosticKind::Unsupported,
                            message: "Could not analyze the checked behavioral expression".into(),
                        },
                    }
                } else {
                    Influence::Unknown {
                        diagnostic: DiagnosticKind::Unsupported,
                        message: "Influence analysis currently supports state and action checks"
                            .into(),
                    }
                }
            }
            Err(error) => Influence::Unknown {
                diagnostic: error.kind,
                message: error.message,
            },
        }
    };
    Ok(Report {
        schema: Schema::V1,
        observations,
        influence,
        analysis_work: WorkUnits(analysis_work),
        analysis_work_limit: WorkUnits(limit),
    })
}

fn named_influence(
    selected: &Selection,
    result: PropertyInfluence,
) -> Result<Influence, Diagnostic> {
    const NAME_BYTES_LIMIT: usize = 256 * 1024;
    let mut remaining = NAME_BYTES_LIMIT;
    let upstream_state = name_states(selected, result.upstream_state, &mut remaining)?;
    let initializer = named_reads(selected, result.initializer, &mut remaining)?;
    let facts = result
        .facts
        .into_iter()
        .map(|fact| named_reads(selected, fact, &mut remaining))
        .collect::<Result<_, _>>()?;
    let actions = result
        .actions
        .into_iter()
        .map(|action| {
            Ok(match action {
                ActionInfluence::Update {
                    action,
                    guard,
                    writes,
                } => Action::Update {
                    name: copy_name(&selected.actions[action].name, &mut remaining)?,
                    guard: named_reads(selected, guard, &mut remaining)?,
                    writes: writes
                        .into_iter()
                        .map(|(target, slots)| {
                            Ok(Write {
                                target: copy_name(&selected.variables[target], &mut remaining)?,
                                reads: named_reads(selected, slots, &mut remaining)?,
                            })
                        })
                        .collect::<Result<_, Diagnostic>>()?,
                },
                ActionInfluence::Relation { action, predicate } => Action::Relation {
                    name: copy_name(&selected.actions[action].name, &mut remaining)?,
                    predicate: named_reads(selected, predicate, &mut remaining)?,
                },
            })
        })
        .collect::<Result<_, Diagnostic>>()?;
    Ok(Influence::Known {
        upstream_state,
        initializer,
        facts,
        actions,
    })
}

fn named_reads(
    selected: &Selection,
    slots: ReadSlots,
    remaining: &mut usize,
) -> Result<Reads, Diagnostic> {
    Ok(Reads {
        constants: slots
            .constants
            .into_iter()
            .map(|index| copy_name(&selected.constants[index].0, remaining))
            .collect::<Result<_, _>>()?,
        current: name_states(selected, slots.current, remaining)?,
        next: name_states(selected, slots.next, remaining)?,
    })
}

fn name_states(
    selected: &Selection,
    slots: BTreeSet<usize>,
    remaining: &mut usize,
) -> Result<Vec<String>, Diagnostic> {
    slots
        .into_iter()
        .map(|index| copy_name(&selected.variables[index], remaining))
        .collect()
}

fn copy_name(name: &str, remaining: &mut usize) -> Result<String, Diagnostic> {
    *remaining = remaining
        .checked_sub(name.len())
        .ok_or_else(|| Diagnostic {
            kind: DiagnosticKind::Cutoff,
            message: "Property influence exceeds 262144 expanded name bytes".into(),
            span: None,
        })?;
    Ok(name.to_owned())
}
