//! Optional owned solver for structural workloads that fit finite clauses.

use std::num::NonZeroU64;

use constraint_solver_conflict_graph_backend::boolean_clauses::{
    BooleanFormula, BooleanVerdict, ClauseLimits, LearningAnswer, LearningLimits, LearningStop,
};

pub use constraint_solver_conflict_graph_backend::boolean_clauses::LearningMode as OwnedLearningMode;

use crate::{Diagnostic, DiagnosticKind, Document, Outcome};

use super::{
    CLAUSE_LIMIT, LITERAL_LIMIT, Phase, StructuralFormula, StructureLimits, Timer, compile,
};

#[cfg(all(feature = "instrumentation", not(target_family = "wasm")))]
mod enumeration_study;
#[cfg(all(feature = "instrumentation", not(target_family = "wasm")))]
pub use enumeration_study::{
    OwnedEnumerationCursor, OwnedEnumerationCutoff, OwnedEnumerationPage, OwnedEnumerationStudy,
    enumerate_owned_page, enumerate_owned_study,
};

mod proof;
pub use proof::CheckedStructuralProof;
mod verified;
#[cfg(all(feature = "instrumentation", not(target_family = "wasm")))]
pub use verified::check_owned_verified_profiled;
pub(crate) use verified::check_verified_formula;
pub use verified::{
    VERIFIED_STRUCTURAL_WORK_VERSION, VerifiedContradiction, VerifiedStructuralCheck,
    VerifiedStructuralCutoff, check_owned_verified,
};

// Keep the learned clause limit separate from the input width. The larger
// structural workload needs wider learned clauses within the same total
// literal and clause limits.
const LEARNED_CLAUSE_WIDTH: usize = 512;

/// Result of the bounded two-stage solver check.
#[derive(Debug, Eq, PartialEq)]
pub enum OwnedStructuralAnswer {
    /// Complete Boolean witness independently rechecked by the typed evaluator.
    Match { assignment: Vec<bool> },
    /// Some configuration satisfies the facts, and none match the target.
    NoMatch,
    /// A complete typed configuration violates a universal property.
    Violation { assignment: Vec<bool> },
    /// Some configuration satisfies the facts, and none violate the property.
    Holds,
    /// The facts alone have no satisfying assignment.
    NoAdmissibleConfiguration,
    /// Clause search or typed verification exhausted its allowance.
    Cutoff,
    /// Learned clauses exhausted their storage allowance.
    LearnedStorageCutoff,
    /// The backend cannot answer this formula under the selected options.
    Unsupported,
}

fn solve_formula(
    variables: usize,
    clauses: &[Vec<i32>],
    work: NonZeroU64,
    mode: OwnedLearningMode,
    timer: &mut Timer,
    [prepare, solve]: [Phase; 2],
) -> Result<LearningAnswer, Diagnostic> {
    let formula = timer.measure(prepare, || bounded_formula(variables, clauses))?;
    let answer = timer
        .measure(solve, || {
            formula.solve_learning_with_mode(
                LearningLimits {
                    work,
                    learned_clauses: CLAUSE_LIMIT,
                    learned_literals: LITERAL_LIMIT,
                    learned_clause_width: LEARNED_CLAUSE_WIDTH,
                },
                mode,
            )
        })
        .map_err(|error| Diagnostic::new(DiagnosticKind::Evaluation, error))?;
    if (answer.verdict == BooleanVerdict::Unknown) != answer.cutoff.is_some() {
        return Err(Diagnostic::new(
            DiagnosticKind::Evaluation,
            "owned Boolean verdict disagrees with its search termination",
        ));
    }
    Ok(answer)
}

fn bounded_formula(variables: usize, clauses: &[Vec<i32>]) -> Result<BooleanFormula, Diagnostic> {
    BooleanFormula::new(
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
    })
}

/// Search the target first and check the facts alone only if the target is UNSAT.
/// The two solver calls together receive at most `search_work`. Typed witness
/// verification has a separate work allowance.
pub fn solve_owned(
    document: &Document,
    scenario: &str,
    property: &str,
    search_work: NonZeroU64,
    verification_work: Option<u64>,
) -> Result<OwnedStructuralAnswer, Diagnostic> {
    solve_owned_with_mode(
        document,
        scenario,
        property,
        search_work,
        verification_work,
        OwnedLearningMode::Scan,
    )
}

