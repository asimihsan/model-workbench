//! Export a concrete reduced-search witness through the ordinary trace protocol.

use model_workbench_core::{
    Meter, ProjectionOutcome, ProjectionReport, Query, StorageMode, Verdict,
};

use crate::elaborate::{SelectedQuery, Selection, elaborate_with_storage, with_trace_classes};
use crate::{Diagnostic, DiagnosticKind, Document, trace};

/// The reduced traversal and its optional ordinary trace, produced by one search.
#[derive(Debug)]
pub struct ReducedSafetyCheck {
    pub projection: ProjectionReport,
    /// Encoding failure leaves the semantic verdict and counts available.
    pub trace: Option<Result<Vec<u8>, Diagnostic>>,
}

/// Find a fixed-scenario safety violation and export its strictly replayed path.
/// An empty class list selects dependency projection alone.
/// Returns `None` after the reduced search exhausts and establishes safety.
pub fn study_fixed_projected_counterexample(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
) -> Result<Option<Vec<u8>>, Diagnostic> {
    let checked = check_reduced_safety(document, scenario, property, groups, work_limit, true)?;
    match checked.projection.outcome {
        ProjectionOutcome::Checked(Verdict::Violation(_) | Verdict::Holds) => {
            checked.trace.transpose()
        }
        _ => Err(trace_diagnostic(checked.projection)),
    }
}

/// Run a fixed-scenario state-invariant check with certified dependency
/// projection and optional certified classes. The search retains concrete
/// parents and validates a violating execution before returning it. Request
/// trace encoding only when the caller will publish a trace.
pub fn check_reduced_safety(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
    include_trace: bool,
) -> Result<ReducedSafetyCheck, Diagnostic> {
    let finish = |selected: &Selection, projection: ProjectionReport| {
        if let ProjectionOutcome::Checked(Verdict::TransitionPredicateError(error)) =
            projection.outcome
        {
            let mut diagnostic = super::super::evaluation(error, projection.stats.work);
            diagnostic.span = selected.transition_span.clone();
            return Err(diagnostic);
        }
        let trace = match &projection.outcome {
            ProjectionOutcome::Checked(Verdict::Violation(witness)) if include_trace => {
                // The trace protocol names the concrete path selected and
                // replayed by this exact traversal.
                Some(trace::encode_projected_trace(
                    document.source_sha256(),
                    scenario,
                    property,
                    selected,
                    witness,
                ))
            }
            _ => None,
        };
        Ok(ReducedSafetyCheck { projection, trace })
    };
    if groups.is_empty() {
        let selected =
            elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
        let SelectedQuery::Behavior {
            model,
            query: query @ Query::Invariant(_),
        } = &selected.plan
        else {
            return Err(super::unsupported());
        };
        finish(
            &selected,
            model.study_fixed_safety_projection(query, work_limit),
        )
    } else {
        let meter = Meter::new(Some(work_limit));
        match with_trace_classes(
            document.tree.root(),
            scenario,
            property,
            groups,
            &meter,
            |model, query, selected, partitions, lifts| {
                finish(
                    selected,
                    model.study_fixed_projected_ordered_classes(query, partitions, lifts, &meter),
                )
            },
        )? {
            Err(error) if error.kind == DiagnosticKind::Cutoff => Ok(ReducedSafetyCheck {
                projection: super::payload_lifting_cutoff(&meter),
                trace: None,
            }),
            result => result?,
        }
    }
}

fn trace_diagnostic(projection: ProjectionReport) -> Diagnostic {
    match projection.outcome {
        ProjectionOutcome::Checked(Verdict::NoInstance) => {
            Diagnostic::new(DiagnosticKind::NoInstance, "no admissible configuration")
        }
        ProjectionOutcome::Checked(Verdict::NoInitialState) => {
            Diagnostic::new(DiagnosticKind::NoInitialState, "no initial state")
        }
        ProjectionOutcome::Checked(Verdict::Cutoff) => Diagnostic::new(
            DiagnosticKind::Cutoff,
            format!(
                "projected safety check stopped during {:?}",
                projection.cutoff
            ),
        ),
        ProjectionOutcome::Unsupported => super::unsupported(),
        ProjectionOutcome::ReplayRejected(error) => {
            trace::replay_error(error, projection.replay_work)
        }
        ProjectionOutcome::Checked(Verdict::Invalid(error)) => super::super::invalid(error),
        ProjectionOutcome::Checked(Verdict::EvaluationError(error)) => {
            super::super::evaluation(error, projection.stats.work)
        }
        _ => Diagnostic::new(
            DiagnosticKind::Evaluation,
            "unexpected verdict when exporting a projected safety counterexample",
        ),
    }
}
