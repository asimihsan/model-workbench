//! Experimental SAT-order batches of distinct labeled source configurations.

use std::num::{NonZeroU64, NonZeroUsize};

use constraint_solver_conflict_graph_backend::boolean_clauses::{
    BooleanFormula, BooleanVerdict, LearningStop, ProofError,
};

use crate::{
    Diagnostic, DiagnosticKind, Document, EnumerationStatus, INSTANCE_BYTE_LIMIT, Outcome,
    configuration::encode_configuration,
    elaborate::{SelectedQuery, elaborate_with_storage},
    enumeration::INSTANCE_PAGE_LIMIT,
};

use super::{
    CLAUSE_LIMIT, LITERAL_LIMIT, bounded_formula,
    proof::{checker_limits, record_search},
};
use crate::satisfiability::{StructuralFormula, StructureLimits, compile_selected};

mod cursor;

pub use cursor::OwnedEnumerationCursor;
use cursor::{POSITION_LIMIT, artifact_digest};

/// The resource that stopped an experimental enumeration.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnedEnumerationCutoff {
    Work,
    LearnedStorage,
    ProofRecording,
    ProofChecking,
    ProofCheckingStorage,
    Formula,
    Position,
    Artifact,
    PageBytes,
    Blocking,
}

/// One experimental page. A work cutoff before a new result retains the
/// supplied cursor. Fixed limits return no cursor.
#[derive(Debug)]
pub struct OwnedEnumerationPage {
    pub report: OwnedEnumerationStudy,
    pub prefix_work: u64,
    pub next_cursor: Option<OwnedEnumerationCursor>,
}

/// One bounded batch in SAT discovery order. It has no ordinary enumeration cursor.
#[derive(Debug)]
pub struct OwnedEnumerationStudy {
    pub status: EnumerationStatus,
    pub cutoff: Option<OwnedEnumerationCutoff>,
    pub artifacts: Vec<Vec<u8>>,
    pub search_work: u64,
    pub verification_work: u64,
    pub proof_work: u64,
    pub solves: usize,
    pub blocking_literals: usize,
}

