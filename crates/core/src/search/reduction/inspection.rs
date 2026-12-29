//! Admission results for inspection without visiting reachable states.

use crate::{Diagnostic, Meter};

use super::{ProjectionCutoff, ProjectionOutcome, ProjectionReport};
use crate::search::Verdict;

/// The pre-search stage that declined a requested reduction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReductionDecline {
    ObservationMode,
    QueryKind,
    FixedConfiguration,
    TransitionForm,
    DependencyFootprint,
    ArgumentLayout,
    SymmetryClass,
    SymmetryLayout,
    SymmetryLift,
    SymmetryCertificate,
}

/// A planning result describes admission and carries no safety verdict.
#[derive(Debug, PartialEq, Eq)]
pub enum ReductionPlanOutcome {
    Ready { retained_slots: Vec<usize> },
    Declined(ReductionDecline),
    Cutoff(ProjectionCutoff),
    NoAdmissibleConfiguration,
    Invalid(Diagnostic),
    Evaluation(Diagnostic),
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReductionPlan {
    pub outcome: ReductionPlanOutcome,
    pub work: u64,
}

impl ReductionPlan {
    pub(in crate::search) fn ready(meter: &Meter, slots: impl IntoIterator<Item = usize>) -> Self {
        Self {
            outcome: ReductionPlanOutcome::Ready {
                retained_slots: slots.into_iter().collect(),
            },
            work: meter.work(),
        }
    }

    pub(in crate::search) fn stopped(report: ProjectionReport, reason: ReductionDecline) -> Self {
        let outcome = match report.outcome {
            ProjectionOutcome::Unsupported => ReductionPlanOutcome::Declined(reason),
            ProjectionOutcome::Checked(Verdict::Cutoff) => {
                ReductionPlanOutcome::Cutoff(report.cutoff.unwrap_or(ProjectionCutoff::Planning))
            }
            ProjectionOutcome::Checked(Verdict::NoInstance) => {
                ReductionPlanOutcome::NoAdmissibleConfiguration
            }
            ProjectionOutcome::Checked(Verdict::Invalid(error)) => {
                ReductionPlanOutcome::Invalid(error)
            }
            ProjectionOutcome::Checked(Verdict::EvaluationError(error)) => {
                ReductionPlanOutcome::Evaluation(error)
            }
            _ => ReductionPlanOutcome::Invalid(Diagnostic::InvalidRead),
        };
        Self {
            outcome,
            work: report.stats.work,
        }
    }
}
