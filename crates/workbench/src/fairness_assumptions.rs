use std::{
    collections::{BTreeMap, btree_map::Entry},
    ops::Range,
};

use model_workbench_core::{self as core, ValueRef};

use crate::{
    Binding, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, FairnessKind, Instance,
    Scope,
    elaborate::{Elaboration, SelectedQuery},
    queries::{decode_constants, evaluation, invalid, no_instance},
    report,
};

/// The declared and grounded fairness assumptions of one exact instance.
#[derive(Debug, PartialEq, Eq)]
pub struct FairnessAssumptions {
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    /// Ancestors first, then source order within each scenario.
    pub groups: Vec<FairnessSourceGroup>,
    /// Distinct obligations in first-grounded order. Identity includes the
    /// strength, action declaration and argument tuple. Different obligations
    /// can still be satisfied by the same changing state pair.
    pub obligations: Vec<FairnessObligation>,
    /// Work charged to this inspection.
    pub work: u64,
}

/// One source assumption directive, with its contribution in grounding order.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FairnessSourceGroup {
    /// The scenario in which the directive occurs.
    pub declaring_scenario: String,
    /// Half-open byte range of the directive in the exact inspected source.
    pub span: Range<usize>,
    pub kind: FairnessKind,
    /// Indices into [`FairnessAssumptions::obligations`]. An empty list means
    /// the directive produced no ground rules. Repeated indices preserve each
    /// grounding, including duplicates produced by one quantified directive.
    pub obligation_indices: Vec<usize>,
    label: Option<String>,
}

impl FairnessSourceGroup {
    /// The optional source label, unique along this scenario's lineage.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct FairnessObligation {
    pub kind: FairnessKind,
    pub action: String,
    pub arguments: Vec<Binding>,
}

/// Inspect the assumptions of one declared temporal query in one instance.
/// An explicit pin must agree with its resolved scope, fixed bindings and
/// static facts. If all constants are fixed, omitting the pin inspects that
/// unique assignment.
///
/// This meters pin validation, static facts and grounding separately from a
/// check. It evaluates neither initialization nor transitions. At most 4,096
/// raw rule occurrences and 4,096 total argument value nodes can be inspected.
/// The report also caps copied identifier text at one MiB. A cutoff or
/// diagnostic returns no report.
pub fn inspect_fairness_assumptions(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: Option<&Instance>,
    work_limit: Option<u64>,
) -> Result<FairnessAssumptions, Diagnostic> {
    let (selected, sources) = Elaboration::read(document.tree.root())?
        .select_with_fairness_sources(scenario, property)?;
    let SelectedQuery::Temporal { model, query, .. } = &selected.plan else {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "fairness assumption inspection requires a temporal property",
        ));
    };
    let meter = core::Meter::new(Some(work_limit.unwrap_or(DEFAULT_WORK_LIMIT)));
    let constants = match instance {
        Some(instance) => {
            if instance.scope != selected.atoms {
                return Err(Diagnostic::new(
                    DiagnosticKind::Input,
                    "pinned scope does not match scenario",
                ));
            }
            decode_constants(&selected, &instance.bindings, &meter)?
        }
        None => selected
            .constants
            .iter()
            .map(|(_, fixed)| fixed.clone())
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                Diagnostic::new(
                    DiagnosticKind::Unsupported,
                    "fairness assumption inspection with unbound constants requires a pinned instance",
                )
            })?,
    };
    let mut text = TextBudget(1024 * 1024);
    let mut groups = Vec::with_capacity(sources.len());
    for (source, clause) in sources.into_iter().zip(&query.fairness) {
        text.add(source.scenario).map_err(materialization_limit)?;
        if let Some(label) = source.label {
            text.add(label).map_err(materialization_limit)?;
        }
        groups.push(FairnessSourceGroup {
            declaring_scenario: source.scenario.to_owned(),
            label: source.label.map(str::to_owned),
            span: source.span,
            kind: clause.kind,
            obligation_indices: Vec::new(),
        });
    }
    let mut obligations = Vec::new();
    let mut indices = BTreeMap::new();
    let admitted = model
        .visit_pinned_fairness(query, &constants, &meter, |group, rule| {
            let index = match indices.entry((rule.kind, rule.action, rule.arguments)) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => {
                    let (kind, action, arguments) = entry.key();
                    let action = &selected.actions[*action];
                    text.add(&action.name)?;
                    for (parameter, argument) in action.parameters.iter().zip(arguments) {
                        text.add(parameter)?;
                        text.value(&selected.atoms, argument)?;
                    }
                    let index = obligations.len();
                    obligations.push(FairnessObligation {
                        kind: *kind,
                        action: action.name.clone(),
                        arguments: report::bindings(
                            &selected.atoms,
                            &action.parameters,
                            arguments.clone(),
                        ),
                    });
                    entry.insert(index);
                    index
                }
            };
            groups[group].obligation_indices.push(index);
            Ok(())
        })
        .map_err(|error| match error {
            core::Diagnostic::InvalidPinnedConstants | core::Diagnostic::StaticTypingLimit => {
                invalid(error)
            }
            core::Diagnostic::WorkLimit => Diagnostic::new(
                DiagnosticKind::Cutoff,
                format!(
                    "fairness assumption inspection exceeded its work limit (work {})",
                    meter.work()
                ),
            ),
            core::Diagnostic::Domain(core::DomainError::MaterializationLimit) => {
                materialization_limit(error)
            }
            _ => evaluation(error, meter.work()),
        })?;
    if !admitted {
        return Err(no_instance());
    }
    (|| {
        text.add(scenario)?;
        text.add(property)?;
        for (sort, atoms) in &selected.atoms {
            text.add(sort)?;
            for atom in atoms {
                text.add(atom)?;
            }
        }
        for ((name, _), value) in selected.constants.iter().zip(&constants) {
            text.add(name)?;
            text.value(&selected.atoms, value)?;
        }
        Ok(())
    })()
    .map_err(materialization_limit)?;
    Ok(FairnessAssumptions {
        source_sha256: document.source_sha256.clone(),
        scenario: scenario.to_owned(),
        property: property.to_owned(),
        instance: report::instance(&selected, constants),
        groups,
        obligations,
        work: meter.work(),
    })
}

fn materialization_limit(_: core::Diagnostic) -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "fairness assumption inspection exceeded its materialization limit",
    )
}

struct TextBudget(usize);

impl TextBudget {
    fn add(&mut self, text: &str) -> Result<(), core::Diagnostic> {
        self.0 = self
            .0
            .checked_sub(text.len())
            .ok_or(core::DomainError::MaterializationLimit)?;
        Ok(())
    }

    fn value(&mut self, scope: &Scope, value: &core::Value) -> Result<(), core::Diagnostic> {
        match value.kind() {
            ValueRef::Atom(sort, index) => {
                self.add(sort)?;
                self.add(&scope[sort.as_ref()][index])?;
            }
            ValueRef::Record(items) | ValueRef::Seq(items) => {
                for item in items {
                    self.value(scope, item)?;
                }
            }
            ValueRef::Set(items) => {
                for item in items.iter() {
                    self.value(scope, item)?;
                }
            }
            ValueRef::Map(entries) => {
                for (key, value) in entries.iter() {
                    self.value(scope, key)?;
                    self.value(scope, value)?;
                }
            }
            ValueRef::Bool(_) | ValueRef::Nat(_) => {}
        }
        Ok(())
    }
}
