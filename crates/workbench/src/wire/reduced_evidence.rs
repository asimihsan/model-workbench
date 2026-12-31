// SPDX-License-Identifier: MPL-2.0
//! Share reduced verdicts and phase accounting across native and portable checks.
use crate::{
    BindingStrategyCounts, Diagnostic, DiagnosticKind, Outcome, ProjectionCutoff,
    ProjectionOutcome, ProjectionVerdict, ReducedSafetyCheck, TransitionCacheAvailability,
    WorkUnits,
};
use model_workbench_protocol::reduced_safety as wire;

fn evidence(
    report: &ReducedSafetyCheck,
    outcome: Outcome,
) -> Result<wire::ResultEvidence, Diagnostic> {
    let search = &report.projection;
    let verdict = match (&search.outcome, search.cutoff) {
        (ProjectionOutcome::Checked(ProjectionVerdict::Holds), None) => wire::Verdict::Holds,
        (ProjectionOutcome::Checked(ProjectionVerdict::Violation(witness)), None) => {
            wire::Verdict::Violation {
                replayed_steps: WorkUnits(witness.edges.len() as u64),
            }
        }
        (ProjectionOutcome::Checked(ProjectionVerdict::Cutoff), Some(reason)) => {
            wire::Verdict::Cutoff {
                reason: match reason {
                    ProjectionCutoff::Planning => wire::Cutoff::Planning,
                    ProjectionCutoff::DependencyAnalysis => wire::Cutoff::DependencyAnalysis,
                    ProjectionCutoff::Traversal => wire::Cutoff::Traversal,
                    ProjectionCutoff::Retention => wire::Cutoff::Retention,
                    ProjectionCutoff::Replay => wire::Cutoff::Replay,
                },
            }
        }
        _ => {
            return Err(Diagnostic {
                kind: DiagnosticKind::Evaluation,
                message: "inconsistent reduced safety result".into(),
                span: None,
            });
        }
    };
    Ok(wire::ResultEvidence {
        verdict,
        expectation: report.expectation.map(Into::into),
        judgement: report
            .expectation
            .map(|expected| expected.judge(outcome).into()),
        representatives: WorkUnits(search.stats.states as u64),
        generated_named_edges: WorkUnits(search.stats.named_edges),
        work: wire::Work {
            used: WorkUnits(search.stats.work),
            analysis: WorkUnits(search.analysis_work),
            replay: WorkUnits(search.replay_work),
        },
    })
}

/// Portable evidence from a reduced check, before any trace publication.
/// Trace encoding can fail independently of the verification verdict.
#[derive(Debug)]
pub struct ReducedEvidence {
    pub evidence: wire::ResultEvidence,
    pub outcome: Outcome,
    pub judgement: Option<crate::Judgement>,
    pub trace: Option<Result<Vec<u8>, Diagnostic>>,
    pub binding_execution: Option<wire::BindingExecution>,
    pub empty_cache_execution: Option<wire::EmptyCacheExecution>,
}

impl TryFrom<ReducedSafetyCheck> for ReducedEvidence {
    type Error = Diagnostic;
    fn try_from(mut report: ReducedSafetyCheck) -> Result<Self, Diagnostic> {
        let outcome = report.outcome()?;
        let binding_execution = report
            .projection
            .binding_execution
            .zip(report.projection.binding_counts)
            .map(|(execution, counts)| wire::BindingExecution {
                planned_actions: binding_counts(execution.planned_actions),
                started_groups: binding_counts(execution.started_groups),
                candidates: WorkUnits(counts.candidates),
                prefix_rejections: WorkUnits(counts.rejections),
            });
        Ok(Self {
            evidence: evidence(&report, outcome)?,
            outcome,
            judgement: report.expectation.map(|expected| expected.judge(outcome)),
            trace: report.trace.take(),
            binding_execution,
            empty_cache_execution: empty_cache_execution(&report)?,
        })
    }
}

fn empty_cache_execution(
    report: &ReducedSafetyCheck,
) -> Result<Option<wire::EmptyCacheExecution>, Diagnostic> {
    use wire::EmptyCacheExecution as Execution;
    let Some(execution) = report.projection.cache_execution else {
        return Ok(None);
    };
    Ok(Some(match execution.availability {
        TransitionCacheAvailability::NotPlanned => Execution::NotPlanned,
        TransitionCacheAvailability::AnalysisLimit => Execution::AnalysisLimit,
        TransitionCacheAvailability::Ready {
            eligible_actions, ..
        } => {
            let stats = report.empty_cache.as_ref().ok_or_else(|| Diagnostic {
                kind: DiagnosticKind::Evaluation,
                message: "missing empty-group cache statistics".into(),
                span: None,
            })?;
            Execution::Ready {
                eligible_actions: WorkUnits(eligible_actions as u64),
                retention_limited_groups: WorkUnits(execution.retention_limited_groups),
                hits: WorkUnits(stats.hits),
                charged_work: WorkUnits(stats.charged_work),
                retained_keys: WorkUnits(stats.retained_keys as u64),
                retained_ordinals: WorkUnits(stats.retained_ordinals as u64),
            }
        }
    }))
}

fn binding_counts(counts: BindingStrategyCounts) -> wire::BindingCounts {
    wire::BindingCounts {
        enumerate: WorkUnits(counts.enumerate),
        prefix: WorkUnits(counts.prefix),
        membership: WorkUnits(counts.membership),
    }
}
