//! Bounded clause compilation for structural solver experiments.

mod circuit;
mod domain;
#[cfg(all(
    feature = "behavioral-reduction-study",
    feature = "owned-structural-solver"
))]
mod induction;
#[cfg(all(
    feature = "behavioral-reduction-study",
    feature = "owned-structural-solver"
))]
pub use induction::{
    InductionEvidence, InductionObligation, InductionOutcome, InductionProof, InductionReport,
    check_induction, verify_induction,
};
mod lower;
mod proof;
mod timing;
#[cfg(all(feature = "owned-structural-solver", not(target_family = "wasm")))]
pub use owned::{
    OwnedEnumerationCursor, OwnedEnumerationCutoff, OwnedEnumerationPage, OwnedEnumerationStudy,
    enumerate_owned_page, enumerate_owned_study,
};
pub use proof::{STRUCTURAL_PROOF_BYTE_LIMIT, StructuralProof, StructuralProofPhase};
use timing::{Phase, Timer};
#[cfg(all(
    feature = "owned-structural-solver",
    feature = "instrumentation",
    not(target_family = "wasm")
))]
pub use {
    owned::{check_owned_profiled, check_owned_verified_profiled},
    timing::PhaseTimings,
};
#[cfg(feature = "owned-structural-solver")]
mod owned;
#[cfg(feature = "owned-structural-solver")]
pub use owned::{
    CheckedStructuralProof, OwnedCheckEvidence, OwnedLearningMode, OwnedStructuralAnswer,
    StructuralPhaseWork, VERIFIED_STRUCTURAL_WORK_VERSION, VerifiedContradiction,
    VerifiedStructuralCheck, VerifiedStructuralCutoff, check_owned, check_owned_verified,
    solve_owned, solve_owned_with_mode,
};
#[cfg(feature = "owned-structural-solver")]
pub(crate) use owned::{check_owned_selected, check_verified_formula};

use std::rc::Rc;

use model_workbench_core::{Meter, StaticVerdict, Value};

use crate::elaborate::{SelectedQuery, Selection, elaborate_with_storage};
use crate::{DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Outcome};

use self::circuit::{Circuit, Limits};
use self::domain::{CandidateBudget, Choice, input, unsupported};
use self::lower::Lowerer;

struct StructureLimits;

impl StructureLimits {
    const VARIABLES: u32 = 16_384;
    const CLAUSE_WIDTH: usize = 256;
}

/// Maximum clauses accepted by the comparable DIMACS probe.
pub const CLAUSE_LIMIT: usize = 65_536;
/// Maximum literal occurrences accepted by the comparable DIMACS probe.
pub const LITERAL_LIMIT: usize = 262_144;

/// A clause formula whose base constraints represent admissible configurations.
/// The target represents a match for an existential query and a violation for
/// a universal query.
pub struct StructuralFormula {
    pub variables: u32,
    pub clauses: Vec<Vec<i32>>,
    pub literal_occurrences: usize,
    pub target: i32,
    constants: Vec<Rc<Choice>>,
    source_sha256: String,
    scenario: String,
    property: String,
}

/// Typed replay of a complete structural assignment.
#[derive(Debug)]
pub struct StructuralVerification {
    /// Verdict for this single pinned configuration.
    pub outcome: Outcome,
    pub work: u64,
    /// Set only when typed verification completed.
    pub instance: Option<crate::Instance>,
}

impl StructuralFormula {
    /// Check a solver witness against both its clauses and the original typed query.
    /// A valid witness yields `InstanceFound` or `Violation` according to query polarity.
    /// A bounded typed check can return a cutoff, which callers must propagate.
    pub fn verify_match(
        &self,
        document: &Document,
        assignment: &[bool],
        work_limit: Option<u64>,
    ) -> Result<Outcome, Diagnostic> {
        self.verify_assignment(document, assignment, work_limit, true)
    }

