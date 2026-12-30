//! Common entry point for declared checks with solver selection.

use serde::Serialize;

use crate::{
    CheckOptions, CheckReport, DEFAULT_WORK_LIMIT, Diagnostic, Document, Expectation, Instance,
    Outcome, SelectionInfo,
};

mod automatic;

#[derive(Clone, Copy)]
enum EvidencePolicy {
    Legacy,
    Verified { retain_proof: bool },
}

/// Select an engine independently of its configuration generation policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SolverMode {
    Auto,
    Exhaustive,
    Owned,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SolverEngine {
    Exhaustive,
    Owned,
}

/// Why Workbench chose the engine for this request.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SolverSelectionReason {
    Default,
    Explicit,
    ExistingCheckOptions,
    PinnedConfiguration,
    BehavioralQuery,
    TemporalQuery,
    SolverUnavailable,
    SmallSearchSpace,
    UnsupportedExpression,
    CompilationBounds,
    SupportedStructuralQuery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct SolverSelection {
    pub requested: Option<SolverMode>,
    pub selected: SolverEngine,
    pub reason: SolverSelectionReason,
}

/// Evidence comes from the engine that actually ran.
/// Owned checks do not report enumerator state or candidate counts.
#[derive(Debug)]
#[non_exhaustive]
pub enum SolverEvidence {
    Exhaustive(Box<CheckReport>),
    ExhaustiveNoInstance(Box<ExhaustiveNoInstance>),
    #[cfg(feature = "owned-structural-solver")]
    Owned(Box<OwnedCheckReport>),
    #[cfg(feature = "owned-structural-solver")]
    VerifiedOwned(Box<VerifiedOwnedReport>),
}

/// A completed exhaustive check found no admissible instance. The legacy
/// exhaustive diagnostic does not carry search statistics.
#[derive(Debug)]
pub struct ExhaustiveNoInstance {
    pub selection: SelectionInfo,
    pub expectation: Option<Expectation>,
}

#[cfg(feature = "owned-structural-solver")]
#[derive(Debug)]
pub struct OwnedCheckReport {
    pub selection: SelectionInfo,
    pub expectation: Option<Expectation>,
    /// The explicit owned solver's verdict. Unsatisfiability is reported by
    /// the solver without independent proof checking on this path.
    pub answer: crate::satisfiability::OwnedStructuralAnswer,
    pub evidence: crate::satisfiability::OwnedCheckEvidence,
}

#[cfg(feature = "owned-structural-solver")]
#[derive(Debug)]
pub struct VerifiedOwnedReport {
    pub selection: SelectionInfo,
    pub expectation: Option<Expectation>,
    pub evidence: crate::satisfiability::VerifiedStructuralCheck,
}

/// An engine-independent result. The report's evidence identifies what
/// established the verdict and whether it used checked proof evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum SolverVerdict {
    Query(Outcome),
    NoAdmissibleConfiguration,
    Unsupported,
}

#[derive(Debug)]
pub struct SolverCheckReport {
    pub source_sha256: String,
    pub solver: SolverSelection,
    pub work_limit: u64,
    pub evidence: SolverEvidence,
}

impl SolverCheckReport {
    pub fn selection(&self) -> &SelectionInfo {
        match &self.evidence {
            SolverEvidence::Exhaustive(report) => &report.selection,
            SolverEvidence::ExhaustiveNoInstance(report) => &report.selection,
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::Owned(report) => &report.selection,
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::VerifiedOwned(report) => &report.selection,
        }
    }

    pub fn expectation(&self) -> Option<Expectation> {
        match &self.evidence {
            SolverEvidence::Exhaustive(report) => report.expectation,
            SolverEvidence::ExhaustiveNoInstance(report) => report.expectation,
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::Owned(report) => report.expectation,
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::VerifiedOwned(report) => report.expectation,
        }
    }

    pub fn instance(&self) -> Option<&Instance> {
        match &self.evidence {
            SolverEvidence::Exhaustive(report) => report.instance.as_ref(),
            SolverEvidence::ExhaustiveNoInstance(_) => None,
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::Owned(report) => report.evidence.instance.as_ref(),
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::VerifiedOwned(report) => report.evidence.instance.as_ref(),
        }
    }

    pub fn verdict(&self) -> SolverVerdict {
        match &self.evidence {
            SolverEvidence::Exhaustive(report) => SolverVerdict::Query(report.outcome),
            SolverEvidence::ExhaustiveNoInstance(_) => SolverVerdict::NoAdmissibleConfiguration,
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::Owned(report) => owned_verdict(&report.answer),
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::VerifiedOwned(report) => owned_verdict(&report.evidence.answer),
        }
    }
}

