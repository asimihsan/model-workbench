//! Experimental SAT-order batches of distinct labeled source configurations.

use std::num::{NonZeroU64, NonZeroUsize};

use constraint_solver_conflict_graph_backend::boolean_clauses::{
    BooleanVerdict, LearningLimits, LearningMode,
};

use crate::{
    Diagnostic, DiagnosticKind, Document, EnumerationStatus, INSTANCE_BYTE_LIMIT, Outcome,
    configuration::encode_configuration,
    elaborate::{SelectedQuery, elaborate_with_storage},
    enumeration::INSTANCE_PAGE_LIMIT,
};

use super::{CLAUSE_LIMIT, LEARNED_CLAUSE_WIDTH, LITERAL_LIMIT, bounded_formula};
use crate::satisfiability::{StructuralFormula, StructureLimits, compile_selected};

/// One bounded batch in SAT discovery order. It has no ordinary enumeration cursor.
#[derive(Debug)]
pub struct OwnedEnumerationStudy {
    pub status: EnumerationStatus,
    pub artifacts: Vec<Vec<u8>>,
    pub search_work: u64,
    pub verification_work: u64,
    pub solves: usize,
    pub blocking_literals: usize,
}

struct Study<'a> {
    formula: &'a StructuralFormula,
    document: &'a Document,
    model: &'a str,
    scenario: &'a str,
    work_limit: u64,
    report: OwnedEnumerationStudy,
    artifact_bytes: usize,
}

impl Study<'_> {
    fn remaining(&self) -> u64 {
        self.work_limit - self.report.search_work - self.report.verification_work
    }

    fn solve(&mut self, clauses: &[Vec<i32>]) -> Result<BooleanVerdict, Diagnostic> {
        let Some(work) = NonZeroU64::new(self.remaining()) else {
            return Ok(BooleanVerdict::Unknown);
        };
        let formula = match bounded_formula(self.formula.variables as usize, clauses) {
            Ok(formula) => formula,
            Err(error) if error.kind == DiagnosticKind::Cutoff => {
                return Ok(BooleanVerdict::Unknown);
            }
            Err(error) => return Err(error),
        };
        self.report.solves += 1;
        let answer = formula
            .solve_learning_with_mode(
                LearningLimits {
                    work,
                    learned_clauses: CLAUSE_LIMIT,
                    learned_literals: LITERAL_LIMIT,
                    learned_clause_width: LEARNED_CLAUSE_WIDTH,
                },
                LearningMode::Scan,
            )
            .map_err(evaluation)?;
        if answer.work.work > work.get()
            || (answer.verdict == BooleanVerdict::Unknown) != answer.cutoff.is_some()
        {
            return Err(evaluation(
                "solver verdict disagrees with work or termination",
            ));
        }
        self.report.search_work += answer.work.work;
        match &answer.verdict {
            BooleanVerdict::Sat(bits) if !formula.satisfies(bits) => Err(evaluation(
                "solver assignment violates a blocking clause or input",
            )),
            BooleanVerdict::Unsupported => Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                "solver cannot enumerate this structural formula",
            )),
            _ => Ok(answer.verdict),
        }
    }

    fn verify(
        &mut self,
        bits: &[bool],
        target: bool,
    ) -> Result<Option<crate::Instance>, Diagnostic> {
        let budget = self.remaining();
        let checked =
            self.formula
                .verify_configuration(self.document, bits, Some(budget), target)?;
        if checked.work > budget {
            return Err(evaluation(
                "typed verification exceeded the enumeration budget",
            ));
        }
        self.report.verification_work += checked.work;
        match (checked.outcome, checked.instance, target) {
            (Outcome::Cutoff, None, _) => Ok(None),
            (Outcome::InstanceFound, Some(instance), true)
            | (Outcome::InstanceNotFound, Some(instance), false) => Ok(Some(instance)),
            _ => Err(evaluation(
                "typed verification disagrees with the enumeration phase",
            )),
        }
    }

    fn facts_only(&mut self) -> Result<EnumerationStatus, Diagnostic> {
        let formula = self.formula;
        Ok(match self.solve(&formula.clauses)? {
            BooleanVerdict::Unsat => EnumerationStatus::NoInstance,
            BooleanVerdict::Unknown => EnumerationStatus::Cutoff,
            BooleanVerdict::Sat(bits) => {
                if self.verify(&bits, false)?.is_some() {
                    EnumerationStatus::Exhausted
                } else {
                    EnumerationStatus::Cutoff
                }
            }
            BooleanVerdict::Unsupported => unreachable!("solve rejects unsupported queries"),
        })
    }

    fn store(&mut self, instance: crate::Instance) -> Result<bool, Diagnostic> {
        let artifact = match encode_configuration(
            self.document.source_sha256(),
            self.model,
            self.scenario,
            instance,
        ) {
            Ok(artifact) => artifact,
            Err(error) if error.kind == DiagnosticKind::Cutoff => return Ok(false),
            Err(error) => return Err(error),
        };
        if artifact.len() > INSTANCE_BYTE_LIMIT - self.artifact_bytes {
            return Ok(false);
        }
        self.artifact_bytes += artifact.len();
        self.report.artifacts.push(artifact);
        Ok(true)
    }

    fn run(&mut self, limit: usize) -> Result<EnumerationStatus, Diagnostic> {
        let mut clauses = self.formula.clauses.clone();
        clauses.push(vec![self.formula.target]);
        loop {
            match self.solve(&clauses)? {
                BooleanVerdict::Unknown => return Ok(EnumerationStatus::Cutoff),
                BooleanVerdict::Unsat if self.report.artifacts.is_empty() => {
                    return self.facts_only();
                }
                BooleanVerdict::Unsat => return Ok(EnumerationStatus::Exhausted),
                BooleanVerdict::Unsupported => unreachable!("solve rejects unsupported queries"),
                BooleanVerdict::Sat(bits) => {
                    let Some(instance) = self.verify(&bits, true)? else {
                        return Ok(EnumerationStatus::Cutoff);
                    };
                    if self.report.artifacts.len() == limit {
                        return Ok(EnumerationStatus::More);
                    }
                    if !self.store(instance)? {
                        return Ok(EnumerationStatus::Cutoff);
                    }
                    let Some(block) = self.formula.block_labeled_assignment(&bits) else {
                        return Ok(EnumerationStatus::Cutoff);
                    };
                    if clauses.len() == CLAUSE_LIMIT
                        || self.formula.literal_occurrences
                            + 1
                            + self.report.blocking_literals
                            + block.len()
                            > LITERAL_LIMIT
                    {
                        return Ok(EnumerationStatus::Cutoff);
                    }
                    self.report.blocking_literals += block.len();
                    clauses.push(block);
                }
            }
        }
    }
}

