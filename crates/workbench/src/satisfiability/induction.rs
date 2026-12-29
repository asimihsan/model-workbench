//! One-step safety induction over admitted fixed Boolean models.

#[cfg(all(test, not(feature = "branch-observation-study")))]
mod oracle;
use std::{cell::Cell, num::NonZeroU64, rc::Rc};

use constraint_solver_conflict_graph_backend::boolean_clauses::{BooleanFormula, BooleanVerdict};
use model_workbench_core::{BooleanSafety, BooleanSafetyAdmission, Meter, Step};
use sha2::{Digest, Sha256};

use crate::elaborate::{SelectedQuery, elaborate_with_storage};
use crate::{Diagnostic, DiagnosticKind, Document, StorageMode, lower_hex};

use super::circuit::{Circuit, Limits, Literal};
use super::domain::{CandidateBudget, Choice};
use super::lower::Lowerer;
use super::owned::bounded_formula;
use super::owned::proof::{checker_limits, proof_error, record_search};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InductionObligation {
    Seed,
    Initial,
    Preserve(usize),
}

#[derive(Debug)]
pub struct InductionProof {
    pub obligation: InductionObligation,
    pub formula_sha256: String,
    pub clauses: Vec<Vec<i32>>,
}

#[derive(Debug)]
pub struct InductionEvidence {
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    /// A legal initial assignment for Holds. An empty-seed proof has no assignment.
    pub seed: Option<Vec<bool>>,
    pub proofs: Vec<InductionProof>,
}

#[derive(Debug)]
pub enum InductionOutcome {
    NoInstance,
    NoInitialState(InductionEvidence),
    InitialViolation(Vec<bool>),
    NonInductive {
        action: usize,
        source: Vec<bool>,
        arguments: Vec<bool>,
        target: Vec<bool>,
    },
    Holds(InductionEvidence),
}

#[derive(Debug)]
pub struct InductionReport {
    pub outcome: InductionOutcome,
    pub work: u64,
}

struct Budget {
    limit: u64,
    remaining: u64,
}

impl Budget {
    fn new(limit: u64) -> Self {
        Self {
            limit,
            remaining: limit,
        }
    }

    fn debit(&mut self, spent: u64) -> Result<(), Diagnostic> {
        self.remaining = self.remaining.checked_sub(spent).ok_or_else(cutoff)?;
        Ok(())
    }

    fn typed<T>(
        &mut self,
        run: impl FnOnce(&Meter) -> Result<T, model_workbench_core::Diagnostic>,
    ) -> Result<T, Diagnostic> {
        let meter = Meter::new(Some(self.remaining));
        let result = run(&meter);
        self.debit(meter.work())?;
        result.map_err(|error| {
            if error == model_workbench_core::Diagnostic::WorkLimit {
                cutoff()
            } else {
                Diagnostic::new(crate::evaluation_kind(error), format!("{error:?}"))
            }
        })
    }
}

fn cutoff() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "Boolean induction reached its total work limit",
    )
}

fn invalid_evidence() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::InvalidReplay,
        "Boolean induction evidence failed verification",
    )
}

fn unsupported() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Unsupported,
        "induction requires a fixed Boolean state invariant with deterministic updates",
    )
}

struct Compiled {
    formula: BooleanFormula,
    sha256: String,
    source: Vec<Literal>,
    parameters: Vec<Literal>,
    #[cfg(all(test, not(feature = "branch-observation-study")))]
    clauses: Vec<Vec<i32>>,
    #[cfg(all(test, not(feature = "branch-observation-study")))]
    variables: u32,
}