#[cfg(feature = "owned-structural-solver")]
fn owned_verdict(answer: &crate::satisfiability::OwnedStructuralAnswer) -> SolverVerdict {
    use crate::satisfiability::OwnedStructuralAnswer as Answer;

    SolverVerdict::Query(match answer {
        Answer::Match { .. } => Outcome::InstanceFound,
        Answer::NoMatch => Outcome::InstanceNotFound,
        Answer::Holds => Outcome::Holds,
        Answer::Violation { .. } => Outcome::Violation,
        Answer::Cutoff | Answer::LearnedStorageCutoff => Outcome::Cutoff,
        Answer::NoAdmissibleConfiguration => return SolverVerdict::NoAdmissibleConfiguration,
        Answer::Unsupported => return SolverVerdict::Unsupported,
    })
}

/// Check a declared query using the requested engine.
/// Omitting the request selects the existing exhaustive checker. Explicit
/// owned checks reject options they cannot honor. Opt-in automatic
/// checks select the engine before search and verify owned contradictions.
pub fn check_with_solver(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
    requested: Option<SolverMode>,
) -> Result<SolverCheckReport, Diagnostic> {
    check_solver(
        document,
        scenario,
        property,
        options,
        requested,
        EvidencePolicy::Legacy,
    )
}

/// Check a declared query with checked contradictions for both explicit owned
/// and automatic SAT selection. Omitting the mode uses automatic selection.
/// A completed exhaustive check with no admissible instance returns typed evidence.
pub fn check_with_verified_solver(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
    requested: Option<SolverMode>,
) -> Result<SolverCheckReport, Diagnostic> {
    check_solver(
        document,
        scenario,
        property,
        options,
        requested,
        EvidencePolicy::Verified {
            retain_proof: false,
        },
    )
}

/// Check a compatible group of fixed labeled safety queries on one traversal.
/// Return `None` when the caller should use ordinary independent checks.
#[cfg(feature = "shared-safety-study")]
pub fn try_shared_verified_safety(
    document: &Document,
    queries: &[&crate::QueryDescription],
    options: &CheckOptions,
    requested: Option<SolverMode>,
) -> Option<Vec<Result<SolverCheckReport, Diagnostic>>> {
    measure_shared_verified_safety(
        document,
        queries,
        options,
        requested,
        &mut Default::default(),
    )
}

#[cfg(feature = "shared-safety-study")]
pub(crate) fn measure_shared_verified_safety(
    document: &Document,
    queries: &[&crate::QueryDescription],
    options: &CheckOptions,
    requested: Option<SolverMode>,
    stats: &mut crate::SharingStats,
) -> Option<Vec<Result<SolverCheckReport, Diagnostic>>> {
    if requested == Some(SolverMode::Owned) {
        return None;
    }
    let reason = if requested == Some(SolverMode::Exhaustive) {
        SolverSelectionReason::Explicit
    } else {
        #[cfg(feature = "owned-structural-solver")]
        {
            if owned_options(options) {
                SolverSelectionReason::BehavioralQuery
            } else {
                SolverSelectionReason::ExistingCheckOptions
            }
        }
        #[cfg(not(feature = "owned-structural-solver"))]
        {
            SolverSelectionReason::SolverUnavailable
        }
    };
    let rows = crate::queries::shared_declared_safety(document, queries, options, stats)?;
    Some(
        rows.into_iter()
            .map(|row| {
                row.map(|evidence| SolverCheckReport {
                    source_sha256: document.source_sha256().to_owned(),
                    solver: SolverSelection {
                        requested,
                        selected: SolverEngine::Exhaustive,
                        reason,
                    },
                    work_limit: options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
                    evidence,
                })
            })
            .collect(),
    )
}

/// Check one supplied configuration through the original typed evaluator.
/// The selected solver cannot replace the supplied configuration.
pub fn check_pinned_with_solver(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: &Instance,
    options: &CheckOptions,
    requested: Option<SolverMode>,
) -> Result<SolverCheckReport, Diagnostic> {
    if requested == Some(SolverMode::Owned) {
        return Err(Diagnostic::new(
            crate::DiagnosticKind::Unsupported,
            "the owned solver cannot check a pinned configuration",
        ));
    }
    let report =
        crate::check_instance_with_options(document, scenario, property, instance, options)?;
    Ok(SolverCheckReport {
        source_sha256: report.source_sha256.clone(),
        solver: SolverSelection {
            requested,
            selected: SolverEngine::Exhaustive,
            reason: SolverSelectionReason::PinnedConfiguration,
        },
        work_limit: options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        evidence: SolverEvidence::Exhaustive(Box::new(report)),
    })
}