    /// Verify a target witness or an admissible nonmatching configuration.
    /// The result is local to the pinned assignment and cannot establish
    /// target unsatisfiability. A cutoff carries no instance.
    pub fn verify_configuration(
        &self,
        document: &Document,
        assignment: &[bool],
        work_limit: Option<u64>,
        require_target: bool,
    ) -> Result<StructuralVerification, Diagnostic> {
        self.verify_configuration_with_timer(
            document,
            assignment,
            work_limit,
            require_target,
            &mut Timer::default(),
        )
        .map(|(verified, _)| verified)
    }

    // The second result identifies a cutoff while materializing the instance.
    fn verify_configuration_with_timer(
        &self,
        document: &Document,
        assignment: &[bool],
        work_limit: Option<u64>,
        require_target: bool,
        timer: &mut Timer,
    ) -> Result<(StructuralVerification, bool), Diagnostic> {
        let (mut outcome, work, selected, values) =
            self.check_assignment(document, assignment, work_limit, require_target, timer)?;
        let mut materialization_limited = false;
        let instance = if outcome == Outcome::Cutoff {
            None
        } else {
            timer.measure(Phase::MaterializeInstance, || {
                if !crate::enumeration::name_bytes_fit(
                    &selected,
                    &values,
                    crate::INSTANCE_BYTE_LIMIT,
                ) {
                    outcome = Outcome::Cutoff;
                    materialization_limited = true;
                    return None;
                }
                Some(crate::report::instance(&selected, values))
            })
        };
        Ok((
            StructuralVerification {
                outcome,
                work,
                instance,
            },
            materialization_limited,
        ))
    }

    fn verify_assignment(
        &self,
        document: &Document,
        assignment: &[bool],
        work_limit: Option<u64>,
        require_target: bool,
    ) -> Result<Outcome, Diagnostic> {
        self.check_assignment(
            document,
            assignment,
            work_limit,
            require_target,
            &mut Timer::default(),
        )
        .map(|(outcome, _, _, _)| outcome)
    }

    fn check_assignment(
        &self,
        document: &Document,
        assignment: &[bool],
        work_limit: Option<u64>,
        require_target: bool,
        timer: &mut Timer,
    ) -> Result<(Outcome, u64, Selection, Vec<Value>), Diagnostic> {
        if document.source_sha256() != self.source_sha256 {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                "solver formula is bound to a different source document",
            ));
        }
        let values = timer
            .measure(Phase::DecodeAssignment, || {
                self.decode_values(assignment, require_target)
            })
            .ok_or_else(|| {
                Diagnostic::new(
                    DiagnosticKind::Input,
                    "assignment does not satisfy the requested compiled clauses",
                )
            })?;
        let selected = timer.measure(Phase::ElaborateTypedCheck, || {
            elaborate_with_storage(
                document.tree.root(),
                &self.scenario,
                &self.property,
                Default::default(),
            )
        })?;
        let SelectedQuery::Structural {
            model,
            predicate,
            universal,
        } = &selected.plan
        else {
            return Err(unsupported(
                "clause verification requires a structural query",
            ));
        };
        let meter = Meter::new(Some(work_limit.unwrap_or(DEFAULT_WORK_LIMIT)));
        let verdict = timer.measure(Phase::EvaluateTypedCheck, || {
            model.run_pinned(predicate, &values, &meter).verdict
        });
        let outcome = match verdict {
            StaticVerdict::Found(_) if require_target && *universal => Ok(Outcome::Violation),
            StaticVerdict::Found(_) if require_target => Ok(Outcome::InstanceFound),
            StaticVerdict::Unreachable if !require_target && *universal => Ok(Outcome::Holds),
            StaticVerdict::Unreachable if !require_target => Ok(Outcome::InstanceNotFound),
            StaticVerdict::Cutoff => Ok(Outcome::Cutoff),
            _ => Err(Diagnostic::new(
                DiagnosticKind::Evaluation,
                "compiled assignment disagrees with the original structural query",
            )),
        }?;
        Ok((outcome, meter.work(), selected, values))
    }

    /// Decode a complete satisfying assignment, including all auxiliary bits.
    /// The caller must also check the reconstructed values with typed evaluation.
    pub fn decode_values(&self, assignment: &[bool], require_target: bool) -> Option<Vec<Value>> {
        let holds = |literal: i32| {
            assignment
                .get((literal.unsigned_abs() as usize).checked_sub(1)?)
                .map(|&bit| bit == (literal > 0))
        };
        if assignment.len() != self.variables as usize
            || (require_target && holds(self.target) != Some(true))
            || !self
                .clauses
                .iter()
                .all(|clause| clause.iter().any(|&literal| holds(literal) == Some(true)))
        {
            return None;
        }
        self.constants
            .iter()
            .map(|choice| choice.decode(assignment))
            .collect()
    }
}