impl StructuralFormula {
    fn block_labeled_assignment(&self, bits: &[bool]) -> Option<Vec<i32>> {
        let mut block = Vec::new();
        for choice in &self.constants {
            choice.block_assignment(bits, &mut block, StructureLimits::CLAUSE_WIDTH)?;
        }
        Some(block)
    }
}

fn evaluation(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Evaluation, message)
}

/// Study one batch by fresh solves, blocking complete labeled source choices.
/// Each returned artifact is replayed with the ordinary typed evaluator.
pub fn enumerate_owned_study(
    document: &Document,
    scenario: &str,
    property: &str,
    limit: NonZeroUsize,
    work_limit: u64,
) -> Result<OwnedEnumerationStudy, Diagnostic> {
    if limit.get() > INSTANCE_PAGE_LIMIT {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            "result limit exceeds the instance page limit",
        ));
    }
    let selection =
        elaborate_with_storage(document.tree.root(), scenario, property, Default::default())?;
    if !matches!(
        &selection.plan,
        SelectedQuery::Structural {
            universal: false,
            ..
        }
    ) {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "owned enumeration requires find instance",
        ));
    }
    let formula = compile_selected(document, scenario, property, &selection)?;
    enumerate_formula(
        &formula,
        document,
        &selection.model_name,
        scenario,
        limit.get(),
        work_limit,
    )
}

fn enumerate_formula(
    formula: &StructuralFormula,
    document: &Document,
    model: &str,
    scenario: &str,
    limit: usize,
    work_limit: u64,
) -> Result<OwnedEnumerationStudy, Diagnostic> {
    let mut study = Study {
        formula,
        document,
        model,
        scenario,
        work_limit,
        report: OwnedEnumerationStudy {
            status: EnumerationStatus::Cutoff,
            artifacts: Vec::new(),
            search_work: 0,
            verification_work: 0,
            solves: 0,
            blocking_literals: 0,
        },
        artifact_bytes: 0,
    };
    study.report.status = study.run(limit)?;
    Ok(study.report)
}

#[cfg(test)]
mod tests;
