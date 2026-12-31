//! Report verified trace identities without retaining every derived source and lasso.
use super::{bad, comparison::diagnostic, contrast::fairness_strength, trigger_coverage};
use crate::{
    DEFAULT_WORK_LIMIT, Diagnostic, Document, FairnessRelaxation, Outcome, RelaxationEvent,
    RelaxationReplay, RelaxationResult, WorkUnits, visit_fairness_relaxations,
};
use model_workbench_protocol::fairness::{relaxation::*, v1::Completion};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn digest(input: impl AsRef<[u8]>) -> String {
    crate::lower_hex(&Sha256::digest(input))
}

fn assessment(result: RelaxationResult<'_>) -> Result<ResultRow, Diagnostic> {
    Ok(match result {
        RelaxationResult::Unstarted => ResultRow::Unstarted {},
        RelaxationResult::Failed(error) => ResultRow::Failed {
            diagnostic: diagnostic(error),
        },
        RelaxationResult::Checked {
            outcome,
            coverage,
            replay,
            source,
        } => {
            let result = match (outcome, replay) {
                (Outcome::Holds, None) => Verdict::Holds {},
                (Outcome::Cutoff, None) => Verdict::Cutoff {},
                (Outcome::Violation, Some(evidence)) => Verdict::Violation {
                    replay: match evidence {
                        RelaxationReplay::Unstarted => Replay::Unstarted {},
                        RelaxationReplay::Failed(error) => Replay::Failed {
                            diagnostic: diagnostic(&error),
                        },
                        RelaxationReplay::Verified(trace) => Replay::Verified {
                            verified_work: WorkUnits(trace.work),
                            trace_sha256: digest(trace.bytes),
                        },
                    },
                },
                _ => return Err(bad("unexpected temporal relaxation outcome")),
            };
            ResultRow::Checked {
                source_sha256: digest(source),
                trigger_coverage: trigger_coverage(coverage),
                result,
            }
        }
    })
}

// Copy at most one verified pair while the walk owns both artifacts.
// Export never reruns a check or changes the remaining logical allowance.
fn artifact(result: &RelaxationResult<'_>) -> Result<Artifact, Diagnostic> {
    Ok(match result {
        RelaxationResult::Checked {
            outcome: Outcome::Violation,
            replay: Some(RelaxationReplay::Verified(trace)),
            source,
            ..
        } => {
            if source.len().saturating_add(trace.bytes.len()) > PAIR_BYTES {
                Artifact::SizeLimit {}
            } else {
                Artifact::Pair {
                    source: (*source).into(),
                    trace: std::str::from_utf8(&trace.bytes)
                        .map_err(|_| bad("invalid verified trace encoding"))?
                        .into(),
                }
            }
        }
        RelaxationResult::Checked {
            outcome: Outcome::Holds,
            ..
        } => Artifact::NoViolation {},
        RelaxationResult::Checked {
            outcome: Outcome::Violation,
            ..
        } => Artifact::ReplayUnavailable {},
        _ => Artifact::Unresolved {},
    })
}

pub(super) fn execute(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: Option<&str>,
    limit: u64,
    evidence_row: Option<EvidenceOrdinal>,
) -> Result<Value, Diagnostic> {
    let pin = instance
        .map(|text| crate::decode_instance(document, text.as_bytes()))
        .transpose()?;
    let mut evidence = evidence_row.map(|ordinal| SelectedEvidence {
        ordinal,
        artifact: Artifact::MissingRow {},
    });
    let mut inspection = None;
    let mut rows = Vec::new();
    let summary = visit_fairness_relaxations(
        document,
        scenario,
        property,
        pin.as_ref(),
        DEFAULT_WORK_LIMIT,
        limit,
        |event| {
            match event {
                RelaxationEvent::Inspection(report) => {
                    let rules: Vec<_> = report
                        .groups
                        .iter()
                        .filter_map(|group| {
                            Some(Rule {
                                label: group.label()?.to_owned(),
                                strength: fairness_strength(group.kind),
                            })
                        })
                        .collect();
                    inspection = Some((
                        report.instance.clone(),
                        report.work,
                        report.groups.len() - rules.len(),
                        rules,
                    ));
                }
                RelaxationEvent::Row {
                    ordinal,
                    change,
                    work,
                    result,
                } => {
                    if let Some(selected) = evidence.as_mut()
                        && usize::from(selected.ordinal.get()) == ordinal
                    {
                        selected.artifact = artifact(&result)?;
                    }
                    let edit = match change {
                        None => Edit::Baseline {},
                        Some(edit) => match edit.operation {
                            FairnessRelaxation::Weaken => Edit::Weaken {
                                label: edit.label.into(),
                                unchanged_grounded_obligations: edit.unchanged,
                            },
                            FairnessRelaxation::Drop => Edit::Drop {
                                label: edit.label.into(),
                                unchanged_grounded_obligations: edit.unchanged,
                            },
                        },
                    };
                    rows.push(Row {
                        ordinal,
                        edit,
                        work: WorkUnits(work),
                        assessment: assessment(result)?,
                    });
                }
            }
            Ok(())
        },
    )?;
    let (selected, work, unlabeled_untested, rules) =
        inspection.ok_or_else(|| bad("missing fairness inspection"))?;
    let completion = |partial| {
        if partial {
            Completion::Partial
        } else {
            Completion::Complete
        }
    };
    let report = Report {
        schema: Schema::V1,
        source_sha256: document.source_sha256().into(),
        pin_sha256: instance.map(digest),
        scenario: scenario.into(),
        property: property.into(),
        instance: selected,
        inspection_work: WorkUnits(work),
        inspection_limit: WorkUnits(DEFAULT_WORK_LIMIT),
        rules,
        unlabeled_untested,
        combinations_tested: false,
        rows,
        comparison: completion(summary.comparison_partial),
        evidence: completion(summary.replay_incomplete),
        work_limit: WorkUnits(limit),
        check_work: WorkUnits(summary.check_work),
        verified_replay_work: WorkUnits(summary.verified_replay_work),
        remaining: WorkUnits(summary.remaining),
    };
    report.validate().map_err(bad)?;
    let mut reply = json!({"kind":"fairness_relaxation_v1","relaxation":report});
    if let Some(selected) = evidence {
        reply["selected_evidence"] = json!(selected);
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_pair_uses_combined_utf8_bytes_and_never_splits_artifacts() {
        let source = "ø".repeat(1024 * 1024 - 1);
        for n in [2, 3] {
            let result = RelaxationResult::Checked {
                source: &source,
                outcome: Outcome::Violation,
                coverage: &crate::TriggerCoverage::NotStarted,
                replay: Some(RelaxationReplay::Verified(crate::FairnessTrace {
                    bytes: vec![b'x'; n],
                    work: 1,
                })),
            };
            match artifact(&result).unwrap() {
                Artifact::Pair {
                    source: actual,
                    trace,
                } => {
                    assert_eq!(n, 2);
                    assert_eq!(actual, source);
                    assert_eq!(trace, "xx");
                }
                Artifact::SizeLimit {} => assert_eq!(n, 3),
                _ => panic!("unexpected artifact disposition"),
            }
        }
    }
}
