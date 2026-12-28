use std::borrow::Cow;

use model_workbench_protocol::contrast::v1::{
    Assessment, AssessmentSummary, ClosureDifference, ClosureValueChange, DetailedAssessment,
    Disposition, FairnessEvidence, InvariantEvidence, LoopEvidence, Observations, PathEvidence,
    PathStatus, PropertyEvidence, RejectedRule, RuleOrigin, StageStatus, TemporalEvidence,
};

use crate::{
    BehaviorAssessment, BehaviorPath, ContrastAssessment, ContrastReport, ContrastStage,
    LassoAssessment,
};

use super::{fairness_strength, incomplete_stage};

pub fn contrast_evidence(report: &ContrastReport) -> Assessment<'_> {
    let assessment = match report.assessment.as_ref() {
        None => {
            let attempted = report
                .stages
                .iter()
                .any(|row| row.stage == ContrastStage::Assessment);
            return Assessment::Summary(AssessmentSummary {
                status: if attempted {
                    incomplete_stage(&report.status)
                } else {
                    StageStatus::Unstarted
                },
                disposition: None,
            });
        }
        Some(ContrastAssessment::NoBaselineViolation) => {
            return Assessment::Summary(AssessmentSummary {
                status: StageStatus::NotApplicable,
                disposition: Some(Disposition::NoBaselineViolation),
            });
        }
        Some(ContrastAssessment::Lasso(assessment)) => lasso(report, assessment),
        Some(ContrastAssessment::Behavior(assessment)) => behavior(report, assessment),
    };
    Assessment::Detailed(Box::new(assessment))
}

fn lasso<'a>(report: &'a ContrastReport, assessment: &LassoAssessment) -> DetailedAssessment<'a> {
    let replay = report
        .baseline
        .trace
        .as_ref()
        .expect("assessed trace")
        .replay();
    let lasso = replay.lasso.as_ref().expect("assessed lasso");
    let fairness = fairness_report(report, assessment);
    let disposition = if fairness.rejected.is_empty() {
        Disposition::Survives
    } else {
        Disposition::ExcludedByFairness
    };
    DetailedAssessment {
        status: StageStatus::Complete,
        disposition: Some(disposition),
        path: PathEvidence {
            status: PathStatus::Completed,
            completed_steps: replay.witness.steps.len(),
            first_different_state: None,
            first_difference: None,
            blocked_step: None,
        },
        property: PropertyEvidence::Temporal(TemporalEvidence {
            grounding: Cow::Borrowed(&lasso.grounding),
            trigger: lasso.trigger as usize,
            trigger_truth: Some(true),
            first_response: None,
        }),
        loop_evidence: Some(LoopEvidence {
            trigger: lasso.trigger as usize,
            start: assessment.loop_start,
            positions: assessment.loop_positions,
            closed: Some(true),
            closure_difference: None,
        }),
        fairness: Some(fairness),
        observations: None,
    }
}

fn fairness_report<'a>(
    report: &'a ContrastReport,
    assessment: &LassoAssessment,
) -> FairnessEvidence<'a> {
    let evidence = report
        .rule_evidence
        .as_ref()
        .expect("checked grounding evidence");
    let inspection = report
        .alternative
        .assumptions
        .as_ref()
        .expect("assessed assumptions");
    let mut sampled_rejected_count = 0;
    let mut rejected = Vec::new();
    for entry in evidence {
        let row = &assessment.rules[entry.first_raw];
        if !row.rejects {
            continue;
        }
        sampled_rejected_count += usize::from(!row.positions.is_empty());
        let obligation = &inspection.obligations[entry.obligation];
        let mut enabled_at = Vec::new();
        let mut disabled_at = Vec::new();
        for (index, position) in row.positions.iter().enumerate() {
            let target = if position.enabled {
                &mut enabled_at
            } else {
                &mut disabled_at
            };
            target.push(assessment.loop_start + index);
        }
        rejected.push(RejectedRule {
            obligation: entry.obligation,
            action: obligation.action.as_str().into(),
            kind: fairness_strength(obligation.kind),
            arguments: Cow::Borrowed(&obligation.arguments),
            enabled_count: row.enabled_count,
            occurrence_count: row.satisfied_count,
            first_enabled: row.first_enabled,
            first_disabled: row.first_disabled,
            first_occurrence: row.first_satisfied,
            omitted_positions: assessment.loop_positions - row.positions.len(),
            enabled_at,
            disabled_at,
            origins: entry
                .origins
                .iter()
                .map(|origin| RuleOrigin {
                    group: origin.group,
                    occurrences: origin.occurrences,
                })
                .collect(),
        });
    }
    FairnessEvidence {
        raw_rules: assessment.rules.len(),
        distinct_rules: evidence.len(),
        rejected_count: rejected.len(),
        sampled_rejected_count,
        rejected,
    }
}

fn behavior<'a>(
    report: &'a ContrastReport,
    assessment: &'a BehaviorAssessment,
) -> DetailedAssessment<'a> {
    let disposition = assessment.typed_disposition();
    let state_difference = assessment.first_difference.as_ref();
    let blocked = match &assessment.path {
        BehaviorPath::Blocked(call) => Some(Cow::Borrowed(call)),
        _ => None,
    };
    let temporal = assessment.temporal.as_ref();
    let property = temporal.map_or_else(
        || {
            PropertyEvidence::Invariant(InvariantEvidence {
                first_false_state: assessment.first_false,
                first_truth_difference: assessment
                    .first_truth_difference
                    .as_ref()
                    .map(Cow::Borrowed),
                final_baseline_truth: assessment.final_baseline_truth,
                final_alternative_truth: assessment.final_alternative_truth,
            })
        },
        |loop_| {
            PropertyEvidence::Temporal(TemporalEvidence {
                grounding: Cow::Borrowed(&loop_.grounding),
                trigger: loop_.trigger,
                trigger_truth: loop_.trigger_truth,
                first_response: loop_.first_response,
            })
        },
    );
    DetailedAssessment {
        status: if disposition.is_some() {
            StageStatus::Complete
        } else {
            incomplete_stage(&report.status)
        },
        disposition,
        path: PathEvidence {
            status: assessment.path.status(),
            completed_steps: assessment.completed_steps,
            first_different_state: state_difference.map(|difference| difference.state),
            first_difference: Some(state_difference.map(Cow::Borrowed)),
            blocked_step: blocked,
        },
        property,
        loop_evidence: temporal.map(|loop_| LoopEvidence {
            trigger: loop_.trigger,
            start: loop_.start,
            positions: loop_.positions,
            closed: loop_.closed,
            closure_difference: Some(loop_.closure_difference.as_ref().map(|difference| {
                ClosureDifference {
                    entry_state: loop_.start,
                    closing_state: difference.state,
                    total_changed: difference.total_changed,
                    omitted: difference.omitted,
                    omitted_names: Cow::Borrowed(&difference.omitted_names),
                    changes: difference
                        .changes
                        .iter()
                        .map(|change| ClosureValueChange {
                            name: change.name.as_str().into(),
                            entry: Cow::Borrowed(&change.baseline),
                            end: Cow::Borrowed(&change.alternative),
                        })
                        .collect(),
                }
            })),
        }),
        fairness: temporal
            .and_then(|loop_| loop_.fairness.as_ref())
            .map(|assessment| fairness_report(report, assessment)),
        observations: assessment
            .observations
            .as_ref()
            .map(|observed| Observations {
                scheduled_states: observed.scheduled_states,
                compared_states: observed.compared_states,
                variables: Cow::Borrowed(&observed.variables),
            }),
    }
}
