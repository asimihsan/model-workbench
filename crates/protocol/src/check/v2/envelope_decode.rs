//! Consistency checks for the complete versioned CLI reports.

use serde::de::Error as _;
use serde_json::{Error, Value};

use super::{
    ArtifactPublication, Basis, BatchSchema, Check, CheckResultV2, DiagnosticKind,
    DiagnosticReport, Envelope, Evidence, Judgement, ProofPublication, QueryKind, QueryOrigin,
    Report, RequestedOptions, SolverMode, SolverSelectionReason, Totals, Verdict,
    decode::{instance_shape, result_shape, valid_digest},
};
use crate::{WorkUnits, strict_json::Strict};

impl Report<'static> {
    /// Read a complete v2 single-check report up to 16 MiB.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let value = read(bytes, 16 * 1024 * 1024)?;
        require(
            value.is_object()
                && value["engine"].is_object()
                && value["request"].is_object()
                && value["request"].get("pinned").is_none_or(|pin| {
                    pin.is_object() && pin.get("instance").is_some_and(instance_shape)
                })
                && value["request"]
                    .get("query_origin")
                    .is_none_or(|origin| origin.is_null() || origin.is_object())
                && check_shape(&value)
                && ["trace", "configuration", "proof"]
                    .into_iter()
                    .all(|field| value.get(field).is_none_or(receipt_shape)),
            "invalid check report shape",
        )?;
        let report: Self = serde_json::from_value(value)?;
        report.validate()?;
        Ok(report)
    }
}

impl Report<'_> {
    fn validate(&self) -> Result<(), Error> {
        valid_source(self.source_sha256.as_deref())?;
        let result = validate_check(
            &self.check,
            self.source_sha256.as_deref(),
            &self.request.options,
            &self.request.scenario,
            &self.request.property,
        )?;
        match self.request.query_origin.as_ref() {
            Some(QueryOrigin::Declared {}) => require(
                self.source_sha256.is_some(),
                "a declared query requires a source identity",
            )?,
            Some(QueryOrigin::Synthesized {
                original_source_sha256,
            }) => require(
                valid_digest(original_source_sha256)
                    && self
                        .source_sha256
                        .as_deref()
                        .is_some_and(|source| source != original_source_sha256)
                    && result.is_none_or(|result| {
                        result.expectation.is_none() && self.request.pinned.is_none()
                    }),
                "inconsistent synthesized query provenance",
            )?,
            Some(QueryOrigin::Unresolved {}) => require(
                result.is_none(),
                "a checked query must have a resolved origin",
            )?,
            None => (),
        }
        if let Some(pin) = &self.request.pinned {
            require(
                self.proof.is_none()
                    && self.request.options.solver != Some(SolverMode::Owned)
                    && result.is_none_or(|result| {
                        pin.instance
                            .as_ref()
                            .is_some_and(|supplied| result.matches_pin(supplied))
                    }),
                "pinned request disagrees with check result",
            )?;
        } else {
            require(
                result.is_none_or(|result| {
                    result.solver.reason != SolverSelectionReason::PinnedConfiguration
                }),
                "check result lacks its pinned request",
            )?;
        }
        validate_artifact(self.trace.as_ref(), has_witness(result))?;
        validate_artifact(
            self.configuration.as_ref(),
            result.is_some_and(|item| item.instance.is_some()),
        )?;
        if let Some(proof) = &self.proof {
            let checked_phase = result.and_then(|result| {
                let Evidence::StructuralSat(report) = &result.evidence else {
                    return None;
                };
                match report.basis {
                    Basis::CheckedContradiction { phase } => Some(phase),
                    _ => None,
                }
            });
            let phase = match proof {
                ProofPublication::Unavailable => {
                    return require(
                        checked_phase.is_none(),
                        "retained proof reported unavailable",
                    );
                }
                ProofPublication::Saved { phase, sha256 } => {
                    require(valid_digest(sha256), "invalid proof digest")?;
                    phase
                }
                ProofPublication::Failed { phase, diagnostic } => {
                    validate_diagnostic(diagnostic)?;
                    phase
                }
            };
            require(
                checked_phase == Some(*phase),
                "proof receipt lacks a checked contradiction in its phase",
            )?;
        }
        Ok(())
    }
}

