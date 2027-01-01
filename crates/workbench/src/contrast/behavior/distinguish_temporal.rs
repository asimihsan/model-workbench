//! Directional bounded search over guarded temporal executions.
use std::{convert::Infallible, ops::ControlFlow};

use model_workbench_core as core;
use model_workbench_protocol::contrast::v1::{
    Disposition, PathStatus, TemporalDisposition, behavior_disposition,
};

use super::{fixed, preflight, stage_error, unsupported};
use crate::{
    ContrastAssessment, ContrastOptions, ContrastReport, ContrastStatus, Diagnostic,
    DiagnosticKind, Document, SchedulePhase, assess_behavior_contrast,
    elaborate::{SelectedQuery, Selection},
    trace::encode_projected_lasso,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemporalDistinguishingOptions {
    pub work_limit: u64,
    pub prefix_steps: usize,
    pub loop_steps: usize,
    pub path_values: usize,
}

impl TemporalDistinguishingOptions {
    /// Validate the step bounds before preparing any search or output.
    pub fn validate_bounds(self) -> Result<(), Diagnostic> {
        if self.loop_steps == 0
            || self.prefix_steps.saturating_add(self.loop_steps) > core::MAX_BOUNDED_LASSO_STEPS
        {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                format!(
                    "temporal distinction requires at least one loop step and at most {} total prefix and loop steps",
                    core::MAX_BOUNDED_LASSO_STEPS
                ),
            ));
        }
        Ok(())
    }
}

impl Default for TemporalDistinguishingOptions {
    fn default() -> Self {
        Self {
            work_limit: crate::DEFAULT_WORK_LIMIT,
            prefix_steps: 4,
            loop_steps: 4,
            path_values: 16_384,
        }
    }
}

#[derive(Debug)]
pub enum TemporalScheduleFinding {
    Distinguished(Box<ContrastReport>),
    /// Candidate enumeration within the stated bounds is complete.
    BoundsReached,
    Cutoff(SchedulePhase),
}

#[derive(Debug)]
pub struct TemporalDistinguishingReport {
    pub source_sha256: String,
    pub baseline: String,
    pub alternative: String,
    pub property: String,
    pub limits: TemporalDistinguishingOptions,
    pub shared_lassos: usize,
    pub open_alternatives: usize,
    pub search_work: u64,
    pub verification_charge: u64,
    pub finding: TemporalScheduleFinding,
}

/// Search additional fair lassos without equating a shared failure with
/// equivalent behavior. Reports at the configured bounds establish no
/// unrestricted absence result.
pub fn find_distinguishing_lasso(
    document: &Document,
    property: &str,
    baseline: &str,
    alternative: &str,
    limits: TemporalDistinguishingOptions,
) -> Result<TemporalDistinguishingReport, Diagnostic> {
    limits.validate_bounds()?;
    let plan = preflight(
        document,
        property,
        baseline,
        alternative,
        &Default::default(),
    )?;
    let left = plan
        .elaboration
        .select(baseline, property, Default::default())?;
    let right = plan
        .elaboration
        .select(alternative, property, Default::default())?;
    let (model, query) = temporal(&left)?;
    let (alternative_model, alternative_query) = temporal(&right)?;
    let right_constants = fixed(&right);
    let mut report = TemporalDistinguishingReport {
        source_sha256: document.source_sha256().to_owned(),
        baseline: baseline.to_owned(),
        alternative: alternative.to_owned(),
        property: property.to_owned(),
        limits,
        shared_lassos: 0,
        open_alternatives: 0,
        search_work: 0,
        verification_charge: 0,
        finding: TemporalScheduleFinding::BoundsReached,
    };
    let meter = core::Meter::new(Some(limits.work_limit));
    let traversal = model.visit_bounded_lassos(
        query,
        &fixed(&left),
        core::BoundedLassoLimits {
            prefix_steps: limits.prefix_steps,
            loop_steps: limits.loop_steps,
            path_values: limits.path_values,
        },
        &meter,
        |start, steps| {
            let disposition = replay_alternative(
                alternative_model,
                alternative_query,
                &right_constants,
                start,
                steps,
                &meter,
            );
            match disposition {
                Ok(Disposition::Survives) => {
                    report.shared_lassos += 1;
                    ControlFlow::Continue(())
                }
                Ok(Disposition::LoopOpen) => {
                    report.open_alternatives += 1;
                    ControlFlow::Continue(())
                }
                Ok(_) => ControlFlow::Break(Ok(core::Lasso {
                    initial: start.initial.clone(),
                    steps: steps.to_vec(),
                    loop_start: start.loop_start,
                    trigger: start.trigger,
                    response: 0,
                    bindings: Vec::new(),
                })),
                Err(error) => ControlFlow::Break(Err(error)),
            }
        },
    );
    report.search_work = meter.work();
    let candidate = match traversal {
        Ok(ControlFlow::Continue(())) => return Ok(report),
        Ok(ControlFlow::Break(Ok(candidate))) => candidate,
        Ok(ControlFlow::Break(Err(error))) if error.kind == DiagnosticKind::Cutoff => {
            report.finding = TemporalScheduleFinding::Cutoff(SchedulePhase::Expansion);
            return Ok(report);
        }
        Ok(ControlFlow::Break(Err(error))) => return Err(error),
        Err(core::BoundedLassoError::Replay(core::ReplayError::Cutoff)) => {
            report.finding = TemporalScheduleFinding::Cutoff(SchedulePhase::Expansion);
            return Ok(report);
        }
        Err(core::BoundedLassoError::Retention) => {
            report.finding = TemporalScheduleFinding::Cutoff(SchedulePhase::Retention);
            return Ok(report);
        }
        Err(core::BoundedLassoError::Replay(error)) => return Err(stage_error(error, &meter)),
        Err(core::BoundedLassoError::Unsupported) => {
            return Err(unsupported("invalid bounded lasso limits"));
        }
        Err(core::BoundedLassoError::InitialState) => {
            return Err(unsupported(
                "bounded lasso search requires a unique baseline initial state",
            ));
        }
    };
    let trace = match encode_projected_lasso(
        document.source_sha256(),
        baseline,
        property,
        &left,
        candidate,
    ) {
        Ok(trace) => trace,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            report.finding = TemporalScheduleFinding::Cutoff(SchedulePhase::Evidence);
            return Ok(report);
        }
        Err(error) => return Err(error),
    };
    let remaining = limits.work_limit - report.search_work;
    let verified = assess_behavior_contrast(
        document,
        property,
        baseline,
        alternative,
        &ContrastOptions {
            baseline_trace: Some(&trace),
            work_limit: Some(remaining),
            ..Default::default()
        },
    )?;
    report.verification_charge = if verified.stages.iter().any(|stage| stage.charged.is_none()) {
        remaining
    } else {
        verified.work
    };
    if let ContrastStatus::Error(error) = &verified.status
        && !(error.kind == DiagnosticKind::Evaluation
            && verified
                .alternative
                .check
                .as_ref()
                .is_some_and(|check| check.result.is_err()))
    {
        return Err(error.clone());
    }
    if verified.baseline.trace.is_some()
        && let Some(ContrastAssessment::Behavior(assessment)) = &verified.assessment
        && assessment.typed_disposition().is_some_and(excludes)
    {
        report.finding = TemporalScheduleFinding::Distinguished(Box::new(verified));
    } else if matches!(verified.status, ContrastStatus::Cutoff(_)) {
        report.finding = TemporalScheduleFinding::Cutoff(SchedulePhase::Verification);
    } else {
        return Err(super::super::inconsistent(
            "bounded lasso projection disagrees with verified assessment",
        ));
    }
    Ok(report)
}

