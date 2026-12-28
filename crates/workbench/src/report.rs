use std::collections::BTreeMap;

use model_workbench_core as core;
use serde::{Deserialize, Serialize};

use crate::elaborate::Selection;

mod check_v2;
mod work_units;

pub use check_v2::{CheckResultV2, CheckStatistics};
pub use work_units::WorkUnits;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Value {
    Bool(bool),
    Atom(Atom),
    Record(Vec<Value>),
    Set(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Seq(Vec<Value>),
    Nat(u32),
}

/// The notation the CLI prints: sets and maps in braces, records in parentheses,
/// sequences in brackets, atoms by name.
impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn collection(
            f: &mut std::fmt::Formatter<'_>,
            open: &str,
            close: &str,
            values: &[Value],
        ) -> std::fmt::Result {
            f.write_str(open)?;
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{value}")?;
            }
            f.write_str(close)
        }
        match self {
            Value::Bool(value) => write!(f, "{value}"),
            Value::Nat(value) => write!(f, "{value}"),
            Value::Atom(atom) => f.write_str(&atom.name),
            Value::Record(fields) => collection(f, "(", ")", fields),
            Value::Set(items) => collection(f, "{", "}", items),
            Value::Seq(items) => collection(f, "[", "]", items),
            Value::Map(entries) => {
                f.write_str("{")?;
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{key}: {value}")?;
                }
                f.write_str("}")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Atom {
    pub sort: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub name: String,
    pub value: Value,
}

pub type State = Vec<Binding>;
pub type Scope = BTreeMap<String, Vec<String>>;

/// A complete constant assignment in a resolved scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub scope: Scope,
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct SelectionInfo {
    pub model: String,
    pub scenario: String,
    pub property: String,
    pub scope: Scope,
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Holds,
    Found,
    Violation,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    Cutoff,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub work: u64,
    pub structural_work: u64,
    pub transition_work: u64,
    pub candidates_started: u64,
    pub admissible_instances: u64,
    pub states: u64,
    pub named_edges: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub action: String,
    pub arguments: Vec<Binding>,
    pub destination: State,
}

impl Step {
    /// Bindings whose values changed from the preceding state.
    pub fn changes<'a>(&'a self, previous: &'a [Binding]) -> impl Iterator<Item = &'a Binding> {
        self.destination
            .iter()
            .filter(|binding| !previous.contains(binding))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Witness {
    pub initial: State,
    pub steps: Vec<Step>,
}

/// Indices in the witness state sequence, starting at its initial state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Lasso {
    pub grounding: Vec<Binding>,
    pub trigger: u32,
    pub loop_start: u32,
}

/// Reserved action label for an implicit stutter in a temporal trace.
pub const STUTTER_ACTION: &str = "@stutter";

#[derive(Debug)]
pub struct CheckReport {
    pub execution: crate::ExecutionInfo,
    pub initialization_fallback: Option<crate::InitializationFallback>,
    pub selection: SelectionInfo,
    /// The outcome the selected query declares with `expect`, if any. A check of one
    /// pinned configuration carries none.
    pub expectation: Option<crate::Expectation>,
    pub outcome: Outcome,
    pub stats: Stats,
    pub engine: crate::GenerationEngine,
    pub coverage: crate::Coverage,
    pub instance: Option<Instance>,
    pub witness: Option<Witness>,
    pub lasso: Option<Lasso>,
    pub(crate) source_sha256: String,
}

/// An ordinary check result accompanied by opt-in temporal observations.
#[derive(Debug)]
pub struct ObservedCheck {
    pub result: Result<CheckReport, crate::Diagnostic>,
    pub trigger_coverage: TriggerCoverage,
    /// Charged check work, including work before a diagnostic.
    pub work: u64,
}

/// Which temporal observations are available for the selected query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TriggerCoverage {
    /// The query resolved to a structural or non-temporal behavioral check.
    NotApplicable,
    /// The temporal checker never ran, or query selection failed.
    NotStarted,
    /// The checker ran. Counts describe its observed prefix, including
    /// completed scans before a diagnostic or cutoff.
    Observed {
        admissible_instances: u64,
        initialized_instances: u64,
        scans: model_workbench_core::TemporalCoverage,
    },
}

impl CheckReport {
    /// How the verdict compares with the query's `expect` clause, when it has one.
    pub fn judgement(&self) -> Option<crate::Judgement> {
        self.expectation
            .map(|expectation| expectation.judge(self.outcome))
    }
}

#[derive(Debug)]
pub struct ReplayReport {
    pub selection: SelectionInfo,
    pub instance: Instance,
    pub witness: Witness,
    pub lasso: Option<Lasso>,
    pub work: u64,
}

pub(crate) fn selection(selected: &Selection, scenario: &str, property: &str) -> SelectionInfo {
    SelectionInfo {
        model: selected.model_name.clone(),
        scenario: scenario.to_owned(),
        property: property.to_owned(),
        scope: selected.atoms.clone(),
        bindings: selected
            .constants
            .iter()
            .filter_map(|(name, value)| {
                Some(Binding {
                    name: name.clone(),
                    value: named(&selected.atoms, value.as_ref()?.clone()),
                })
            })
            .collect(),
    }
}

pub(crate) fn instance(selected: &Selection, values: Vec<core::Value>) -> Instance {
    Instance {
        scope: selected.atoms.clone(),
        bindings: selected
            .constants
            .iter()
            .zip(values)
            .map(|((name, _), value)| Binding {
                name: name.clone(),
                value: named(&selected.atoms, value),
            })
            .collect(),
    }
}

pub(crate) fn witness(selected: &Selection, witness: core::Witness) -> Witness {
    Witness {
        initial: bindings(&selected.atoms, &selected.variables, witness.initial),
        steps: witness
            .edges
            .into_iter()
            .map(|edge| named_step(selected, edge))
            .collect(),
    }
}

pub(crate) fn named_step(selected: &Selection, edge: core::Edge) -> Step {
    let action = &selected.actions[edge.action];
    Step {
        action: action.name.clone(),
        arguments: bindings(&selected.atoms, &action.parameters, edge.bindings),
        destination: bindings(&selected.atoms, &selected.variables, edge.target),
    }
}

pub(crate) fn temporal_witness(
    selected: &Selection,
    binders: &[String],
    lasso: core::Lasso,
) -> Result<(Witness, Lasso), crate::Diagnostic> {
    let index = |index| {
        u32::try_from(index).map_err(|_| {
            crate::Diagnostic::new(
                crate::DiagnosticKind::Cutoff,
                "lasso index exceeds the portable range",
            )
        })
    };
    let metadata = Lasso {
        grounding: bindings(&selected.atoms, binders, lasso.bindings),
        trigger: index(lasso.trigger)?,
        loop_start: index(lasso.loop_start)?,
    };
    let witness = Witness {
        initial: bindings(&selected.atoms, &selected.variables, lasso.initial),
        steps: lasso
            .steps
            .into_iter()
            .map(|step| temporal_step(selected, step))
            .collect(),
    };
    Ok((witness, metadata))
}

pub(crate) fn temporal_step(selected: &Selection, step: core::TemporalStep) -> Step {
    match step {
        core::TemporalStep::Named(edge) => named_step(selected, edge),
        core::TemporalStep::Stutter(target) => Step {
            action: STUTTER_ACTION.to_owned(),
            arguments: Vec::new(),
            destination: bindings(&selected.atoms, &selected.variables, target),
        },
    }
}

pub(crate) fn bindings(scope: &Scope, names: &[String], values: Vec<core::Value>) -> Vec<Binding> {
    names
        .iter()
        .zip(values)
        .map(|(name, value)| Binding {
            name: name.clone(),
            value: named(scope, value),
        })
        .collect()
}

pub(crate) fn named(scope: &Scope, value: core::Value) -> Value {
    match value.into_kind() {
        core::ValueKind::Bool(value) => Value::Bool(value),
        core::ValueKind::Atom(sort, index) => Value::Atom(Atom {
            name: scope[sort.as_ref()][index].clone(),
            sort: sort.to_string(),
        }),
        core::ValueKind::Record(fields) => Value::Record(
            fields
                .into_iter()
                .map(|value| named(scope, value))
                .collect(),
        ),
        core::ValueKind::Set(items) => {
            let mut items: Vec<_> = items.into_iter().map(|value| named(scope, value)).collect();
            items.sort_unstable();
            Value::Set(items)
        }
        core::ValueKind::Map(entries) => {
            let mut entries: Vec<_> = entries
                .into_iter()
                .map(|(key, value)| (named(scope, key), named(scope, value)))
                .collect();
            entries.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
            Value::Map(entries)
        }
        core::ValueKind::Seq(items) => {
            Value::Seq(items.into_iter().map(|value| named(scope, value)).collect())
        }
        core::ValueKind::Nat(value) => {
            Value::Nat(u32::try_from(value).expect("checked natural value"))
        }
    }
}
