//! Source-bound refinement reports for two fully configured finite models.

mod evidence;

pub use evidence::{
    RefinementEvidence, RefinementEvidenceSide, RefinementObligation, replay_refinement,
};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    Diagnostic, DiagnosticKind, Document, SelectionInfo, Witness, WorkUnits,
    elaborate::{SelectedQuery, Selection, elaborate_with_storage},
    report,
    trace::replay_error,
};
use model_workbench_core as core;

#[derive(Clone, Copy)]
pub struct RefinementSelection<'a> {
    pub document: &'a Document,
    pub scenario: &'a str,
    pub property: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefinementMapping {
    pub fields: Vec<RefinementField>,
    pub actions: Vec<RefinementAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefinementField {
    pub concrete: String,
    pub abstract_field: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefinementAction {
    pub concrete: String,
    pub target: RefinementTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RefinementTarget {
    Stutter {},
    Named {
        action: String,
        arguments: Vec<RefinementArgument>,
        allow_stutter: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "name",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum RefinementArgument {
    SourceField(String),
    TargetField(String),
    ActionArgument(String),
}

#[derive(Debug, Serialize)]
pub struct RefinementSide {
    pub source_sha256: String,
    pub selection: SelectionInfo,
}

#[derive(Serialize)]
pub struct RefinementReport<'a> {
    pub schema: &'static str,
    pub concrete: RefinementSide,
    pub abstraction: RefinementSide,
    pub mapping: &'a RefinementMapping,
    pub states: WorkUnits,
    pub named_edges: WorkUnits,
    pub initial: RefinementFailures,
    pub transitions: RefinementFailures,
    pub safety: RefinementFailures,
    pub work: WorkUnits,
    pub work_limit: WorkUnits,
}

#[derive(Serialize)]
pub struct RefinementFailures {
    pub count: WorkUnits,
    /// The verifier checked that this prefix is legal in the concrete model.
    pub first: Option<Witness>,
}

impl RefinementReport<'_> {
    pub fn rejects(&self) -> bool {
        [&self.initial, &self.transitions, &self.safety]
            .iter()
            .any(|finding| finding.count.0 != 0)
    }
}

/// Compare named initial, transition, and safety-transfer obligations. This
/// checks the selected concrete graph and the supplied mapping. Verification
/// of the abstract safety invariant is a separate check.
pub fn check_refinement<'a>(
    concrete: RefinementSelection<'_>,
    abstraction: RefinementSelection<'_>,
    mapping: &'a RefinementMapping,
    work_limit: u64,
) -> Result<RefinementReport<'a>, Diagnostic> {
    let left = prepare(concrete)?;
    let right = prepare(abstraction)?;
    let meter = core::Meter::new(Some(work_limit));
    let resolved = resolve(&left, &right, mapping, &meter)?;
    let result = core::check_refinement(left.input(), right.input(), &resolved, &meter)
        .map_err(|error| refinement_error(error, meter.work()))?;

    let failures = |failures: core::RefinementFailures| RefinementFailures {
        count: WorkUnits(failures.count),
        first: failures
            .first
            .map(|path| report::witness(&left.selected, path)),
    };
    let side = |request: RefinementSelection<'_>, selected: &Selection| RefinementSide {
        source_sha256: request.document.source_sha256().to_owned(),
        selection: report::selection(selected, request.scenario, request.property),
    };

    Ok(RefinementReport {
        schema: "model-workbench/refinement/v1",
        concrete: side(concrete, &left.selected),
        abstraction: side(abstraction, &right.selected),
        mapping,
        states: WorkUnits(result.states as u64),
        named_edges: WorkUnits(result.named_edges),
        initial: failures(result.initial),
        transitions: failures(result.transitions),
        safety: failures(result.safety),
        work: WorkUnits(result.work),
        work_limit: WorkUnits(work_limit),
    })
}

struct Prepared {
    selected: Selection,
    constants: Vec<core::Value>,
}

impl Prepared {
    fn input(&self) -> core::RefinementModel<'_> {
        let (model, invariant) = self.behavior();
        core::RefinementModel {
            model,
            constants: &self.constants,
            invariant,
        }
    }

    fn behavior(&self) -> (&core::CheckedTemplate, &core::Query) {
        let SelectedQuery::Behavior { model, query } = &self.selected.plan else {
            unreachable!("preparation requires a state invariant");
        };
        (model, query)
    }
}

fn prepare(request: RefinementSelection<'_>) -> Result<Prepared, Diagnostic> {
    let selected = elaborate_with_storage(
        request.document.tree.root(),
        request.scenario,
        request.property,
        core::StorageMode::Auto,
    )?;
    if !matches!(
        &selected.plan,
        SelectedQuery::Behavior {
            query: core::Query::Invariant(_),
            ..
        }
    ) {
        return Err(input(
            "refinement requires a behavioral state invariant on each side",
        ));
    }
    let constants = selected
        .constants
        .iter()
        .map(|(_, value)| value.clone())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| input("refinement requires fully bound scenarios"))?;
    Ok(Prepared {
        selected,
        constants,
    })
}