/// Check a declared query and retain the checked transcript when the owned
/// solver establishes a contradiction. Omitting the mode uses automatic
/// selection. Exhaustive and positive results do not produce a proof artifact.
pub fn check_with_retained_proof(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
    requested: Option<SolverMode>,
) -> Result<SolverCheckReport, Diagnostic> {
    check_solver(
        document,
        scenario,
        property,
        options,
        requested,
        EvidencePolicy::Verified { retain_proof: true },
    )
}

fn check_solver(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
    requested: Option<SolverMode>,
    policy: EvidencePolicy,
) -> Result<SolverCheckReport, Diagnostic> {
    let work_limit = options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let explicit = if requested.is_some() {
        SolverSelectionReason::Explicit
    } else {
        SolverSelectionReason::Default
    };
    let verified = matches!(policy, EvidencePolicy::Verified { .. });
    let mode = requested.unwrap_or(if verified {
        SolverMode::Auto
    } else {
        SolverMode::Exhaustive
    });
    let (selected, reason, evidence) = match mode {
        SolverMode::Exhaustive if verified => {
            automatic::exhaustive_declared(document, scenario, property, options, explicit)?
        }
        SolverMode::Exhaustive => (
            SolverEngine::Exhaustive,
            explicit,
            SolverEvidence::Exhaustive(Box::new(crate::check_with_options(
                document, scenario, property, options,
            )?)),
        ),
        SolverMode::Owned => (
            SolverEngine::Owned,
            SolverSelectionReason::Explicit,
            check_owned(document, scenario, property, options, work_limit, policy)?,
        ),
        SolverMode::Auto => {
            let retain_proof = matches!(policy, EvidencePolicy::Verified { retain_proof: true });
            automatic::check(
                document,
                scenario,
                property,
                options,
                work_limit,
                retain_proof,
            )?
        }
    };
    Ok(SolverCheckReport {
        source_sha256: document.source_sha256().to_owned(),
        solver: SolverSelection {
            requested,
            selected,
            reason,
        },
        work_limit,
        evidence,
    })
}

#[cfg(feature = "owned-structural-solver")]
fn check_owned(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
    work_limit: u64,
    policy: EvidencePolicy,
) -> Result<SolverEvidence, Diagnostic> {
    use crate::{DiagnosticKind, elaborate::elaborate_with_storage, report};

    if !owned_options(options) {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "the owned solver accepts a work limit and default checking options",
        ));
    }
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, options.storage)?;
    if let EvidencePolicy::Verified { retain_proof } = policy {
        let formula =
            crate::satisfiability::compile_selected(document, scenario, property, &selected)?;
        return verified_owned_result(
            document,
            &selected,
            scenario,
            property,
            formula,
            work_limit,
            retain_proof,
        );
    }
    let (answer, evidence) = crate::satisfiability::check_owned_selected(
        document, scenario, property, &selected, work_limit,
    )?;
    if answer == crate::satisfiability::OwnedStructuralAnswer::Unsupported {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "owned solver does not support this structural query",
        ));
    }
    Ok(SolverEvidence::Owned(Box::new(OwnedCheckReport {
        selection: report::selection(&selected, scenario, property),
        expectation: selected.expectation,
        answer,
        evidence,
    })))
}

#[cfg(feature = "owned-structural-solver")]
fn verified_owned_result(
    document: &Document,
    selected: &crate::elaborate::Selection,
    scenario: &str,
    property: &str,
    formula: crate::satisfiability::StructuralFormula,
    work_limit: u64,
    retain_proof: bool,
) -> Result<SolverEvidence, Diagnostic> {
    use crate::{
        DiagnosticKind, report,
        satisfiability::{OwnedStructuralAnswer, check_verified_formula},
    };

    let evidence = check_verified_formula(document, formula, work_limit, retain_proof)?;
    if evidence.answer == OwnedStructuralAnswer::Unsupported {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "the selected owned solver could not execute the compiled formula",
        ));
    }
    Ok(SolverEvidence::VerifiedOwned(Box::new(
        VerifiedOwnedReport {
            selection: report::selection(selected, scenario, property),
            expectation: selected.expectation,
            evidence,
        },
    )))
}

#[cfg(feature = "owned-structural-solver")]
fn owned_options(options: &CheckOptions) -> bool {
    *options
        == (CheckOptions {
            work_limit: options.work_limit,
            ..CheckOptions::default()
        })
}

#[cfg(not(feature = "owned-structural-solver"))]
fn check_owned(
    _document: &Document,
    _scenario: &str,
    _property: &str,
    _options: &CheckOptions,
    _work_limit: u64,
    _policy: EvidencePolicy,
) -> Result<SolverEvidence, Diagnostic> {
    Err(Diagnostic::new(
        crate::DiagnosticKind::Unsupported,
        "this Workbench build does not include the owned solver",
    ))
}
