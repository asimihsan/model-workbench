//! Optional owned solver for structural workloads that fit finite clauses.

use std::num::NonZeroU64;

use constraint_solver_conflict_graph_backend::boolean_clauses::{
    BooleanFormula, BooleanVerdict, ClauseLimits,
};
use constraint_solver_model::{
    CandidateSelectionSearchTermination, CandidateSelectionTerminationDisposition, CpSolveBudget,
    ExhaustedSearchCycleLimit,
};

use crate::{Diagnostic, DiagnosticKind, Document, Outcome};

use super::{CLAUSE_LIMIT, LITERAL_LIMIT, StructureLimits, compile};

/// Result of the bounded two-stage solver check.
#[derive(Debug, Eq, PartialEq)]
pub enum OwnedStructuralAnswer {
    /// Complete Boolean witness independently rechecked by the typed evaluator.
    Match { assignment: Vec<bool> },
    /// Some configuration satisfies the facts, and none match the target.
    NoMatch,
    /// The facts alone have no satisfying assignment.
    NoAdmissibleConfiguration,
    /// Clause search or typed verification exhausted its allowance.
    Cutoff,
    /// The backend cannot answer this formula under the selected options.
    Unsupported,
}

fn solve_formula(
    variables: usize,
    clauses: &[Vec<i32>],
    cycles: NonZeroU64,
) -> Result<BooleanVerdict, Diagnostic> {
    let formula = BooleanFormula::new(
        variables,
        clauses,
        ClauseLimits {
            variables: StructureLimits::VARIABLES as usize,
            clauses: CLAUSE_LIMIT,
            literal_occurrences: LITERAL_LIMIT,
            clause_width: StructureLimits::CLAUSE_WIDTH,
        },
    )
    .map_err(|error| {
        let kind = match error {
            constraint_solver_conflict_graph_backend::boolean_clauses::ClauseError::Limit(_) => {
                DiagnosticKind::Cutoff
            }
            _ => DiagnosticKind::Input,
        };
        Diagnostic::new(kind, error.to_string())
    })?;
    let budget = CpSolveBudget::search_cycle_limit(cycles);
    let answer = formula
        .solve(budget)
        .map_err(|error| Diagnostic::new(DiagnosticKind::Evaluation, error))?;
    if answer.verdict == BooleanVerdict::Unknown
        && answer.termination
            != Some(CandidateSelectionTerminationDisposition::Terminated(
                CandidateSelectionSearchTermination::SearchCycleBudgetExhausted {
                    exhausted: ExhaustedSearchCycleLimit::Total(cycles),
                },
            ))
    {
        return Err(Diagnostic::new(
            DiagnosticKind::Evaluation,
            "owned Boolean backend stopped without a search-cycle cutoff",
        ));
    }
    Ok(answer.verdict)
}

/// Search the target first and check the facts alone only if the target is UNSAT.
/// The two solver calls together receive at most `search_cycles`. Typed witness
/// verification has a separate work allowance.
pub fn solve_owned(
    document: &Document,
    scenario: &str,
    property: &str,
    search_cycles: NonZeroU64,
    verification_work: Option<u64>,
) -> Result<OwnedStructuralAnswer, Diagnostic> {
    let mut formula = compile(document, scenario, property)?;
    let target_budget = NonZeroU64::new(search_cycles.get().div_ceil(2)).expect("positive share");
    let facts_budget = NonZeroU64::new(search_cycles.get() - target_budget.get());
    formula.clauses.push(vec![formula.target]);
    let target = solve_formula(formula.variables as usize, &formula.clauses, target_budget)?;
    formula.clauses.pop();
    match target {
        BooleanVerdict::Sat(assignment) => {
            match formula.verify_match(document, &assignment, verification_work)? {
                Outcome::InstanceFound => Ok(OwnedStructuralAnswer::Match { assignment }),
                Outcome::Cutoff => Ok(OwnedStructuralAnswer::Cutoff),
                _ => Err(Diagnostic::new(
                    DiagnosticKind::Evaluation,
                    "unexpected typed verification outcome",
                )),
            }
        }
        BooleanVerdict::Unknown => Ok(OwnedStructuralAnswer::Cutoff),
        BooleanVerdict::Unsupported => Ok(OwnedStructuralAnswer::Unsupported),
        BooleanVerdict::Unsat => {
            let Some(facts_budget) = facts_budget else {
                return Ok(OwnedStructuralAnswer::Cutoff);
            };
            Ok(
                match solve_formula(formula.variables as usize, &formula.clauses, facts_budget)? {
                    BooleanVerdict::Sat(assignment) => match formula.verify_assignment(
                        document,
                        &assignment,
                        verification_work,
                        false,
                    )? {
                        Outcome::InstanceNotFound => OwnedStructuralAnswer::NoMatch,
                        Outcome::Cutoff => OwnedStructuralAnswer::Cutoff,
                        _ => {
                            return Err(Diagnostic::new(
                                DiagnosticKind::Evaluation,
                                "unexpected typed facts verification outcome",
                            ));
                        }
                    },
                    BooleanVerdict::Unsat => OwnedStructuralAnswer::NoAdmissibleConfiguration,
                    BooleanVerdict::Unknown => OwnedStructuralAnswer::Cutoff,
                    BooleanVerdict::Unsupported => OwnedStructuralAnswer::Unsupported,
                },
            )
        }
    }
}