fn compile(
    problem: &BooleanSafety<'_>,
    obligation: InductionObligation,
    budget: &mut Budget,
) -> Result<Compiled, Diagnostic> {
    budget.debit(problem.constants().len() as u64)?;
    let remaining = budget.remaining.min(262_144);
    let mut circuit = Circuit::new(Limits {
        variables: remaining.min(16_384) as u32,
        clauses: remaining as usize,
        literal_occurrences: remaining as usize,
        clause_width: 256,
    })?;
    let lowering = Rc::new(Cell::new(remaining));
    circuit.set_work_limit(Rc::clone(&lowering))?;
    let source = (0..problem.state_width())
        .map(|_| circuit.variable())
        .collect::<Result<Vec<_>, _>>()?;
    let action = match obligation {
        InductionObligation::Preserve(id) => {
            Some(problem.actions().get(id).ok_or_else(invalid_evidence)?)
        }
        _ => None,
    };
    let parameters = (0..action.map_or(0, |action| action.parameters.len()))
        .map(|_| circuit.variable())
        .collect::<Result<Vec<_>, _>>()?;
    let constants = problem
        .constants()
        .iter()
        .cloned()
        .map(|value| Rc::new(Choice::Fixed(value)))
        .collect();
    let mut lowerer = Lowerer::new(
        circuit,
        constants,
        CandidateBudget::new(256, 4096),
        remaining,
    );
    lowerer.set_boolean_frame(&source, &[]);
    if let Some(action) = action {
        let Step::Update { guard, writes } = &action.step else {
            return Err(unsupported());
        };
        let required = lowerer.predicate(problem.invariant_expression())?;
        lowerer.circuit.assert(required)?;
        lowerer.set_boolean_frame(&source, &parameters);
        let enabled = lowerer.predicate(guard)?;
        lowerer.circuit.assert(enabled)?;
        let mut target = source.clone();
        for (slot, rhs) in writes {
            target[*slot] = lowerer.predicate(rhs)?;
        }
        lowerer.set_boolean_frame(&target, &[]);
        let broken = lowerer.predicate(problem.invariant_expression())?.negated();
        lowerer.circuit.assert(broken)?;
    } else {
        let initial = lowerer.predicate(problem.initial_expression())?;
        lowerer.circuit.assert(initial)?;
        if obligation == InductionObligation::Initial {
            let broken = lowerer.predicate(problem.invariant_expression())?.negated();
            lowerer.circuit.assert(broken)?;
        }
    }
    budget.debit(remaining - lowering.get())?;
    let compiled = lowerer.circuit.finish();
    budget.debit(
        u64::from(compiled.variables)
            + compiled.literal_occurrences as u64
            + compiled.clauses.len() as u64,
    )?;
    let clauses: Vec<Vec<i32>> = compiled
        .clauses
        .into_iter()
        .map(|row| row.into_iter().map(Literal::signed).collect())
        .collect();
    let mut hash = Sha256::new();
    hash.update(b"workbench-boolean-induction-formula-v1\0");
    hash.update(compiled.variables.to_le_bytes());
    for clause in &clauses {
        for literal in clause {
            hash.update(literal.to_le_bytes());
        }
        hash.update(0_i32.to_le_bytes());
    }
    Ok(Compiled {
        formula: bounded_formula(compiled.variables as usize, &clauses)?,
        sha256: lower_hex(&hash.finalize()),
        source,
        parameters,
        #[cfg(all(test, not(feature = "branch-observation-study")))]
        clauses,
        #[cfg(all(test, not(feature = "branch-observation-study")))]
        variables: compiled.variables,
    })
}

enum ResultOfObligation {
    Sat {
        state: Vec<bool>,
        arguments: Vec<bool>,
    },
    Unsat(InductionProof),
}

fn search(
    problem: &BooleanSafety<'_>,
    obligation: InductionObligation,
    budget: &mut Budget,
) -> Result<ResultOfObligation, Diagnostic> {
    let compiled = compile(problem, obligation, budget)?;
    let work = NonZeroU64::new(budget.remaining).ok_or_else(cutoff)?;
    let recorded = record_search(&compiled.formula, work)?;
    budget.debit(recorded.answer.work.work)?;
    match recorded.answer.verdict {
        BooleanVerdict::Sat(bits) => {
            budget.debit(compiled.formula.literal_occurrences() as u64 + 1)?;
            if !compiled.formula.satisfies(&bits) {
                return Err(invalid_evidence());
            }
            let mut decode = |literals: &[Literal]| {
                budget.debit(literals.len() as u64)?;
                literals
                    .iter()
                    .map(|&literal| {
                        let signed = literal.signed();
                        bits.get(signed.unsigned_abs() as usize - 1)
                            .map(|&value| value == (signed > 0))
                            .ok_or_else(invalid_evidence)
                    })
                    .collect::<Result<Vec<_>, _>>()
            };
            let state = decode(&compiled.source)?;
            let arguments = decode(&compiled.parameters)?;
            Ok(ResultOfObligation::Sat { state, arguments })
        }
        BooleanVerdict::Unsat => {
            let clauses = recorded
                .proof
                .map_err(proof_error)?
                .ok_or_else(invalid_evidence)?;
            verify_proof(&compiled, &clauses, budget)?;
            Ok(ResultOfObligation::Unsat(InductionProof {
                obligation,
                formula_sha256: compiled.sha256,
                clauses,
            }))
        }
        BooleanVerdict::Unknown => Err(cutoff()),
        BooleanVerdict::Unsupported => Err(unsupported()),
    }
}

fn verify_proof(
    compiled: &Compiled,
    clauses: &[Vec<i32>],
    budget: &mut Budget,
) -> Result<(), Diagnostic> {
    let checked = compiled
        .formula
        .check_rup(clauses, checker_limits(budget.remaining))
        .map_err(proof_error)?;
    budget.debit(checked.work)
}

fn obligations(problem: &BooleanSafety<'_>) -> impl Iterator<Item = InductionObligation> {
    std::iter::once(InductionObligation::Initial)
        .chain((0..problem.actions().len()).map(InductionObligation::Preserve))
}