/// Run the typed two-stage check with an explicit solver mode.
/// Both Boolean stages use the selected mode. The typed witness verification
/// allowance is independent of the Boolean search allowance.
pub fn solve_owned_with_mode(
    document: &Document,
    scenario: &str,
    property: &str,
    search_work: NonZeroU64,
    verification_work: Option<u64>,
    mode: OwnedLearningMode,
) -> Result<OwnedStructuralAnswer, Diagnostic> {
    run_owned(
        document,
        compile(document, scenario, property)?,
        search_work,
        verification_work,
        mode,
        &mut OwnedCheckEvidence::default(),
    )
}

/// Work allowed and consumed by one executed phase.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct StructuralPhaseWork {
    pub limit: u64,
    pub used: u64,
}

/// Measurements and typed evidence for an owned structural check.
#[derive(Debug, Default)]
pub struct OwnedCheckEvidence {
    pub target: Option<StructuralPhaseWork>,
    pub facts: Option<StructuralPhaseWork>,
    pub verification: Option<StructuralPhaseWork>,
    pub instance: Option<crate::Instance>,
    retain_instance: bool,
    timer: Timer,
}

impl OwnedCheckEvidence {
    fn verify(
        &mut self,
        formula: &StructuralFormula,
        document: &Document,
        assignment: &[bool],
        limit: Option<u64>,
        require_target: bool,
    ) -> Result<Outcome, Diagnostic> {
        if !self.retain_instance {
            return formula.verify_assignment(document, assignment, limit, require_target);
        }
        let (verified, _) = formula.verify_configuration_with_timer(
            document,
            assignment,
            limit,
            require_target,
            &mut self.timer,
        )?;
        self.verification = Some(StructuralPhaseWork {
            limit: limit.unwrap_or(crate::DEFAULT_WORK_LIMIT),
            used: verified.work,
        });
        self.instance = verified.instance;
        Ok(verified.outcome)
    }
}

/// Give Boolean search and typed verification one metered allowance, reserving
/// half for verification. Compilation has separate fixed resource bounds.
pub fn check_owned(
    document: &Document,
    scenario: &str,
    property: &str,
    work: u64,
) -> Result<(OwnedStructuralAnswer, OwnedCheckEvidence), Diagnostic> {
    check_owned_with_timer(document, scenario, property, work, Timer::default())
}

#[cfg(all(feature = "instrumentation", not(target_family = "wasm")))]
/// Run the ordinary owned check and measure each executed phase with a native clock.
/// The solver phase includes backend watch preparation and propagation.
pub fn check_owned_profiled(
    document: &Document,
    scenario: &str,
    property: &str,
    work: u64,
) -> Result<
    (
        OwnedStructuralAnswer,
        OwnedCheckEvidence,
        super::PhaseTimings,
    ),
    Diagnostic,
> {
    let (answer, mut evidence) =
        check_owned_with_timer(document, scenario, property, work, Timer::enabled())?;
    let timings = std::mem::take(&mut evidence.timer).finish();
    Ok((answer, evidence, timings))
}

fn check_owned_with_timer(
    document: &Document,
    scenario: &str,
    property: &str,
    work: u64,
    mut timer: Timer,
) -> Result<(OwnedStructuralAnswer, OwnedCheckEvidence), Diagnostic> {
    let formula = timer.measure(Phase::Compile, || compile(document, scenario, property))?;
    check_owned_formula(document, formula, work, timer)
}

pub(crate) fn check_owned_selected(
    document: &Document,
    scenario: &str,
    property: &str,
    selected: &crate::elaborate::Selection,
    work: u64,
) -> Result<(OwnedStructuralAnswer, OwnedCheckEvidence), Diagnostic> {
    let formula = super::compile_selected(document, scenario, property, selected)?;
    check_owned_formula(document, formula, work, Timer::default())
}

