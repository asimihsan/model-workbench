use std::collections::BTreeSet;

use super::{
    Assessment, DetailedAssessment, Disposition, FairnessEvidence, LoopEvidence, PathStatus,
    PropertyEvidence, StageStatus, Strength, TemporalDisposition, TemporalEvidence,
    behavior_disposition,
};
use crate::contrast::v1::{Assumptions, Mode, ReplayState, Side, Stage};

pub(crate) fn coherent(
    assessment: Option<&Assessment<'_>>,
    stage: &Stage,
    mode: Mode,
    baseline: &Side<'_>,
    alternative: &Side<'_>,
    observables: &[String],
) -> bool {
    if assessment.is_some()
        && (observables.len() > 16
            || (mode == Mode::Fairness && !observables.is_empty())
            || observables.iter().collect::<BTreeSet<_>>().len() != observables.len())
    {
        return false;
    }
    match assessment {
        Some(Assessment::Summary(summary)) if summary.status == stage.status => {
            match (summary.status, summary.disposition) {
                (StageStatus::NotApplicable, Some(Disposition::NoBaselineViolation)) => baseline
                    .result
                    .as_ref()
                    .is_some_and(|result| result["verdict"] == "holds"),
                (StageStatus::Unstarted | StageStatus::Cutoff | StageStatus::Error, None) => true,
                _ => false,
            }
        }
        Some(Assessment::Detailed(detail)) if detail.status == stage.status => {
            let ReplayState::Verified { calls, lasso, .. } = &baseline.replay.state else {
                return false;
            };
            if !path_fits(detail, *calls) {
                return false;
            }
            match (&detail.property, &detail.loop_evidence) {
                (PropertyEvidence::Invariant(_), None) if lasso.is_none() => {}
                (PropertyEvidence::Temporal(property), Some(loop_))
                    if lasso.as_ref().is_some_and(|lasso| {
                        property.grounding.as_ref() == lasso.grounding.as_slice()
                            && property.trigger == lasso.trigger as usize
                            && loop_.start == lasso.loop_start as usize
                    }) => {}
                _ => return false,
            }
            if let Some(fairness) = &detail.fairness
                && !detail
                    .loop_evidence
                    .as_ref()
                    .zip(alternative.assumptions.as_ref())
                    .is_some_and(|(loop_, assumed)| check_fairness(fairness, loop_, assumed))
            {
                return false;
            }
            match mode {
                Mode::Fairness => {
                    detail.path.status == PathStatus::Completed
                        && detail.path.completed_steps == *calls
                        && detail.path.first_different_state.is_none()
                        && detail.path.first_difference.is_none()
                        && detail.observations.is_none()
                        && matches!(
                            detail.property,
                            PropertyEvidence::Temporal(ref property)
                                if property.trigger_truth == Some(true) && property.first_response.is_none()
                        )
                        && detail.loop_evidence.as_ref().is_some_and(|loop_| {
                            loop_.closed == Some(true) && loop_.closure_difference.is_none()
                        })
                        && detail.fairness.as_ref().is_some_and(|fairness| {
                            detail.disposition
                                == Some(if fairness.rejected.is_empty() {
                                    Disposition::Survives
                                } else {
                                    Disposition::ExcludedByFairness
                                })
                        })
                }
                Mode::Behavior => check_behavior(detail, observables, *calls),
            }
        }
        _ => false,
    }
}

fn path_fits(detail: &DetailedAssessment<'_>, calls: usize) -> bool {
    let path = &detail.path;
    if !matches!(
        detail.status,
        StageStatus::Complete | StageStatus::Cutoff | StageStatus::Error
    ) || (detail.status == StageStatus::Complete) != detail.disposition.is_some()
        || path.completed_steps > calls
        || (path.status == PathStatus::Completed && path.completed_steps != calls)
        || (path.status == PathStatus::InitialRejected && path.completed_steps != 0)
        || (path.status == PathStatus::Blocked) != path.blocked_step.is_some()
        || path.blocked_step.as_ref().is_some_and(|blocked| {
            blocked.source_state != path.completed_steps
                || blocked.source_state.checked_add(1) != Some(blocked.call)
                || blocked.call > calls
        })
    {
        return false;
    }
    match (&detail.property, &detail.loop_evidence) {
        (PropertyEvidence::Invariant(_), None) => true,
        (PropertyEvidence::Temporal(property), Some(loop_)) => {
            loop_.trigger == property.trigger
                && loop_.start.checked_add(loop_.positions) == Some(calls)
                && temporal_observations_fit(detail, property, loop_)
        }
        _ => false,
    }
}