impl Envelope<'static> {
    /// Read a v2 batch report up to 64 MiB and check row and total consistency.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let value = read(bytes, 64 * 1024 * 1024)?;
        require(
            value.is_object()
                && value["engine"].is_object()
                && value["request"].is_object()
                && value["request"]
                    .get("selection")
                    .is_none_or(selection_shape)
                && value["totals"].is_object()
                && (value["diagnostic"].is_null() || diagnostic_shape(&value["diagnostic"]))
                && value["rows"].as_array().is_some_and(|rows| {
                    rows.iter().all(|row| {
                        row["query"].is_object()
                            && check_shape(row)
                            && row.get("trace").is_none_or(receipt_shape)
                    })
                }),
            "invalid batch report shape",
        )?;
        let report: Self = serde_json::from_value(value)?;
        report.validate()?;
        Ok(report)
    }
}

fn selection_shape(selection: &Value) -> bool {
    selection.is_null()
        || (selection.is_object()
            && selection["filters"].is_object()
            && selection["declared"]
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_object)))
}

impl Envelope<'_> {
    fn validate(&self) -> Result<(), Error> {
        let header = &self.header;
        valid_source(header.source_sha256.as_deref())?;
        let Some(model) = &header.model else {
            if let Some(diagnostic) = &header.diagnostic {
                validate_diagnostic(diagnostic)?;
            }
            return require(
                header.diagnostic.is_some()
                    && header.request.selection.is_none()
                    && self.rows.is_empty()
                    && self.totals == zero_totals(None),
                "unstarted batch contains checks or has no diagnostic",
            );
        };
        require(
            header.diagnostic.is_none() && header.source_sha256.is_some(),
            "started batch has no source identity or has a preparation diagnostic",
        )?;
        match (&header.schema, &header.request.selection) {
            (BatchSchema::CheckAllV2, None) => {}
            (BatchSchema::CheckSelectionV1, Some(selection)) if !selection.filters.is_empty() => {
                let selected = selection
                    .filters
                    .select(&selection.declared)
                    .map_err(Error::custom)?;
                require(
                    selected.missing_combinations == selection.missing_combinations
                        && selected.indices.len() == self.rows.len()
                        && selected
                            .indices
                            .iter()
                            .zip(&self.rows)
                            .all(|(&index, row)| selection.declared[index] == row.query),
                    "batch rows disagree with the source-ordered query selection",
                )?;
            }
            _ => {
                return Err(Error::custom(
                    "batch schema disagrees with its query selection",
                ));
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut expected = zero_totals(Some(WorkUnits(self.rows.len() as u64)));
        for row in &self.rows {
            require(
                seen.insert((row.query.scenario.as_ref(), row.query.property.as_ref())),
                "batch repeats a declared query",
            )?;
            let result = validate_check(
                &row.check,
                header.source_sha256.as_deref(),
                &header.request.options,
                &row.query.scenario,
                &row.query.property,
            )?;
            require(
                result.is_none_or(|item| {
                    item.selection.model == *model
                        && item.expectation == row.query.expectation
                        && query_matches(row.query.kind, item)
                        && item.solver.reason != SolverSelectionReason::PinnedConfiguration
                }),
                "batch result disagrees with its declared query",
            )?;
            require(
                header.request.save_traces == row.trace.is_some(),
                "batch trace receipt disagrees with its request",
            )?;
            validate_artifact(row.trace.as_ref(), has_witness(result))?;
            tally(&row.check, &mut expected);
        }
        require(
            self.totals == expected,
            "batch totals disagree with its rows",
        )
    }
}

pub(crate) fn query_matches(kind: QueryKind, result: &CheckResultV2<'_>) -> bool {
    use QueryKind::{
        Invariant, Reachable, Structural, StructuralInvariant, Temporal, TransitionInvariant,
    };
    use Verdict::{
        Cutoff, Found, Holds, InstanceFound, InstanceNotFound, NoAdmissibleConfiguration,
        Unreachable, Unsupported, Violation,
    };

    if matches!(result.evidence, Evidence::StructuralSat(_))
        && !matches!(kind, Structural | StructuralInvariant)
    {
        return false;
    }
    let lasso = matches!(result.evidence, Evidence::Exhaustive { lasso: Some(_), .. });
    if lasso != (kind == Temporal && result.verdict == Violation) {
        return false;
    }
    matches!(
        (kind, result.verdict),
        (_, Cutoff | NoAdmissibleConfiguration | Unsupported)
            | (Structural, InstanceFound | InstanceNotFound)
            | (Reachable, Found | Unreachable)
            | (
                Invariant | StructuralInvariant | Temporal | TransitionInvariant,
                Holds | Violation
            )
    )
}

fn validate_check<'a>(
    check: &'a Check<'_>,
    digest: Option<&str>,
    options: &RequestedOptions<'_>,
    scenario: &str,
    property: &str,
) -> Result<Option<&'a CheckResultV2<'a>>, Error> {
    match check {
        Check::Checked { result } => {
            result.validate()?;
            require(
                digest == Some(result.source_sha256.as_ref())
                    && options.solver == result.solver.requested
                    && options.work_limit.0 == result.work_limit.0
                    && !matches!(
                        &result.evidence,
                        Evidence::Exhaustive { execution, .. }
                            if execution.initialization_fallback.is_some()
                                && execution.mode != options.execution
                    )
                    && result.selection.scenario == scenario
                    && result.selection.property == property,
                "check result disagrees with request or source identity",
            )?;
            Ok(Some(result))
        }
        Check::Error { diagnostic } => {
            validate_diagnostic(diagnostic)?;
            Ok(None)
        }
    }
}