/// Compile the supported structural fragment without selecting a solver.
/// Unsupported expressions and resource cutoffs remain distinct diagnostics.
pub fn compile(
    document: &Document,
    scenario: &str,
    property: &str,
) -> Result<StructuralFormula, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, Default::default())?;
    compile_selected(document, scenario, property, &selected)
}

/// Compile one direct, fixed upper bound for an otherwise free relation.
/// The ordinary compiler remains the reference for formula identity.
#[cfg(feature = "instrumentation")]
pub fn compile_with_relation_upper_bound(
    document: &Document,
    scenario: &str,
    property: &str,
) -> Result<StructuralFormula, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, Default::default())?;
    compile_selected_with_bounds(document, scenario, property, &selected, true)
}

pub(crate) fn compile_selected(
    document: &Document,
    scenario: &str,
    property: &str,
    selected: &Selection,
) -> Result<StructuralFormula, Diagnostic> {
    compile_selected_with_bounds(document, scenario, property, selected, false)
}

fn compile_selected_with_bounds(
    document: &Document,
    scenario: &str,
    property: &str,
    selected: &Selection,
    infer_bound: bool,
) -> Result<StructuralFormula, Diagnostic> {
    const TUPLE_LIMIT: usize = 4096;
    let SelectedQuery::Structural {
        model, predicate, ..
    } = &selected.plan
    else {
        return Err(unsupported(
            "clause compilation requires a structural query",
        ));
    };
    let mut circuit = Circuit::new(Limits {
        variables: StructureLimits::VARIABLES,
        clauses: CLAUSE_LIMIT,
        literal_occurrences: LITERAL_LIMIT,
        clause_width: StructureLimits::CLAUSE_WIDTH,
    })?;
    let (declarations, facts) = model.structural_inputs();
    let upper = if infer_bound {
        let (declarations, _) = model.structural_inputs();
        domain::relation_upper_bound(&declarations.collect::<Vec<_>>(), facts)
    } else {
        None
    };
    let mut candidate_budget = CandidateBudget::new(TUPLE_LIMIT, 262_144);
    let constants = declarations
        .enumerate()
        .map(|(index, (sort, fixed))| {
            if let Some((bounded, value)) = upper
                && bounded == index
            {
                domain::bounded_relation(sort, value, &mut circuit, &mut candidate_budget)
            } else {
                input(sort, fixed, &mut circuit, &mut candidate_budget)
            }
            .map(Rc::new)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut lowerer = Lowerer::new(circuit, constants.clone(), candidate_budget, 262_144);
    for fact in facts {
        let required = lowerer.predicate(fact)?;
        lowerer.circuit.assert(required)?;
    }
    // Elaboration already negates the predicate for a universal check.
    let target = lowerer.predicate(predicate)?.signed();
    let formula = lowerer.circuit.finish();
    Ok(StructuralFormula {
        variables: formula.variables,
        clauses: formula
            .clauses
            .into_iter()
            .map(|clause| clause.into_iter().map(circuit::Literal::signed).collect())
            .collect(),
        literal_occurrences: formula.literal_occurrences,
        target,
        constants,
        source_sha256: document.source_sha256().to_owned(),
        scenario: scenario.to_owned(),
        property: property.to_owned(),
    })
}
