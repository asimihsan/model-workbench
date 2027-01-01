//! Ordered scenario comparisons use the native fairness/v1 payload.
use crate::{CheckOptions, Diagnostic, Document, FairnessBudget, Outcome};
use model_workbench_protocol::{
    WorkUnits,
    check::v2::{DiagnosticReport, Engine, Span},
    fairness::v1::{self as wire, Completion, ReplayEvidence, TracePublication},
    quality::v3::{ResponseCoverage, TriggerCoverage},
    wire::fairness::Comparison,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::borrow::Cow;

/// Retain the observed prefix and the separate exhaustiveness flag.
pub fn trigger_coverage(coverage: &crate::TriggerCoverage) -> TriggerCoverage {
    match coverage {
        crate::TriggerCoverage::NotApplicable => TriggerCoverage::NotApplicable {},
        crate::TriggerCoverage::NotStarted => TriggerCoverage::NotStarted {},
        crate::TriggerCoverage::Observed {
            admissible_instances,
            initialized_instances,
            scans,
        } => TriggerCoverage::Observed {
            exhaustive: scans.exhaustive,
            admissible_instances: WorkUnits(*admissible_instances),
            initialized_instances: WorkUnits(*initialized_instances),
            responses: scans
                .responses
                .iter()
                .map(|response| ResponseCoverage {
                    no_trigger: WorkUnits(response.no_trigger),
                    immediate: WorkUnits(response.immediate),
                    pending: WorkUnits(response.pending),
                    pending_seeds: WorkUnits(response.pending_seeds),
                })
                .collect(),
        },
    }
}

fn scenario(ordinal: usize, name: &str) -> wire::Scenario<'_> {
    wire::Scenario {
        ordinal,
        scenario: name.into(),
    }
}

pub(super) fn diagnostic(error: &Diagnostic) -> DiagnosticReport<'static> {
    DiagnosticReport {
        kind: error.kind,
        message: error.message.clone().into(),
        span: error.span.as_ref().map(|span| Span {
            start: WorkUnits(span.start as u64),
            end: WorkUnits(span.end as u64),
        }),
    }
}

fn setting<'a>(
    label: crate::FairnessMinimality,
    coordinates: &'a [u8],
    names: &'a [String],
) -> wire::Setting<'a> {
    use crate::FairnessMinimality as M;
    use wire::Minimality as W;
    let (minimality, predecessor) = match label {
        M::Minimal => (W::MinimalAmongListed, None),
        M::Dominated { predecessor } => (W::Dominated, Some(predecessor)),
        M::UnresolvedPredecessor { predecessor } => (W::UnresolvedPredecessor, Some(predecessor)),
        M::Violates => (W::Violates, None),
        M::Unresolved => (W::Unresolved, None),
    };
    wire::Setting {
        coordinates: Cow::Borrowed(coordinates),
        minimality,
        predecessor: predecessor.map(|i| scenario(i, &names[i])),
    }
}

/// Canonical encoding of a completed typed comparison. Keep it owned when
/// the row projection borrows observations from the analysis.
#[derive(serde::Serialize)]
#[serde(transparent)]
pub(super) struct ComparisonResult(Value);