fn check_owned_formula(
    document: &Document,
    formula: StructuralFormula,
    work: u64,
    timer: Timer,
) -> Result<(OwnedStructuralAnswer, OwnedCheckEvidence), Diagnostic> {
    let mut evidence = OwnedCheckEvidence {
        retain_instance: true,
        timer,
        ..Default::default()
    };
    let Some(search) = NonZeroU64::new(work / 2) else {
        return Ok((OwnedStructuralAnswer::Cutoff, evidence));
    };
    let answer = run_owned(
        document,
        formula,
        search,
        Some(work - search.get()),
        OwnedLearningMode::Scan,
        &mut evidence,
    )?;
    Ok((answer, evidence))
}

fn run_owned(
    document: &Document,
    mut formula: StructuralFormula,
    search_work: NonZeroU64,
    verification_work: Option<u64>,
    mode: OwnedLearningMode,
    evidence: &mut OwnedCheckEvidence,
) -> Result<OwnedStructuralAnswer, Diagnostic> {
    let target_budget = NonZeroU64::new(search_work.get().div_ceil(2)).expect("positive share");
    let facts_budget = NonZeroU64::new(search_work.get() - target_budget.get());
    formula.clauses.push(vec![formula.target]);
    let target = solve_formula(
        formula.variables as usize,
        &formula.clauses,
        target_budget,
        mode,
        &mut evidence.timer,
        [Phase::TargetPrepare, Phase::TargetSolve],
    )?;
    formula.clauses.pop();
    evidence.target = Some(StructuralPhaseWork {
        limit: target_budget.get(),
        used: target.work.work,
    });
    match (target.verdict, target.cutoff) {
        (_, Some(LearningStop::LearnedStorage)) => Ok(OwnedStructuralAnswer::LearnedStorageCutoff),
        (_, Some(LearningStop::Work)) => Ok(OwnedStructuralAnswer::Cutoff),
        (BooleanVerdict::Sat(assignment), None) => {
            match evidence.verify(&formula, document, &assignment, verification_work, true)? {
                Outcome::InstanceFound => Ok(OwnedStructuralAnswer::Match { assignment }),
                Outcome::Violation => Ok(OwnedStructuralAnswer::Violation { assignment }),
                Outcome::Cutoff => Ok(OwnedStructuralAnswer::Cutoff),
                _ => Err(Diagnostic::new(
                    DiagnosticKind::Evaluation,
                    "unexpected typed verification outcome",
                )),
            }
        }
        (BooleanVerdict::Unknown, None) => unreachable!("checked termination"),
        (BooleanVerdict::Unsupported, None) => Ok(OwnedStructuralAnswer::Unsupported),
        (BooleanVerdict::Unsat, None) => {
            let Some(facts_budget) = facts_budget else {
                return Ok(OwnedStructuralAnswer::Cutoff);
            };
            let facts = solve_formula(
                formula.variables as usize,
                &formula.clauses,
                facts_budget,
                mode,
                &mut evidence.timer,
                [Phase::FactsPrepare, Phase::FactsSolve],
            )?;
            evidence.facts = Some(StructuralPhaseWork {
                limit: facts_budget.get(),
                used: facts.work.work,
            });
            Ok(match (facts.verdict, facts.cutoff) {
                (BooleanVerdict::Sat(assignment), None) => match evidence.verify(
                    &formula,
                    document,
                    &assignment,
                    verification_work,
                    false,
                )? {
                    Outcome::InstanceNotFound => OwnedStructuralAnswer::NoMatch,
                    Outcome::Holds => OwnedStructuralAnswer::Holds,
                    Outcome::Cutoff => OwnedStructuralAnswer::Cutoff,
                    _ => {
                        return Err(Diagnostic::new(
                            DiagnosticKind::Evaluation,
                            "unexpected typed facts verification outcome",
                        ));
                    }
                },
                (BooleanVerdict::Unsat, None) => OwnedStructuralAnswer::NoAdmissibleConfiguration,
                (BooleanVerdict::Unknown, None) => unreachable!("checked termination"),
                (_, Some(LearningStop::Work)) => OwnedStructuralAnswer::Cutoff,
                (_, Some(LearningStop::LearnedStorage)) => {
                    OwnedStructuralAnswer::LearnedStorageCutoff
                }
                (BooleanVerdict::Unsupported, None) => OwnedStructuralAnswer::Unsupported,
            })
        }
    }
}
