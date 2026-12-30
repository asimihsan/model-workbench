//! Export a concrete reduced-search witness through the ordinary trace protocol.

use model_workbench_core::{
    BindingStrategy, EmptyGroupCacheLimits, EmptyGroupCacheStats, Meter, ProjectionOutcome,
    ProjectionReport, Query, StorageMode, TransitionCacheExecution, TransitionCacheKind, Verdict,
};

use crate::elaborate::{SelectedQuery, Selection, elaborate_with_storage, with_trace_classes};
use crate::{Diagnostic, DiagnosticKind, Document, Expectation, Outcome, trace};

/// The reduced traversal and its optional ordinary trace, produced by one search.
#[derive(Debug)]
pub struct ReducedSafetyCheck {
    pub projection: ProjectionReport,
    pub expectation: Option<Expectation>,
    /// Encoding failure leaves the semantic verdict and counts available.
    pub trace: Option<Result<Vec<u8>, Diagnostic>>,
    pub empty_cache: Option<EmptyGroupCacheStats>,
}

/// Resource limits and binding selection for one reduced safety check.
#[derive(Clone, Copy, Debug)]
pub struct ReducedCheckOptions {
    pub work_limit: u64,
    pub include_trace: bool,
    pub analysis_work_limit: Option<u64>,
    pub bindings: BindingStrategy,
    pub empty_cache: Option<EmptyGroupCacheLimits>,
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
    if checked.outcome()? == Outcome::Cutoff {
        return Err(Diagnostic::new(
            DiagnosticKind::Cutoff,
            format!(
                "projected safety check stopped during {:?}",
                checked.projection.cutoff
            ),
        ));
    }
    checked.trace.transpose()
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
    check_reduced_safety_with_analysis_limit(
        document,
        scenario,
        property,
        groups,
        work_limit,
        include_trace,
        None,
    )
}

/// Run reduced checking with an explicit dependency pass limit.
pub fn check_reduced_safety_with_analysis_limit(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
    include_trace: bool,
    analysis_work_limit: Option<u64>,
) -> Result<ReducedSafetyCheck, Diagnostic> {
    check_reduced_safety_with_options(
        document,
        scenario,
        property,
        groups,
        ReducedCheckOptions {
            work_limit,
            include_trace,
            analysis_work_limit,
            bindings: BindingStrategy::Enumerate,
            empty_cache: None,
        },
    )
}

/// Run a certified reduced safety check. Alternative binding generators
/// currently require ordered symmetry classes.
pub fn check_reduced_safety_with_options(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    options: ReducedCheckOptions,
) -> Result<ReducedSafetyCheck, Diagnostic> {
    if options.empty_cache.is_some()
        && (groups.is_empty() || options.bindings != BindingStrategy::Membership)
    {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "empty-group caching requires membership indexing with ordered symmetry classes",
        ));
    }
    let finish = |selection: &Selection, projection: ProjectionReport| {
        finish_check(
            document,
            scenario,
            property,
            selection,
            projection,
            options.include_trace,
        )
    };
    if groups.is_empty() {
        if options.bindings != BindingStrategy::Enumerate {
            return Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                "reduced binding selection requires ordered symmetry classes",
            ));
        }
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
            match options.analysis_work_limit {
                Some(cap) => model.study_fixed_safety_projection_with_analysis_limit(
                    query,
                    options.work_limit,
                    cap,
                ),
                None => model.study_fixed_safety_projection(query, options.work_limit),
            },
        )
    } else {
        let meter = Meter::new(Some(options.work_limit));
        let (expectation, planned) = with_trace_classes(
            document.tree.root(),
            scenario,
            property,
            groups,
            &meter,
            |model, query, selected, partitions, lifts| {
                if let Some(limits) = options.empty_cache {
                    let checked = model.check_fixed_projected_ordered_classes_with_indexed_cache(
                        query,
                        partitions,
                        lifts,
                        &meter,
                        limits,
                        options.analysis_work_limit,
                    );
                    let mut report = finish(selected, checked.reference)?;
                    report.empty_cache = checked.cache;
                    return Ok(report);
                }
                finish(
                    selected,
                    model.check_fixed_projected_ordered_classes_with_bindings(
                        query,
                        partitions,
                        lifts,
                        &meter,
                        options.bindings,
                        options.analysis_work_limit,
                    ),
                )
            },
        )?;
        match planned {
            Err(error) if error.kind == DiagnosticKind::Cutoff => {
                let mut projection = super::payload_lifting_cutoff(&meter);
                projection.cache_execution = options.empty_cache.map(|_| {
                    TransitionCacheExecution::not_planned(TransitionCacheKind::EmptyGroups)
                });
                Ok(ReducedSafetyCheck {
                    projection,
                    expectation,
                    trace: None,
                    empty_cache: None,
                })
            }
            result => result?,
        }
    }
}

pub(super) fn finish_check(
    document: &Document,
    scenario: &str,
    property: &str,
    selected: &Selection,
    projection: ProjectionReport,
    include_trace: bool,
) -> Result<ReducedSafetyCheck, Diagnostic> {
    if let ProjectionOutcome::Checked(Verdict::TransitionPredicateError(error)) = projection.outcome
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
    Ok(ReducedSafetyCheck {
        projection,
        expectation: selected.expectation,
        trace,
        empty_cache: None,
    })
}

impl ReducedSafetyCheck {
    /// Interpret the search independently of trace encoding and publication.
    pub fn outcome(&self) -> Result<Outcome, Diagnostic> {
        let error = match &self.projection.outcome {
            ProjectionOutcome::Checked(Verdict::Holds) => return Ok(Outcome::Holds),
            ProjectionOutcome::Checked(Verdict::Violation(_)) => return Ok(Outcome::Violation),
            ProjectionOutcome::Checked(Verdict::Cutoff) => return Ok(Outcome::Cutoff),
            ProjectionOutcome::Checked(Verdict::NoInstance) => {
                Diagnostic::new(DiagnosticKind::NoInstance, "no admissible configuration")
            }
            ProjectionOutcome::Checked(Verdict::NoInitialState) => {
                Diagnostic::new(DiagnosticKind::NoInitialState, "no initial state")
            }
            ProjectionOutcome::Unsupported => super::unsupported(),
            ProjectionOutcome::ReplayRejected(error) => {
                trace::replay_error(*error, self.projection.replay_work)
            }
            ProjectionOutcome::Checked(Verdict::Invalid(error)) => super::super::invalid(*error),
            ProjectionOutcome::Checked(Verdict::EvaluationError(error)) => {
                super::super::evaluation(*error, self.projection.stats.work)
            }
            _ => Diagnostic::new(
                DiagnosticKind::Evaluation,
                "unexpected reduced safety verdict",
            ),
        };
        Err(error)
    }
}