fn validate_artifact(
    receipt: Option<&ArtifactPublication<'_>>,
    available: bool,
) -> Result<(), Error> {
    match receipt {
        Some(ArtifactPublication::Saved { sha256 }) => require(
            available && valid_digest(sha256),
            "invalid saved artifact receipt",
        ),
        Some(ArtifactPublication::Failed { diagnostic }) => {
            require(available, "artifact failure lacks corresponding evidence")?;
            validate_diagnostic(diagnostic)
        }
        Some(ArtifactPublication::Unavailable) => require(
            !available,
            "artifact reported unavailable despite corresponding evidence",
        ),
        None => Ok(()),
    }
}

fn has_witness(result: Option<&CheckResultV2<'_>>) -> bool {
    result.is_some_and(|item| {
        matches!(
            &item.evidence,
            Evidence::Exhaustive {
                witness: Some(_),
                ..
            }
        )
    })
}

pub(crate) fn validate_diagnostic(report: &DiagnosticReport<'_>) -> Result<(), Error> {
    require(
        report
            .span
            .as_ref()
            .is_none_or(|span| span.start.0 <= span.end.0),
        "invalid diagnostic span",
    )
}

fn check_shape(value: &Value) -> bool {
    value.is_object()
        && match value["status"].as_str() {
            Some("checked") => value.get("diagnostic").is_none() && result_shape(&value["result"]),
            Some("error") => {
                value.get("result").is_none() && diagnostic_shape(&value["diagnostic"])
            }
            _ => false,
        }
}

fn diagnostic_shape(value: &Value) -> bool {
    value.is_object()
        && value
            .get("span")
            .is_some_and(|span| span.is_null() || span.is_object())
}

fn receipt_shape(value: &Value) -> bool {
    value.is_object()
        && match value["status"].as_str() {
            Some("failed") => diagnostic_shape(&value["diagnostic"]),
            Some("saved" | "unavailable") => value.get("diagnostic").is_none(),
            _ => false,
        }
}

fn valid_source(digest: Option<&str>) -> Result<(), Error> {
    require(
        digest.is_none_or(valid_digest),
        "invalid report source digest",
    )
}

fn read(bytes: &[u8], limit: usize) -> Result<Value, Error> {
    require(bytes.len() <= limit, "check report exceeds its byte limit")?;
    let Strict(value) = serde_json::from_slice(bytes)?;
    Ok(value)
}

fn require(condition: bool, message: &'static str) -> Result<(), Error> {
    if condition {
        Ok(())
    } else {
        Err(Error::custom(message))
    }
}

fn zero_totals(queries: Option<WorkUnits>) -> Totals {
    Totals {
        queries,
        completed: WorkUnits(0),
        passed: WorkUnits(0),
        failed: WorkUnits(0),
        cutoffs: WorkUnits(0),
        diagnostics: WorkUnits(0),
        no_admissible_configuration: WorkUnits(0),
    }
}

fn tally(check: &Check<'_>, totals: &mut Totals) {
    match check {
        Check::Error { diagnostic } => {
            totals.diagnostics.0 += 1;
            totals.cutoffs.0 += u64::from(diagnostic.kind == DiagnosticKind::Cutoff);
        }
        Check::Checked { result } => match result.verdict {
            Verdict::Cutoff => totals.cutoffs.0 += 1,
            verdict => {
                totals.completed.0 += 1;
                match (verdict, result.judgement) {
                    (Verdict::NoAdmissibleConfiguration, _) => {
                        totals.no_admissible_configuration.0 += 1;
                    }
                    (Verdict::Unsupported, _) => {}
                    (_, Some(Judgement::Met))
                    | (Verdict::Holds | Verdict::Found | Verdict::InstanceFound, None) => {
                        totals.passed.0 += 1;
                    }
                    _ => totals.failed.0 += 1,
                }
            }
        },
    }
}