impl OwnedEnumerationStudy {
    /// Work charged to search, typed verification, and contradiction checking.
    pub fn work_used(&self) -> u64 {
        self.search_work + self.verification_work + self.proof_work
    }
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
        self.work_limit - self.report.work_used()
    }

    fn cutoff(&mut self, reason: OwnedEnumerationCutoff) -> EnumerationStatus {
        self.report.cutoff = Some(reason);
        EnumerationStatus::Cutoff
    }

    fn solve(&mut self, clauses: &[Vec<i32>]) -> Result<BooleanVerdict, Diagnostic> {
        let Some(work) = NonZeroU64::new(self.remaining()) else {
            self.cutoff(OwnedEnumerationCutoff::Work);
            return Ok(BooleanVerdict::Unknown);
        };
        let formula = match bounded_formula(self.formula.variables as usize, clauses) {
            Ok(formula) => formula,
            Err(error) if error.kind == DiagnosticKind::Cutoff => {
                self.cutoff(OwnedEnumerationCutoff::Formula);
                return Ok(BooleanVerdict::Unknown);
            }
            Err(error) => return Err(error),
        };
        self.report.solves += 1;
        let recorded = record_search(&formula, work)?;
        let answer = recorded.answer;
        if answer.work.work > work.get()
            || (answer.verdict == BooleanVerdict::Unknown) != answer.cutoff.is_some()
        {
            return Err(evaluation(
                "solver verdict disagrees with work or termination",
            ));
        }
        self.report.search_work += answer.work.work;
        if let Some(stop) = answer.cutoff {
            self.cutoff(match stop {
                LearningStop::Work => OwnedEnumerationCutoff::Work,
                LearningStop::LearnedStorage => OwnedEnumerationCutoff::LearnedStorage,
            });
        }
        match &answer.verdict {
            BooleanVerdict::Sat(bits) if !formula.satisfies(bits) => Err(evaluation(
                "solver assignment violates a blocking clause or input",
            )),
            BooleanVerdict::Unsat => self.check_proof(&formula, recorded.proof),
            BooleanVerdict::Unsupported => Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                "solver cannot enumerate this structural formula",
            )),
            _ => Ok(answer.verdict),
        }
    }

    fn check_proof(
        &mut self,
        formula: &BooleanFormula,
        proof: Result<Option<Vec<Vec<i32>>>, ProofError>,
    ) -> Result<BooleanVerdict, Diagnostic> {
        let clauses = match proof {
            Ok(Some(clauses)) => clauses,
            Err(ProofError::Limit(_)) => {
                self.cutoff(OwnedEnumerationCutoff::ProofRecording);
                return Ok(BooleanVerdict::Unknown);
            }
            Ok(None) => return Err(evaluation("UNSAT enumeration search yielded no proof")),
            Err(error) => return Err(evaluation(error.to_string())),
        };
        let limit = self.remaining();
        let (work, verdict) = match formula.check_rup(&clauses, checker_limits(limit)) {
            Ok(checked) => (checked.work, BooleanVerdict::Unsat),
            Err(ProofError::Cutoff { work }) => {
                self.cutoff(OwnedEnumerationCutoff::ProofChecking);
                (work, BooleanVerdict::Unknown)
            }
            Err(ProofError::Limit(_)) => {
                self.cutoff(OwnedEnumerationCutoff::ProofCheckingStorage);
                return Ok(BooleanVerdict::Unknown);
            }
            Err(error) => return Err(evaluation(error.to_string())),
        };
        if work > limit {
            return Err(evaluation(
                "proof verification exceeded the enumeration budget",
            ));
        }
        self.report.proof_work += work;
        Ok(verdict)
    }

    fn verify(
        &mut self,
        bits: &[bool],
        target: bool,
    ) -> Result<Option<crate::Instance>, Diagnostic> {
        let budget = self.remaining();
        let (checked, materialization_limited) = self.formula.verify_configuration_with_timer(
            self.document,
            bits,
            Some(budget),
            target,
            &mut Default::default(),
        )?;
        if checked.work > budget {
            return Err(evaluation(
                "typed verification exceeded the enumeration budget",
            ));
        }
        self.report.verification_work += checked.work;
        match (checked.outcome, checked.instance, target) {
            (Outcome::Cutoff, None, _) => {
                self.cutoff(if materialization_limited {
                    OwnedEnumerationCutoff::Artifact
                } else {
                    OwnedEnumerationCutoff::Work
                });
                Ok(None)
            }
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
            Err(error) if error.kind == DiagnosticKind::Cutoff => {
                self.cutoff(OwnedEnumerationCutoff::Artifact);
                return Ok(false);
            }
            Err(error) => return Err(error),
        };
        if artifact.len() > INSTANCE_BYTE_LIMIT - self.artifact_bytes {
            self.cutoff(OwnedEnumerationCutoff::PageBytes);
            return Ok(false);
        }
        self.artifact_bytes += artifact.len();
        self.report.artifacts.push(artifact);
        Ok(true)
    }

    fn run(
        &mut self,
        limit: usize,
        after: Option<&OwnedEnumerationCursor>,
        prefix_work: &mut Option<u64>,
    ) -> Result<EnumerationStatus, Diagnostic> {
        let mut clauses = self.formula.clauses.clone();
        clauses.push(vec![self.formula.target]);
        let resume = after.map_or(0, |cursor| cursor.position);
        let mut position = 0;
        loop {
            match self.solve(&clauses)? {
                BooleanVerdict::Unknown => return Ok(EnumerationStatus::Cutoff),
                BooleanVerdict::Unsat if position < resume => {
                    return Err(cursor::invalid(
                        "owned enumeration cursor is past exhaustion",
                    ));
                }
                BooleanVerdict::Unsat if position == 0 => return self.facts_only(),
                BooleanVerdict::Unsat => return Ok(EnumerationStatus::Exhausted),
                BooleanVerdict::Unsupported => unreachable!("solve rejects unsupported queries"),
                BooleanVerdict::Sat(bits) => {
                    let Some(instance) = self.verify(&bits, true)? else {
                        return Ok(EnumerationStatus::Cutoff);
                    };
                    if position < resume {
                        if position + 1 == resume {
                            let anchor = encode_configuration(
                                self.document.source_sha256(),
                                self.model,
                                self.scenario,
                                instance,
                            )?;
                            if after.is_none_or(|cursor| {
                                cursor.anchor_sha256 != artifact_digest(&anchor)
                            }) {
                                return Err(cursor::invalid(
                                    "owned enumeration cursor anchor does not match",
                                ));
                            }
                        }
                    } else {
                        if position == POSITION_LIMIT {
                            return Ok(self.cutoff(OwnedEnumerationCutoff::Position));
                        }
                        if self.report.artifacts.len() == limit {
                            return Ok(EnumerationStatus::More);
                        }
                        if !self.store(instance)? {
                            return Ok(EnumerationStatus::Cutoff);
                        }
                    }
                    position += 1;
                    let Some(block) = self.formula.block_labeled_assignment(&bits) else {
                        return Ok(self.cutoff(OwnedEnumerationCutoff::Blocking));
                    };
                    if clauses.len() == CLAUSE_LIMIT
                        || self.formula.literal_occurrences
                            + 1
                            + self.report.blocking_literals
                            + block.len()
                            > LITERAL_LIMIT
                    {
                        return Ok(self.cutoff(OwnedEnumerationCutoff::Blocking));
                    }
                    self.report.blocking_literals += block.len();
                    clauses.push(block);
                    if position == resume {
                        *prefix_work = Some(self.work_limit - self.remaining());
                    }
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
/// Each artifact is replayed with the ordinary typed evaluator. Definitive
/// exhaustion requires independently checked contradictions.
pub fn enumerate_owned_study(
    document: &Document,
    scenario: &str,
    property: &str,
    limit: NonZeroUsize,
    work_limit: u64,
) -> Result<OwnedEnumerationStudy, Diagnostic> {
    let (formula, model) = prepare_query(document, scenario, property, limit)?;
    enumerate_formula(
        &formula,
        document,
        &model,
        scenario,
        limit.get(),
        work_limit,
    )
}

/// Reconstruct a bounded prefix, then emit the next distinct labeled configurations.
/// Earlier solutions are rechecked and charged to this page's total allowance.
pub fn enumerate_owned_page(
    document: &Document,
    scenario: &str,
    property: &str,
    after: Option<&OwnedEnumerationCursor>,
    limit: NonZeroUsize,
    work_limit: u64,
) -> Result<OwnedEnumerationPage, Diagnostic> {
    let (formula, model) = prepare_query(document, scenario, property, limit)?;
    if let Some(cursor) = after {
        cursor.validate(&formula)?;
    }
    let (report, prefix_work) = run_formula(
        &formula,
        document,
        &model,
        scenario,
        limit.get(),
        work_limit,
        after,
    )?;
    let resumable = report.status == EnumerationStatus::More
        || matches!(
            report.cutoff,
            Some(
                OwnedEnumerationCutoff::Work
                    | OwnedEnumerationCutoff::ProofChecking
                    | OwnedEnumerationCutoff::PageBytes
            )
        );
    let next_cursor = if resumable {
        report.artifacts.last().map_or_else(
            || after.cloned(),
            |artifact| {
                Some(OwnedEnumerationCursor::new(
                    &formula,
                    after.map_or(0, |cursor| cursor.position) + report.artifacts.len(),
                    artifact,
                ))
            },
        )
    } else {
        None
    };
    Ok(OwnedEnumerationPage {
        report,
        prefix_work,
        next_cursor,
    })
}

fn prepare_query(
    document: &Document,
    scenario: &str,
    property: &str,
    limit: NonZeroUsize,
) -> Result<(StructuralFormula, String), Diagnostic> {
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
    Ok((formula, selection.model_name))
}

fn enumerate_formula(
    formula: &StructuralFormula,
    document: &Document,
    model: &str,
    scenario: &str,
    limit: usize,
    work_limit: u64,
) -> Result<OwnedEnumerationStudy, Diagnostic> {
    run_formula(formula, document, model, scenario, limit, work_limit, None)
        .map(|(report, _)| report)
}

fn run_formula(
    formula: &StructuralFormula,
    document: &Document,
    model: &str,
    scenario: &str,
    limit: usize,
    work_limit: u64,
    after: Option<&OwnedEnumerationCursor>,
) -> Result<(OwnedEnumerationStudy, u64), Diagnostic> {
    let mut study = Study {
        formula,
        document,
        model,
        scenario,
        work_limit,
        report: OwnedEnumerationStudy {
            status: EnumerationStatus::Cutoff,
            cutoff: None,
            artifacts: Vec::new(),
            search_work: 0,
            verification_work: 0,
            proof_work: 0,
            solves: 0,
            blocking_literals: 0,
        },
        artifact_bytes: 0,
    };
    let mut prefix_work = after.is_none().then_some(0);
    study.report.status = study.run(limit, after, &mut prefix_work)?;
    let prefix_work = prefix_work.unwrap_or_else(|| study.work_limit - study.remaining());
    Ok((study.report, prefix_work))
}

#[cfg(test)]
mod tests;