/// Prove a supported Boolean invariant or report why one-step induction failed.
/// A satisfying preservation obligation is a non-inductive state, not a
/// reachable counterexample. An initial violation is evaluated as a legal seed.
pub fn check_induction(
    document: &Document,
    scenario: &str,
    property: &str,
    limit: u64,
) -> Result<InductionReport, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
    let SelectedQuery::Behavior { model, query } = &selected.plan else {
        return Err(unsupported());
    };
    let mut budget = Budget::new(limit);
    let outcome = match budget.typed(|meter| model.admit_boolean_safety(query, meter))? {
        BooleanSafetyAdmission::Ready(problem) => {
            prove(document, scenario, property, &problem, &mut budget)?
        }
        BooleanSafetyAdmission::NoInstance => InductionOutcome::NoInstance,
        BooleanSafetyAdmission::Unsupported => return Err(unsupported()),
    };
    Ok(InductionReport {
        outcome,
        work: budget.limit - budget.remaining,
    })
}

fn prove(
    document: &Document,
    scenario: &str,
    property: &str,
    problem: &BooleanSafety<'_>,
    budget: &mut Budget,
) -> Result<InductionOutcome, Diagnostic> {
    let seed = match search(problem, InductionObligation::Seed, budget)? {
        ResultOfObligation::Sat { state, .. } => state,
        ResultOfObligation::Unsat(proof) => {
            return Ok(InductionOutcome::NoInitialState(evidence(
                document,
                scenario,
                property,
                None,
                vec![proof],
            )));
        }
    };
    verify_seed(problem, &seed, budget)?;
    let mut proofs = Vec::new();
    for obligation in obligations(problem) {
        match search(problem, obligation, budget)? {
            ResultOfObligation::Unsat(proof) => proofs.push(proof),
            ResultOfObligation::Sat { state, arguments } => match obligation {
                InductionObligation::Initial => {
                    verify_seed(problem, &state, budget)?;
                    if budget.typed(|meter| problem.holds(&state, meter))? {
                        return Err(invalid_evidence());
                    }
                    return Ok(InductionOutcome::InitialViolation(state));
                }
                InductionObligation::Preserve(action) => {
                    let target = budget
                        .typed(|meter| problem.successor(action, &state, &arguments, meter))?
                        .ok_or_else(invalid_evidence)?;
                    if !budget.typed(|meter| problem.holds(&state, meter))?
                        || budget.typed(|meter| problem.holds(&target, meter))?
                    {
                        return Err(invalid_evidence());
                    }
                    return Ok(InductionOutcome::NonInductive {
                        action,
                        source: state,
                        arguments,
                        target,
                    });
                }
                InductionObligation::Seed => return Err(invalid_evidence()),
            },
        }
    }
    Ok(InductionOutcome::Holds(evidence(
        document,
        scenario,
        property,
        Some(seed),
        proofs,
    )))
}

fn evidence(
    document: &Document,
    scenario: &str,
    property: &str,
    seed: Option<Vec<bool>>,
    proofs: Vec<InductionProof>,
) -> InductionEvidence {
    InductionEvidence {
        source_sha256: document.source_sha256().to_owned(),
        scenario: scenario.to_owned(),
        property: property.to_owned(),
        seed,
        proofs,
    }
}

fn verify_seed(
    problem: &BooleanSafety<'_>,
    seed: &[bool],
    budget: &mut Budget,
) -> Result<(), Diagnostic> {
    if seed.len() == problem.state_width()
        && budget.typed(|meter| problem.admits_initial(seed, meter))?
    {
        Ok(())
    } else {
        Err(invalid_evidence())
    }
}

/// Recompile and verify a full in-memory evidence bundle against the original selection.
pub fn verify_induction(
    document: &Document,
    scenario: &str,
    property: &str,
    evidence: &InductionEvidence,
    limit: u64,
) -> Result<u64, Diagnostic> {
    if evidence.source_sha256 != document.source_sha256()
        || evidence.scenario != scenario
        || evidence.property != property
    {
        return Err(invalid_evidence());
    }
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
    let SelectedQuery::Behavior { model, query } = &selected.plan else {
        return Err(invalid_evidence());
    };
    let mut budget = Budget::new(limit);
    let BooleanSafetyAdmission::Ready(problem) =
        budget.typed(|meter| model.admit_boolean_safety(query, meter))?
    else {
        return Err(invalid_evidence());
    };
    match &evidence.seed {
        None => {
            let [proof] = evidence.proofs.as_slice() else {
                return Err(invalid_evidence());
            };
            verify_receipt(&problem, InductionObligation::Seed, proof, &mut budget)?;
        }
        Some(seed) => {
            verify_seed(&problem, seed, &mut budget)?;
            if evidence.proofs.len() != problem.actions().len() + 1 {
                return Err(invalid_evidence());
            }
            for (expected, proof) in obligations(&problem).zip(&evidence.proofs) {
                verify_receipt(&problem, expected, proof, &mut budget)?;
            }
        }
    }
    Ok(limit - budget.remaining)
}

fn verify_receipt(
    problem: &BooleanSafety<'_>,
    expected: InductionObligation,
    proof: &InductionProof,
    budget: &mut Budget,
) -> Result<(), Diagnostic> {
    if proof.obligation != expected {
        return Err(invalid_evidence());
    }
    let compiled = compile(problem, expected, budget)?;
    if proof.formula_sha256 != compiled.sha256 {
        return Err(invalid_evidence());
    }
    verify_proof(&compiled, &proof.clauses, budget)
}
