use std::collections::{BTreeMap, BTreeSet};

use model_workbench_core as core;

use crate::{
    Binding, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Instance,
    ResponseOperationCost,
    bindings::decode,
    elaborate::{SelectedQuery, elaborate_with_storage},
    queries::{decode_constants, evaluation, invalid, no_instance},
    report,
};

/// Select one typed response and the action definitions to count.
#[derive(Clone, Copy, Debug, Default)]
pub struct ResponseOperationOptions<'a> {
    /// Omit this only when the scenario fixes all constants.
    pub instance: Option<&'a Instance>,
    /// Bind the response's quantified variables in declaration order.
    pub grounding: &'a [Binding],
    /// Each selected action name counts as one per grounded occurrence.
    /// An empty list counts zero operations on every path.
    pub actions: &'a [&'a str],
    pub work_limit: Option<u64>,
}

/// Finite-path operation bounds for one exact model, instance and response.
#[derive(Debug, PartialEq, Eq)]
pub struct ResponseOperationReport {
    pub source_sha256: String,
    pub model: String,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    pub grounding: Vec<Binding>,
    pub actions: Vec<String>,
    pub cost: ResponseOperationCost,
    pub work_limit: u64,
    pub work: u64,
}

/// Explore one temporal response from every reachable trigger through its
/// first discharge. The triggering edge is excluded and the discharging
/// edge is included. Only finite paths that discharge contribute to the
/// bounds. Fairness is separate: even a response guaranteed under fairness
/// can have an unbounded maximum on its finite discharging paths.
///
/// Queries that exhaust the work allowance return a cutoff diagnostic
/// without partial bounds. An invalid pin or evaluation error is a diagnostic.
pub fn analyze_response_operations(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &ResponseOperationOptions<'_>,
) -> Result<ResponseOperationReport, Diagnostic> {
    let selected = elaborate_with_storage(
        document.tree.root(),
        scenario,
        property,
        core::StorageMode::Auto,
    )?;
    let SelectedQuery::Temporal {
        model,
        query,
        response_binders,
    } = &selected.plan
    else {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "response operation analysis requires a temporal property",
        ));
    };
    let work_limit = options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let meter = core::Meter::new(Some(work_limit));
    let constants = match options.instance {
        Some(instance) => {
            if instance.scope != selected.atoms {
                return Err(input("pinned scope does not match scenario"));
            }
            decode_constants(&selected, &instance.bindings, &meter)?
        }
        None => selected
            .constants
            .iter()
            .map(|(_, value)| value.clone())
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                input(
                    "response operation analysis with unbound constants requires a pinned instance",
                )
            })?,
    };
    let grounding = decode(&selected.atoms, response_binders, options.grounding, &meter)?;
    let charged = |error: core::Diagnostic| operation_error(error.into(), meter.work());
    let mut names = BTreeMap::new();
    for (index, action) in selected.actions.iter().enumerate() {
        meter.charge().map_err(charged)?;
        names.insert(action.name.as_str(), index);
    }
    let mut actions = Vec::new();
    let mut seen = BTreeSet::new();
    for &name in options.actions {
        meter.charge().map_err(charged)?;
        let index = *names
            .get(name)
            .ok_or_else(|| input(format!("unknown counted action {name:?}")))?;
        if !seen.insert(index) {
            return Err(input(format!("repeated counted action {name:?}")));
        }
        actions.push(index);
    }
    let cost = model
        .pinned_response(query, &constants, &grounding, &meter)
        .and_then(|response| response.operation_cost(&actions, &meter))
        .map_err(|error| operation_error(error, meter.work()))?;
    let instance = report::instance(&selected, constants);
    Ok(ResponseOperationReport {
        source_sha256: document.source_sha256.clone(),
        model: selected.model_name,
        scenario: scenario.into(),
        property: property.into(),
        instance,
        grounding: report::bindings(&selected.atoms, response_binders, grounding),
        actions: actions
            .into_iter()
            .map(|index| selected.actions[index].name.clone())
            .collect(),
        cost,
        work_limit,
        work: meter.work(),
    })
}

fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}

fn operation_error(error: core::ReplayError, work: u64) -> Diagnostic {
    use core::ReplayError as Error;
    match error {
        Error::Cutoff => Diagnostic::new(
            DiagnosticKind::Cutoff,
            format!("response operation analysis exceeded its work limit (work {work})"),
        ),
        Error::BadInstance => {
            input("pinned constants do not match the declared types or fixed bindings")
        }
        Error::NoInstance => no_instance(),
        Error::NoInitialState => {
            Diagnostic::new(DiagnosticKind::NoInitialState, "no initial state")
        }
        Error::InvalidQuery(error) => invalid(error),
        Error::Evaluation(error) => evaluation(error, work),
        error => input(format!("invalid response operation analysis: {error:?}")),
    }
}
