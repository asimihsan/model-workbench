//! Extract the comparable observations from the v2 report envelopes.

use model_workbench::{Expectation, Witness};
use serde::{Deserialize, Deserializer};

mod pinned;

use super::{
    BatchRequest, BatchRow, Engine, Instance, Query, RecordedDiagnostic, Report, ResultRow,
    RowStatus, Selection, Selector, SingleRequest, StoredOptions, Totals, Verdict,
};

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Solver {
    Auto,
    Exhaustive,
    Owned,
}

#[derive(Deserialize)]
struct SolverChoice {
    requested: Option<Solver>,
    selected: EngineKind,
    reason: Option<pinned::Reason>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum EngineKind {
    Exhaustive,
    Owned,
}

impl SolverChoice {
    fn matches(&self, requested: Option<Solver>, evidence: &Evidence) -> bool {
        self.requested == requested
            && match self.selected {
                EngineKind::Exhaustive => {
                    requested != Some(Solver::Owned)
                        && !matches!(evidence, Evidence::StructuralSat { .. })
                }
                EngineKind::Owned => {
                    requested != Some(Solver::Exhaustive)
                        && matches!(evidence, Evidence::StructuralSat { .. })
                }
            }
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Target,
    Facts,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Evidence {
    Exhaustive {
        witness: Option<Witness>,
        generation: Option<pinned::Generation>,
    },
    ExhaustiveNoInstance,
    StructuralSat {
        basis: Basis,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Basis {
    TypedTargetWitness,
    ReportedContradiction { phase: Phase },
    CheckedContradiction { phase: Phase },
    Incomplete,
    Unsupported,
}

impl Evidence {
    fn supports(&self, verdict: Verdict) -> bool {
        match self {
            Self::Exhaustive { .. } => !matches!(
                verdict,
                Verdict::Unsupported | Verdict::NoAdmissibleConfiguration
            ),
            Self::ExhaustiveNoInstance => verdict == Verdict::NoAdmissibleConfiguration,
            Self::StructuralSat { basis } => match basis {
                Basis::TypedTargetWitness => {
                    matches!(verdict, Verdict::InstanceFound | Verdict::Violation)
                }
                Basis::CheckedContradiction { phase } | Basis::ReportedContradiction { phase } => {
                    match phase {
                        Phase::Target => {
                            matches!(verdict, Verdict::Holds | Verdict::InstanceNotFound)
                        }
                        Phase::Facts => verdict == Verdict::NoAdmissibleConfiguration,
                    }
                }
                Basis::Incomplete => verdict == Verdict::Cutoff,
                Basis::Unsupported => verdict == Verdict::Unsupported,
            },
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum VersionedVerdict {
    Holds,
    Found,
    Violation,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    NoAdmissibleConfiguration,
    Cutoff,
    Unsupported,
}

impl From<VersionedVerdict> for Verdict {
    fn from(outcome: VersionedVerdict) -> Self {
        match outcome {
            VersionedVerdict::Holds => Self::Holds,
            VersionedVerdict::Found => Self::Found,
            VersionedVerdict::Violation => Self::Violation,
            VersionedVerdict::Unreachable => Self::Unreachable,
            VersionedVerdict::InstanceFound => Self::InstanceFound,
            VersionedVerdict::InstanceNotFound => Self::InstanceNotFound,
            VersionedVerdict::NoAdmissibleConfiguration => Self::NoAdmissibleConfiguration,
            VersionedVerdict::Cutoff => Self::Cutoff,
            VersionedVerdict::Unsupported => Self::Unsupported,
        }
    }
}

fn expectation(value: Expectation) -> Verdict {
    match value {
        Expectation::Holds => Verdict::Holds,
        Expectation::Found => Verdict::Found,
        Expectation::Violation => Verdict::Violation,
        Expectation::Unreachable => Verdict::Unreachable,
        Expectation::InstanceFound => Verdict::InstanceFound,
        Expectation::InstanceNotFound => Verdict::InstanceNotFound,
    }
}

#[derive(Deserialize)]
struct ResultV2 {
    source_sha256: String,
    selection: Selection,
    solver: SolverChoice,
    verdict: VersionedVerdict,
    expectation: Option<Expectation>,
    judgement: Option<serde::de::IgnoredAny>,
    instance: Option<Instance>,
    work_limit: String,
    evidence: Evidence,
}

impl ResultV2 {
    fn normalize(
        self,
        source_sha256: Option<&str>,
        options: &StoredOptions,
        pinned_request: bool,
    ) -> Result<ResultRow, &'static str> {
        if source_sha256 != Some(self.source_sha256.as_str())
            || !self.solver.matches(options.solver, &self.evidence)
            || self.work_limit != options.work_limit
        {
            return Err("v2 result identity or solver options disagree with the request");
        }
        if pinned_request != (self.solver.reason == Some(pinned::Reason::PinnedConfiguration))
            || pinned_request
                != matches!(
                    self.evidence,
                    Evidence::Exhaustive {
                        generation: Some(pinned::Generation::Pinned),
                        ..
                    }
                )
        {
            return Err("v2 pinned result markers disagree with the request");
        }
        let verdict = self.verdict.into();
        if !self.evidence.supports(verdict) {
            return Err("v2 evidence disagrees with its verdict");
        }
        Ok(ResultRow {
            selection: self.selection,
            verdict,
            expectation: self.expectation.map(expectation),
            instance: self.instance,
            solver: Some(self.solver.selected),
        })
    }
    fn has_trace(&self) -> bool {
        matches!(
            self.verdict,
            VersionedVerdict::Found | VersionedVerdict::Violation
        ) && matches!(
            self.evidence,
            Evidence::Exhaustive {
                witness: Some(_),
                ..
            }
        )
    }

    fn has_configuration(&self) -> bool {
        self.instance.is_some()
            && !matches!(
                self.verdict,
                VersionedVerdict::NoAdmissibleConfiguration | VersionedVerdict::Unsupported
            )
    }

    fn checked_phase(&self) -> Option<Phase> {
        match self.evidence {
            Evidence::StructuralSat {
                basis: Basis::CheckedContradiction { phase },
            } => Some(phase),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Checked,
    Error,
}

#[derive(Deserialize)]
struct Check {
    status: Status,
    #[serde(default, deserialize_with = "present")]
    result: Option<ResultV2>,
    #[serde(default, deserialize_with = "present")]
    diagnostic: Option<RecordedDiagnostic>,
}

fn present<'de, D, T>(decoder: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(decoder).map(Some)
}

impl Check {
    fn normalize(
        self,
        source_sha256: Option<&str>,
        options: &StoredOptions,
        pinned: bool,
    ) -> Result<(Option<ResultRow>, Option<RecordedDiagnostic>), &'static str> {
        match (self.status, self.result, self.diagnostic) {
            (Status::Checked, Some(result), None) => Ok((
                Some(result.normalize(source_sha256, options, pinned)?),
                None,
            )),
            (Status::Error, None, Some(diagnostic)) => Ok((None, Some(diagnostic))),
            _ => Err("v2 status disagrees with its result or diagnostic"),
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum ProofPublication {
    Saved {
        phase: Phase,
        sha256: String,
    },
    Failed {
        phase: Phase,
        diagnostic: RecordedDiagnostic,
    },
    Unavailable,
}

impl ProofPublication {
    fn diagnostic(
        self,
        checked_phase: Option<Phase>,
    ) -> Result<Option<RecordedDiagnostic>, &'static str> {
        match self {
            Self::Saved { phase, sha256 }
                if Some(phase) == checked_phase && valid_sha256(&sha256) =>
            {
                Ok(None)
            }
            Self::Failed { phase, diagnostic } if Some(phase) == checked_phase => {
                Ok(Some(diagnostic))
            }
            Self::Unavailable => Ok(None),
            _ => Err(
                "v2 proof publication disagrees with the checked proof or has an invalid digest",
            ),
        }
    }
}

fn valid_sha256(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum ArtifactPublication {
    Saved { sha256: String },
    Failed { diagnostic: RecordedDiagnostic },
    Unavailable,
}

impl ArtifactPublication {
    fn diagnostic(
        self,
        has_evidence: bool,
        mismatch: &'static str,
    ) -> Result<Option<RecordedDiagnostic>, &'static str> {
        match self {
            Self::Saved { sha256 } if has_evidence && valid_sha256(&sha256) => Ok(None),
            Self::Failed { diagnostic } if has_evidence => Ok(Some(diagnostic)),
            Self::Unavailable => Ok(None),
            _ => Err(mismatch),
        }
    }
}

#[derive(Deserialize)]
struct SelectionRequest {
    #[serde(flatten)]
    selector: Selector,
    #[serde(flatten)]
    options: StoredOptions,
    #[serde(default, deserialize_with = "present")]
    pinned: Option<Box<pinned::Request>>,
}

#[derive(Deserialize)]
pub(super) struct Single {
    engine: Engine,
    source_sha256: Option<String>,
    request: SelectionRequest,
    #[serde(flatten)]
    check: Check,
    #[serde(default, deserialize_with = "present")]
    proof: Option<ProofPublication>,
    #[serde(default, deserialize_with = "present")]
    trace: Option<ArtifactPublication>,
    #[serde(default, deserialize_with = "present")]
    configuration: Option<Box<ArtifactPublication>>,
}

impl Single {
    pub(super) fn normalize(self) -> Result<Report, &'static str> {
        if let Some(pinned) = &self.request.pinned {
            pinned.validate(
                self.request.options.solver,
                self.proof.is_some(),
                self.check.result.as_ref(),
            )?;
        }
        let proof_error = self
            .proof
            .map(|proof| {
                proof.diagnostic(self.check.result.as_ref().and_then(ResultV2::checked_phase))
            })
            .transpose()?
            .flatten();
        let trace_error = self
            .trace
            .map(|trace| {
                trace.diagnostic(
                    self.check.result.as_ref().is_some_and(ResultV2::has_trace),
                    "v2 trace publication disagrees with the checked witness or has an invalid digest",
                )
            })
            .transpose()?
            .flatten();
        let configuration_error = self
            .configuration
            .map(|configuration| {
                configuration.diagnostic(
                    self.check.result.as_ref().is_some_and(ResultV2::has_configuration),
                    "v2 configuration publication disagrees with the checked instance or has an invalid digest",
                )
            })
            .transpose()?
            .flatten();
        let (result, diagnostic) = self.check.normalize(
            self.source_sha256.as_deref(),
            &self.request.options,
            self.request.pinned.is_some(),
        )?;
        Ok(Report::Single {
            engine: self.engine,
            source_sha256: self.source_sha256,
            request: SingleRequest {
                selector: self.request.selector,
                options: self.request.options,
                instance: self.request.pinned.and_then(|pinned| pinned.instance),
            },
            result,
            diagnostic: diagnostic
                .or(proof_error)
                .or(trace_error)
                .or(configuration_error),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WorkLimitScope {
    PerQuery,
}

#[derive(Deserialize)]
struct BatchOptions {
    #[serde(rename = "work_limit_scope")]
    _scope: WorkLimitScope,
    #[serde(flatten)]
    options: StoredOptions,
}

#[derive(Deserialize)]
struct Row {
    query: model_workbench::QueryDescription,
    #[serde(flatten)]
    check: Check,
}

#[derive(Deserialize)]
pub(super) struct Batch {
    engine: Engine,
    source_sha256: Option<String>,
    request: BatchOptions,
    rows: Vec<Row>,
    diagnostic: Option<RecordedDiagnostic>,
    totals: Totals,
}

impl Batch {
    pub(super) fn normalize(self) -> Result<Report, &'static str> {
        if self.diagnostic.is_some() != self.totals.queries.is_none() {
            return Err("v2 batch setup diagnostic disagrees with its query inventory");
        }
        let rows = self
            .rows
            .into_iter()
            .map(|row| {
                let (result, diagnostic) = row.check.normalize(
                    self.source_sha256.as_deref(),
                    &self.request.options,
                    false,
                )?;
                Ok(BatchRow {
                    query: Query {
                        selector: Selector {
                            scenario: row.query.scenario,
                            property: row.query.property,
                        },
                        kind: row.query.kind,
                        expectation: row.query.expectation.map(expectation),
                    },
                    status: if result.is_some() {
                        RowStatus::Checked
                    } else {
                        RowStatus::CheckError
                    },
                    result,
                    diagnostic,
                })
            })
            .collect::<Result<_, &'static str>>()?;
        Ok(Report::Batch {
            engine: self.engine,
            source_sha256: self.source_sha256,
            request: BatchRequest {
                options: self.request.options,
            },
            rows,
            diagnostic: self.diagnostic,
            totals: self.totals,
        })
    }
}