pub(super) fn execute(
    document: &Document,
    names: &[String],
    coordinates: Option<&[Vec<u8>]>,
    property: &str,
    artifact: Option<&str>,
    options: CheckOptions,
    reuse_graph: bool,
) -> Result<ComparisonResult, Diagnostic> {
    let limit = options.work_limit.unwrap_or(crate::DEFAULT_WORK_LIMIT);
    let pin = artifact
        .map(|text| crate::decode_instance(document, text.as_bytes()))
        .transpose()?;
    let (comparison, settings) = if let Some(points) = coordinates {
        if points.len() != names.len() {
            return Err(super::bad("supply one coordinate vector per scenario"));
        }
        let settings: Vec<_> = names
            .iter()
            .zip(points)
            .map(|(name, point)| crate::FairnessSetting {
                scenario: name,
                coordinates: point,
            })
            .collect();
        let report = if reuse_graph {
            crate::compare_fairness_minimality_reusing_graph(
                document,
                property,
                &settings,
                pin.as_ref(),
                &options,
            )?
            .0
        } else {
            crate::compare_fairness_minimality(
                document,
                property,
                &settings,
                pin.as_ref(),
                &options,
            )?
        };
        (report.comparison, Some(report.minimality))
    } else {
        let scenarios: Vec<_> = names.iter().map(String::as_str).collect();
        let result = if reuse_graph {
            crate::compare_fairness_reusing_graph(
                document,
                property,
                &scenarios,
                pin.as_ref(),
                &options,
            )?
            .0
        } else {
            crate::compare_fairness(document, property, &scenarios, pin.as_ref(), &options)?
        };
        (result, None)
    };
    let mut budget = FairnessBudget::new(limit);
    budget.charge_checks(comparison.work)?;
    let mut sufficient = None;
    let mut completion = Completion::Complete;
    // A large scope can recur in every selection. Bound the cumulative
    // payload before retaining another row, independently of final framing.
    let mut space = RowSpace(super::WIRE_BYTE_LIMIT);
    let mut rows = Vec::with_capacity(names.len());
    for (ordinal, name) in names.iter().enumerate() {
        let check = comparison.probes.get(ordinal).map(|p| &p.check);
        let mut row = wire::Row {
            identity: scenario(ordinal, name),
            status: wire::RowStatus::Unstarted,
            work: check.map(|c| WorkUnits(c.work)),
            trigger_coverage: check.map(|c| trigger_coverage(&c.trigger_coverage)),
            result: None,
            diagnostic: None,
            setting: settings
                .as_ref()
                .zip(coordinates)
                .map(|(labels, points)| setting(labels[ordinal], &points[ordinal], names)),
            evidence: None,
        };
        match check.map(|c| &c.result) {
            None => completion = Completion::Partial,
            Some(Err(error)) => {
                completion = Completion::Partial;
                row.status = wire::RowStatus::Diagnostic;
                row.diagnostic = Some(diagnostic(error));
            }
            Some(Ok(report)) => {
                row.status = wire::RowStatus::Checked;
                row.result = Some(super::legacy_result(report, None));
                match report.outcome {
                    Outcome::Holds => {
                        sufficient.get_or_insert_with(|| scenario(ordinal, name));
                    }
                    Outcome::Cutoff => completion = Completion::Partial,
                    Outcome::Violation => {
                        row.evidence = Some(match budget.recheck(document, report) {
                            Ok(Some(trace)) => ReplayEvidence::Verified {
                                verified_work: WorkUnits(trace.work),
                                trace: TracePublication::NotRequested {},
                            },
                            Ok(None) => ReplayEvidence::Unstarted { verified_work: () },
                            Err(error) => ReplayEvidence::Diagnostic {
                                verified_work: (),
                                diagnostic: diagnostic(&error),
                            },
                        });
                    }
                    _ => return Err(super::bad("unexpected non-temporal fairness outcome")),
                }
            }
        }
        space.charge(&row)?;
        rows.push(row);
    }
    let report = wire::Report {
        header: wire::Header {
            schema: wire::Schema::FairnessV1,
            engine: Engine {
                version: env!("CARGO_PKG_VERSION").into(),
                revision: option_env!("MODEL_WORKBENCH_REVISION").map(Into::into),
            },
            source_sha256: Some(document.source_sha256().into()),
            request: wire::Request {
                property: property.into(),
                mode: if settings.is_some() {
                    wire::Mode::Settings
                } else {
                    wire::Mode::Scenarios
                },
                order: settings.as_ref().map(|_| wire::Order::CallerCoordinates),
                universe: settings.as_ref().map(|_| wire::Universe::Listed),
                scenarios: names
                    .iter()
                    .enumerate()
                    .map(|(i, name)| wire::RequestedScenario {
                        identity: scenario(i, name),
                        coordinates: coordinates.map(|points| Cow::Borrowed(points[i].as_slice())),
                    })
                    .collect(),
                instance_requested: pin.is_some(),
                instance: pin.as_ref().map(Cow::Borrowed),
                trace_requested: false,
                reuse_graph,
                work_limit: WorkUnits(limit),
            },
            diagnostic: None,
        },
        rows,
        summary: Some(wire::Summary {
            sufficient,
            comparison: completion,
            evidence: if budget.replay_incomplete() {
                Completion::Partial
            } else {
                Completion::Complete
            },
            check_work: WorkUnits(comparison.work),
            verified_replay_work: WorkUnits(budget.verified_work()),
        }),
    };
    let pin_sha256 = artifact.map(|text| crate::lower_hex(&Sha256::digest(text.as_bytes())));
    super::response::canonical_report(Comparison::Scenarios {
        pin_sha256,
        comparison: report,
    })
    .map(ComparisonResult)
}

struct RowSpace(usize);

impl RowSpace {
    fn charge(&mut self, row: &impl serde::Serialize) -> Result<(), Diagnostic> {
        serde_json::to_writer(self, row).map_err(|_| {
            Diagnostic::new(
                crate::DiagnosticKind::Cutoff,
                "fairness rows exceed the wire response limit",
            )
        })
    }
}

impl std::io::Write for RowSpace {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(std::io::ErrorKind::FileTooLarge)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_rows_share_a_utf8_byte_limit() {
        let row = serde_json::json!({"scenario":"à\n","ordinal":1});
        let size = serde_json::to_vec(&row).unwrap().len();
        for available in [2 * size - 1, 2 * size, 2 * size + 1] {
            let mut space = RowSpace(available);
            space.charge(&row).unwrap();
            let second = space.charge(&row);
            if available < 2 * size {
                assert_eq!(second.unwrap_err().kind, crate::DiagnosticKind::Cutoff);
            } else {
                second.unwrap();
                assert_eq!(space.0, available - 2 * size);
            }
        }
    }
}