fn temporal(
    selected: &Selection,
) -> Result<(&core::CheckedTemplate, &core::TemporalQuery), Diagnostic> {
    let SelectedQuery::Temporal { model, query, .. } = &selected.plan else {
        return Err(unsupported(
            "bounded lasso search requires a temporal property",
        ));
    };
    if !model.only_guarded_updates()
        || !matches!(query.responses.as_slice(), [response] if response.binders.is_empty())
    {
        return Err(unsupported(
            "bounded lasso search requires guarded updates and one unquantified response",
        ));
    }
    Ok((model, query))
}

fn replay_alternative(
    model: &core::CheckedTemplate,
    query: &core::TemporalQuery,
    constants: &[core::Value],
    start: core::LassoStart<'_>,
    steps: &[core::TemporalStep],
    meter: &core::Meter,
) -> Result<Disposition, Diagnostic> {
    let schedule = core::LassoSchedule {
        start,
        calls: steps.len(),
    };
    // Behavior preflight verified action signatures and ordered domains.
    let projected = model.project_pinned_lasso(
        query,
        constants,
        schedule,
        |index| {
            Ok::<_, Infallible>(match &steps[index] {
                core::TemporalStep::Stutter(_) => core::TemporalCall::Stutter,
                core::TemporalStep::Named(edge) => {
                    core::TemporalCall::Named(core::GroundedUpdate {
                        action: edge.action,
                        bindings: edge.bindings.clone(),
                    })
                }
            })
        },
        meter,
        |_, _| Ok(()),
    );
    projected.result.map_err(|error| match error {
        core::ScheduleFailure::Validation(error) => stage_error(error, meter),
        core::ScheduleFailure::Decode(impossible)
        | core::ScheduleFailure::Observation(impossible) => match impossible {},
        _ => super::super::inconsistent("a typed bounded lasso has an unsupported call"),
    })?;
    let observations = projected.observations;
    let path = match observations.path {
        Some(core::ScheduleOutcome::Completed) => PathStatus::Completed,
        Some(core::ScheduleOutcome::InitialRejected) => PathStatus::InitialRejected,
        Some(core::ScheduleOutcome::Blocked { .. }) => PathStatus::Blocked,
        None => PathStatus::Unfinished,
    };
    behavior_disposition(
        path,
        false,
        Some(TemporalDisposition {
            closed: observations.loop_closed,
            trigger_truth: observations.trigger,
            response_seen: observations.first_response.is_some(),
            fairness_excludes: observations
                .fairness
                .map(|fairness| fairness.rules.iter().any(|rule| rule.rejects)),
        }),
    )
    .ok_or_else(|| {
        super::super::inconsistent("bounded lasso projection returned incomplete evidence")
    })
}

fn excludes(disposition: Disposition) -> bool {
    matches!(
        disposition,
        Disposition::InitialRejected
            | Disposition::Blocked
            | Disposition::TriggerAbsent
            | Disposition::ResponseSeen
            | Disposition::ExcludedByFairness
    )
}