fn temporal_observations_fit(
    detail: &DetailedAssessment<'_>,
    property: &TemporalEvidence<'_>,
    loop_: &LoopEvidence<'_>,
) -> bool {
    let last = detail.path.completed_steps;
    if property.trigger_truth.is_some()
        && (detail.path.status == PathStatus::InitialRejected || property.trigger > last)
    {
        return false;
    }
    property.first_response.is_none_or(|state| {
        property.trigger_truth.is_some()
            && (property.trigger..=last).contains(&state)
            // A closed loop ends at an already evaluated state. The
            // first response cannot be observed on that repeat.
            && (loop_.closed != Some(true) || state < last)
    })
}

fn check_behavior(detail: &DetailedAssessment<'_>, observables: &[String], calls: usize) -> bool {
    let Some(first_difference) = &detail.path.first_difference else {
        return false;
    };
    if detail.path.first_different_state
        != first_difference.as_ref().map(|difference| difference.state)
        || detail
            .loop_evidence
            .as_ref()
            .is_some_and(|loop_| loop_.closure_difference.is_none())
    {
        return false;
    }
    let (invariant_failed, temporal) = match &detail.property {
        PropertyEvidence::Invariant(property) => (property.first_false_state.is_some(), None),
        PropertyEvidence::Temporal(property) => (
            false,
            detail
                .loop_evidence
                .as_ref()
                .map(|loop_| TemporalDisposition {
                    closed: loop_.closed,
                    trigger_truth: property.trigger_truth,
                    response_seen: property.first_response.is_some(),
                    fairness_excludes: detail
                        .fairness
                        .as_ref()
                        .map(|fairness| !fairness.rejected.is_empty()),
                }),
        ),
    };
    if detail.disposition != behavior_disposition(detail.path.status, invariant_failed, temporal) {
        return false;
    }
    match &detail.observations {
        Some(coverage) => {
            let entry = detail
                .loop_evidence
                .as_ref()
                .filter(|loop_| loop_.closed == Some(true))
                .map(|loop_| loop_.start);
            let compared = coverage.compared_states;
            let property_aligned = match &detail.property {
                PropertyEvidence::Invariant(property) => {
                    property.final_baseline_truth.is_some() == (compared > 0)
                        && property.final_alternative_truth.is_some() == (compared > 0)
                        && property
                            .first_false_state
                            .is_none_or(|state| state < compared)
                }
                PropertyEvidence::Temporal(property) => {
                    property.trigger_truth.is_some() == (property.trigger < compared)
                }
            };
            property_aligned
                && detail
                    .path
                    .first_different_state
                    .is_none_or(|state| (1..compared).contains(&state))
                && entry.is_none_or(|index| index < calls && detail.path.completed_steps == calls)
                && calls.checked_add(1) == Some(coverage.scheduled_states)
                && match (detail.path.status, coverage.compared_states) {
                    (PathStatus::InitialRejected, count) => count == 0,
                    (PathStatus::Unfinished, 0) => detail.path.completed_steps == 0,
                    (_, count) => detail.path.completed_steps.checked_add(1) == Some(count),
                }
                && coverage
                    .variables
                    .iter()
                    .map(|row| &row.name)
                    .eq(observables)
                && !observables.is_empty()
                && coverage.variables.iter().all(|row| {
                    row.fits_prefix(coverage.compared_states, entry)
                        && row.agrees_with(first_difference.as_deref())
                })
        }
        None => observables.is_empty(),
    }
}

