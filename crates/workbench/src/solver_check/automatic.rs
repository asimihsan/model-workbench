use crate::{
    CheckOptions, Diagnostic, DiagnosticKind, Document,
    elaborate::{Selection, elaborate_with_storage},
    queries::run_declared,
    report,
};

use super::{SolverEngine, SolverEvidence, SolverSelectionReason as Reason};

type SelectedCheck = (SolverEngine, Reason, SolverEvidence);

pub(super) fn exhaustive_declared(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
    reason: Reason,
) -> Result<SelectedCheck, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, options.storage)?;
    exhaustive(document, selected, scenario, property, options, reason)
}

fn exhaustive(
    document: &Document,
    selected: Selection,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
    reason: Reason,
) -> Result<SelectedCheck, Diagnostic> {
    let selection = report::selection(&selected, scenario, property);
    let expectation = selected.expectation;
    let evidence = match run_declared(document, selected, selection.clone(), None, options) {
        Ok(report) => SolverEvidence::Exhaustive(Box::new(report)),
        Err(error) if error.kind == DiagnosticKind::NoInstance => {
            SolverEvidence::ExhaustiveNoInstance(Box::new(super::ExhaustiveNoInstance {
                selection,
                expectation,
            }))
        }
        Err(error) => return Err(error),
    };
    Ok((SolverEngine::Exhaustive, reason, evidence))
}

#[cfg(not(feature = "owned-structural-solver"))]
pub(super) fn check(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
    _work_limit: u64,
    _retain_proof: bool,
) -> Result<SelectedCheck, Diagnostic> {
    exhaustive_declared(
        document,
        scenario,
        property,
        options,
        Reason::SolverUnavailable,
    )
}

#[cfg(feature = "owned-structural-solver")]
pub(super) fn check(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
    work_limit: u64,
    retain_proof: bool,
) -> Result<SelectedCheck, Diagnostic> {
    use crate::{elaborate::SelectedQuery, satisfiability::compile_selected};

    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, options.storage)?;
    let exhaustive =
        |selected, reason| exhaustive(document, selected, scenario, property, options, reason);
    if !super::owned_options(options) {
        return exhaustive(selected, Reason::ExistingCheckOptions);
    }
    let model = match &selected.plan {
        SelectedQuery::Structural { model, .. } => model,
        SelectedQuery::Behavior { .. } => return exhaustive(selected, Reason::BehavioralQuery),
        SelectedQuery::Temporal { .. } => return exhaustive(selected, Reason::TemporalQuery),
    };
    if small_search_space(model) {
        return exhaustive(selected, Reason::SmallSearchSpace);
    }

    let formula = match compile_selected(document, scenario, property, &selected) {
        Ok(formula) => formula,
        Err(error) if error.kind == DiagnosticKind::Unsupported => {
            return exhaustive(selected, Reason::UnsupportedExpression);
        }
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            return exhaustive(selected, Reason::CompilationBounds);
        }
        Err(error) => return Err(error),
    };
    // Selection is final before the first solve. A solver or checker cutoff
    // returns its own evidence rather than starting exhaustive checking.
    Ok((
        SolverEngine::Owned,
        Reason::SupportedStructuralQuery,
        super::verified_owned_result(
            document,
            &selected,
            scenario,
            property,
            formula,
            work_limit,
            retain_proof,
        )?,
    ))
}
#[cfg(feature = "owned-structural-solver")]
fn small_search_space(model: &model_workbench_core::CheckedStaticTemplate) -> bool {
    // This deterministic screening threshold is provisional until measured
    // against whole-check workloads. Count only unbound source choices.
    const EXHAUSTIVE_LIMIT: usize = 4096;
    const LARGE: usize = EXHAUSTIVE_LIMIT + 1;
    let (choices, _) = model.structural_inputs();
    choices
        .filter(|(_, fixed)| fixed.is_none())
        .map(|(sort, _)| sort.width().unwrap_or(LARGE))
        .fold(1_usize, |count, width| {
            count.saturating_mul(width).min(LARGE)
        })
        <= EXHAUSTIVE_LIMIT
}
