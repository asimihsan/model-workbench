//! Structural query execution and optional projection of unread constants.

use std::ops::ControlFlow;

use crate::expression::dependencies::projections;
use crate::{Diagnostic, DomainError, Expr, Meter, Value};

use super::{CheckedStaticTemplate, InstanceStats, StaticReport, StaticVerdict};

/// Result and charged work for a streamed structural match query.
#[derive(Debug)]
pub struct StaticVisit<B> {
    pub outcome: Result<ControlFlow<B>, Diagnostic>,
    pub axis_error: Option<(usize, DomainError)>,
    pub instances: InstanceStats,
}

impl CheckedStaticTemplate {
    pub fn run(&self, query: &Expr, meter: &Meter) -> StaticReport {
        self.run_with(query, None, false, meter)
    }

    pub fn run_pinned(&self, query: &Expr, constants: &[Value], meter: &Meter) -> StaticReport {
        self.run_with(query, Some(constants), false, meter)
    }

    /// Search one representative for each assignment of the axes read by the
    /// facts or query. The returned witness still contains every typed constant.
    /// Instance statistics count representatives actually examined. If the
    /// dependency analysis cannot certify projection, use the ordinary search.
    pub fn run_projecting_unused(&self, query: &Expr, meter: &Meter) -> StaticReport {
        self.run_with(query, None, true, meter)
    }

    /// Visit matching assignments in the configured generation order. A break
    /// stops search at that assignment. Exhaustion is only reported on continue.
    pub fn visit_matching<B>(
        &self,
        query: &Expr,
        meter: &Meter,
        mut matched: impl FnMut(&[Value]) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> StaticVisit<B> {
        let mut instances = InstanceStats::default();
        let mut axis_error = None;
        let storage = crate::expression::StorageContext::new(self.storage_mode());
        let outcome = self
            .certify_search(query, false, meter, &mut axis_error)
            .and_then(|()| {
                self.visit(None, meter, &mut instances, &storage, |constants, _| {
                    if query.predicate(&mut self.context(constants, meter, &storage))? {
                        matched(constants)
                    } else {
                        Ok(ControlFlow::Continue(()))
                    }
                })
            });
        instances.structural_work = meter.work();
        StaticVisit {
            outcome,
            axis_error,
            instances,
        }
    }

    fn certify_search(
        &self,
        query: &Expr,
        pinned: bool,
        meter: &Meter,
        axis_error: &mut Option<(usize, DomainError)>,
    ) -> Result<(), Diagnostic> {
        self.check_query_metered(query, Some(meter))?;
        if !pinned {
            if let Err((constant, error)) = self.widths {
                *axis_error = Some((constant, error));
                return Err(error.into());
            }
            if let Some(rows) = &self.rows {
                rows.certify_query(query, meter)?;
            }
        }
        Ok(())
    }

    fn run_with(
        &self,
        query: &Expr,
        pinned: Option<&[Value]>,
        project_unused: bool,
        meter: &Meter,
    ) -> StaticReport {
        let storage = crate::expression::StorageContext::new(self.storage_mode());
        let mut instances = InstanceStats::default();
        let mut projected_axes = 0;
        let mut axis_error = None;
        let verdict = match self.certify_search(query, pinned.is_some(), meter, &mut axis_error) {
            Err(Diagnostic::WorkLimit) => StaticVerdict::Cutoff,
            Err(error) => StaticVerdict::Invalid(error),
            Ok(()) => {
                let widths = project_unused
                    .then(|| self.projected_widths(query))
                    .flatten();
                if let Some(widths) = &widths {
                    projected_axes = self
                        .widths
                        .as_ref()
                        .unwrap()
                        .iter()
                        .zip(widths)
                        .filter(|(original, projected)| original != projected)
                        .count();
                }
                let visit = self.visit_with_widths(
                    pinned,
                    widths.as_deref(),
                    meter,
                    &mut instances,
                    &storage,
                    |constants, _| {
                        if query.predicate(&mut self.context(constants, meter, &storage))? {
                            Ok(ControlFlow::Break(constants.to_vec()))
                        } else {
                            Ok(ControlFlow::Continue(()))
                        }
                    },
                );
                match visit {
                    Ok(ControlFlow::Break(constants)) => StaticVerdict::Found(constants),
                    Ok(ControlFlow::Continue(())) if instances.admissible == 0 => {
                        StaticVerdict::NoInstance
                    }
                    Ok(ControlFlow::Continue(())) => StaticVerdict::Unreachable,
                    Err(Diagnostic::WorkLimit) => StaticVerdict::Cutoff,
                    Err(Diagnostic::InvalidPinnedConstants) => {
                        StaticVerdict::Invalid(Diagnostic::InvalidPinnedConstants)
                    }
                    Err(error) => StaticVerdict::EvaluationError(error),
                }
            }
        };
        instances.structural_work = meter.work();
        StaticReport {
            projected_axes,
            axis_error,
            verdict,
            work: meter.work(),
            instances,
        }
    }

    fn projected_widths(&self, query: &Expr) -> Option<Vec<usize>> {
        let full = self.widths.as_ref().ok()?;
        if self.rows.is_some() || full.contains(&0) {
            return None;
        }
        let mut widths = full.clone();
        // Keep axis positions and decode their canonical ordinal zero.
        // A fact prefix, a memo key, or a complete witness still observes
        // the original constant layout.
        widths.fill(1);
        let facts = self.fact_plan.as_ref()?.projections();
        let query = projections(std::slice::from_ref(query), &self.fixed)?;
        for &axis in facts.iter().chain(&query).flatten() {
            widths[axis] = full[axis];
        }
        (widths != *full).then_some(widths)
    }
}