fn check_fairness(
    evidence: &FairnessEvidence<'_>,
    loop_: &LoopEvidence<'_>,
    assumptions: &Assumptions<'_>,
) -> bool {
    if evidence.rejected_count != evidence.rejected.len()
        || evidence.distinct_rules != assumptions.obligations.len()
        || Some(evidence.raw_rules)
            != assumptions.groups.iter().try_fold(0usize, |total, group| {
                total.checked_add(group.obligation_indices.len())
            })
    {
        return false;
    }
    let Some(loop_end) = loop_.start.checked_add(loop_.positions) else {
        return false;
    };
    let positions = loop_.start..loop_end;
    let mut unique = BTreeSet::new();
    let mut sampled = 0;
    for rule in &evidence.rejected {
        let Some(obligation) = assumptions.obligations.get(rule.obligation) else {
            return false;
        };
        let sampled_positions: BTreeSet<_> = rule
            .enabled_at
            .iter()
            .chain(&rule.disabled_at)
            .copied()
            .collect();
        let enabled_count_fits = match rule.kind {
            Strength::Weak => rule.enabled_count == loop_.positions,
            Strength::Strong => (1..=loop_.positions).contains(&rule.enabled_count),
        };
        let origins = assumptions
            .groups
            .iter()
            .enumerate()
            .filter_map(|(index, group)| {
                let occurrences = group
                    .obligation_indices
                    .iter()
                    .filter(|&&item| item == rule.obligation)
                    .count();
                (occurrences != 0).then_some((index, occurrences))
            });
        if !unique.insert(rule.obligation)
            || rule.kind != obligation.strength
            || rule.action != obligation.action
            || rule.arguments != obligation.arguments
            || !enabled_count_fits
            || rule.occurrence_count != 0
            || rule.first_occurrence.is_some()
            || !rule
                .first_enabled
                .is_some_and(|start| positions.contains(&start))
            || (rule.enabled_count == loop_.positions) != rule.first_disabled.is_none()
            || rule
                .first_disabled
                .is_some_and(|start| !positions.contains(&start))
            || rule.enabled_at.len().checked_add(rule.disabled_at.len())
                != Some(sampled_positions.len())
            || sampled_positions.len().checked_add(rule.omitted_positions) != Some(loop_.positions)
            || rule.enabled_at.len() > rule.enabled_count
            || rule.disabled_at.len() > loop_.positions.saturating_sub(rule.enabled_count)
            || !sample_prefix(
                &rule.enabled_at,
                rule.first_enabled,
                loop_.start,
                sampled_positions.len(),
            )
            || !sample_prefix(
                &rule.disabled_at,
                rule.first_disabled,
                loop_.start,
                sampled_positions.len(),
            )
            || !sampled_positions
                .iter()
                .copied()
                .eq(positions.clone().take(sampled_positions.len()))
            || !origins.eq(rule
                .origins
                .iter()
                .map(|origin| (origin.group, origin.occurrences)))
        {
            return false;
        }
        sampled += usize::from(!sampled_positions.is_empty());
    }
    sampled == evidence.sampled_rejected_count
}

fn sample_prefix(sample: &[usize], first: Option<usize>, start: usize, sampled: usize) -> bool {
    let first_in_prefix = first.filter(|first| {
        first
            .checked_sub(start)
            .is_some_and(|offset| offset < sampled)
    });
    sample.first().copied() == first_in_prefix && sample.windows(2).all(|pair| pair[0] < pair[1])
}

impl Assessment<'_> {
    /// Check the behavior comparison's aligned prefix against a caller's
    /// selection. This does not establish that the underlying path is legal.
    pub fn matches_observations(&self, names: &[String], calls: Option<usize>) -> bool {
        if names.is_empty()
            || names.len() > 16
            || names.iter().collect::<BTreeSet<_>>().len() != names.len()
        {
            return false;
        }
        match self {
            Self::Summary(summary) => matches!(
                (summary.status, summary.disposition),
                (
                    StageStatus::NotApplicable,
                    Some(Disposition::NoBaselineViolation)
                ) | (
                    StageStatus::Unstarted | StageStatus::Cutoff | StageStatus::Error,
                    None
                )
            ),
            Self::Detailed(detail) => calls.is_some_and(|calls| {
                path_fits(detail, calls) && check_behavior(detail, names, calls)
            }),
        }
    }
}