fn resolve(
    left: &Prepared,
    right: &Prepared,
    mapping: &RefinementMapping,
    meter: &core::Meter,
) -> Result<core::RefinementMapping, Diagnostic> {
    let (left_model, _) = left.behavior();
    let (right_model, _) = right.behavior();
    let left = &left.selected;
    let right = &right.selected;
    if mapping.fields.len() != right.variables.len() || mapping.actions.len() != left.actions.len()
    {
        return Err(input(
            "map every abstract field and every concrete named action exactly once",
        ));
    }
    let fields = named_rows(
        mapping
            .fields
            .iter()
            .map(|row| (row.abstract_field.as_str(), row)),
    )?;
    let actions = named_rows(
        mapping
            .actions
            .iter()
            .map(|row| (row.concrete.as_str(), row)),
    )?;
    let mut mapped_fields = Vec::with_capacity(fields.len());
    for (abstract_field, target) in right.variables.iter().zip(right_model.variable_sorts()) {
        charge(meter)?;
        let row = fields.get(abstract_field.as_str()).ok_or_else(|| {
            input(format!(
                "missing abstract field mapping for {abstract_field}"
            ))
        })?;
        let index = find_name(&left.variables, &row.concrete, "concrete state field")?;
        compatible(&left_model.variable_sorts()[index], target, left, right)?;
        mapped_fields.push(index);
    }
    let mut mapped_actions = Vec::with_capacity(actions.len());
    for (index, concrete) in left.actions.iter().enumerate() {
        charge(meter)?;
        let row = actions
            .get(concrete.name.as_str())
            .ok_or_else(|| input(format!("missing action mapping for {}", concrete.name)))?;
        let resolved = match &row.target {
            RefinementTarget::Stutter {} => core::RefinementAction::Stutter,
            RefinementTarget::Named {
                action,
                arguments,
                allow_stutter,
            } => {
                let target = right
                    .actions
                    .iter()
                    .position(|decl| decl.name == *action)
                    .ok_or_else(|| input(format!("unknown abstract action {action}")))?;
                let expected = right_model
                    .action_parameter_sorts(target)
                    .expect("resolved abstract action");
                if arguments.len() != expected.len() {
                    return Err(input(format!(
                        "map all parameters of {action} in declaration order"
                    )));
                }
                let source_sorts = left_model
                    .action_parameter_sorts(index)
                    .expect("resolved concrete action");
                let mut mapped_arguments = Vec::with_capacity(arguments.len());
                for (argument, expected) in arguments.iter().zip(expected) {
                    charge(meter)?;
                    let (resolved, source_sort) = match argument {
                        RefinementArgument::SourceField(name) => {
                            let field = find_name(&left.variables, name, "concrete state field")?;
                            (
                                core::RefinementArgument::SourceField(field),
                                &left_model.variable_sorts()[field],
                            )
                        }
                        RefinementArgument::TargetField(name) => {
                            let field = find_name(&left.variables, name, "concrete state field")?;
                            (
                                core::RefinementArgument::TargetField(field),
                                &left_model.variable_sorts()[field],
                            )
                        }
                        RefinementArgument::ActionArgument(name) => {
                            let parameter =
                                find_name(&concrete.parameters, name, "concrete action parameter")?;
                            (
                                core::RefinementArgument::ActionArgument(parameter),
                                &source_sorts[parameter],
                            )
                        }
                    };
                    compatible(source_sort, expected, left, right)?;
                    mapped_arguments.push(resolved);
                }
                core::RefinementAction::Named {
                    action: target,
                    arguments: mapped_arguments,
                    allow_stutter: *allow_stutter,
                }
            }
        };
        mapped_actions.push(resolved);
    }
    Ok(core::RefinementMapping {
        fields: mapped_fields,
        actions: mapped_actions,
    })
}

fn named_rows<'a, T>(
    rows: impl IntoIterator<Item = (&'a str, &'a T)>,
) -> Result<BTreeMap<&'a str, &'a T>, Diagnostic> {
    let mut named = BTreeMap::new();
    for (name, row) in rows {
        if named.insert(name, row).is_some() {
            return Err(input(format!("duplicate refinement mapping for {name}")));
        }
    }
    Ok(named)
}

fn find_name(names: &[String], wanted: &str, kind: &str) -> Result<usize, Diagnostic> {
    names
        .iter()
        .position(|name| name == wanted)
        .ok_or_else(|| input(format!("unknown {kind} {wanted}")))
}

fn compatible(
    source: &core::Sort,
    target: &core::Sort,
    left: &Selection,
    right: &Selection,
) -> Result<(), Diagnostic> {
    if source != target {
        return Err(input(
            "refinement mapping requires the same source and target sorts",
        ));
    }
    match target {
        core::Sort::Atom { name, .. }
            if left.atoms.get(name.as_ref()) != right.atoms.get(name.as_ref()) =>
        {
            Err(input(format!(
                "refinement requires the same atom order for {name}"
            )))
        }
        core::Sort::Record(fields) => fields
            .iter()
            .try_for_each(|sort| compatible(sort, sort, left, right)),
        core::Sort::Set(item) | core::Sort::Seq(item, _) => compatible(item, item, left, right),
        core::Sort::Map(key, value) => {
            compatible(key, key, left, right)?;
            compatible(value, value, left, right)
        }
        _ => Ok(()),
    }
}

fn charge(meter: &core::Meter) -> Result<(), Diagnostic> {
    meter.charge().map_err(|_| {
        Diagnostic::new(
            DiagnosticKind::Cutoff,
            format!("refinement work cutoff after {}", meter.work()),
        )
    })
}

fn refinement_error(error: core::RefinementError, work: u64) -> Diagnostic {
    match error {
        core::RefinementError::InvalidMapping => {
            input("refinement mapping has incompatible field or argument types")
        }
        core::RefinementError::Model(core::ReplayError::Cutoff) => Diagnostic::new(
            DiagnosticKind::Cutoff,
            format!("refinement work cutoff after {work}"),
        ),
        core::RefinementError::Model(core::ReplayError::NoInstance) => {
            crate::queries::no_instance()
        }
        core::RefinementError::Model(core::ReplayError::BadInstance) => {
            input("invalid refinement configuration")
        }
        core::RefinementError::Model(core::ReplayError::Evaluation(error)) => {
            crate::queries::evaluation(error, work)
        }
        core::RefinementError::Model(error) => replay_error(error, work),
    }
}

fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}
