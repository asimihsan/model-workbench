//! Audit the syntactic enabling and write dependencies of a safety query.
use std::collections::{BTreeSet, VecDeque};
use std::ops::ControlFlow;

mod fixed_guard;
mod inspection;
pub use inspection::{ReductionDecline, ReductionPlan, ReductionPlanOutcome};
pub(super) mod projection;
pub use projection::{ProjectionCutoff, ProjectionOutcome, ProjectionReport};

use super::execution::total::Analysis;
use super::{CheckedModel, CheckedTemplate, InstanceStats, Query, Step};
#[cfg(feature = "branch-observation-study")]
use crate::budget::StaticTypeBudget;
use crate::expression::{Context, Current, StorageContext, dependencies::current_slots};
use crate::{Diagnostic, Expr, Meter, Value};
use fixed_guard::Truth;

pub(super) const ANALYSIS_WORK_LIMIT: u64 = 65_536;

/// A diagnostic aid for the reduction study. Search still uses the full
/// state. The study does not yet certify state merging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafetyReadAudit {
    pub property_slots: BTreeSet<usize>,
    /// State slots mentioned by guards or writes whose totality is unproven,
    /// including enabling reads for a potentially failing write.
    pub possible_diagnostic_slots: BTreeSet<usize>,
    /// Transitive transition dependencies of the property and diagnostic slots.
    pub transition_closure: BTreeSet<usize>,
    /// Actions whose guards always evaluate to false under these bindings,
    /// without a non-resource evaluation error.
    pub fixed_disabled_actions: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixedSafetyAudit {
    Analyzed(SafetyReadAudit),
    NoAdmissibleInstance,
    Unsupported,
}

impl CheckedTemplate {
    /// An observed traversal requires labeled states and edges.
    #[cfg(feature = "branch-observation-study")]
    pub(super) fn projection_conflicts_with_observation(
        &self,
        query: &Query,
        meter: &Meter,
    ) -> bool {
        self.has_observation_markers
            || meter.observes_search()
            || matches!(
                query.expression(),
                Expr::ObserveBranch(..) | Expr::ObserveCondition(..)
            )
    }

    pub(super) fn check_projection_query(
        &self,
        query: &Query,
        meter: &Meter,
    ) -> Result<bool, Diagnostic> {
        #[cfg(feature = "branch-observation-study")]
        {
            let typing = StaticTypeBudget::new().without_observation_markers();
            let checked = self.check_query_with_typing(query, Some(meter), &typing);
            if typing.has_observation_markers() {
                return Ok(false);
            }
            checked.map(|()| true)
        }
        #[cfg(not(feature = "branch-observation-study"))]
        {
            self.check_query_metered(query, Some(meter))?;
            Ok(true)
        }
    }

    /// Audit a declared safety invariant after admitting the exact fixed
    /// configuration. Free constants are outside the study.
    pub fn audit_fixed_safety_reads(
        &self,
        query: &Query,
        work_limit: u64,
    ) -> Result<(FixedSafetyAudit, u64), Diagnostic> {
        if cfg!(feature = "branch-observation-study") {
            return Ok((FixedSafetyAudit::Unsupported, 0));
        }
        let Query::Invariant(predicate) = query else {
            return Ok((FixedSafetyAudit::Unsupported, 0));
        };
        let limit = work_limit.min(ANALYSIS_WORK_LIMIT);
        let meter = Meter::new(Some(limit));
        for value in &self.static_part.fixed {
            meter.charge()?;
            if value.is_none() {
                return Ok((FixedSafetyAudit::Unsupported, meter.work()));
            }
        }
        self.check_query_metered(query, Some(&meter))?;
        let storage = StorageContext::new(self.storage_mode());
        let mut stats = InstanceStats::default();
        let admitted =
            self.static_part
                .visit(None, &meter, &mut stats, &storage, |constants, _| {
                    let audited = audit(self, predicate, constants, &meter, limit)?;
                    Ok(ControlFlow::Break(audited))
                })?;
        let result = match admitted {
            ControlFlow::Break(Some(value)) => FixedSafetyAudit::Analyzed(value),
            ControlFlow::Break(None) => FixedSafetyAudit::Unsupported,
            ControlFlow::Continue(()) => FixedSafetyAudit::NoAdmissibleInstance,
        };
        Ok((result, meter.work()))
    }
}

impl CheckedModel {
    /// Inspect a checked fixed model without changing how it explores states.
    /// Relations, non-state-invariant queries and builds with branch
    /// observation are outside this study.
    pub fn audit_safety_reads(
        &self,
        query: &Query,
        work_limit: u64,
    ) -> Result<(Option<SafetyReadAudit>, u64), Diagnostic> {
        if cfg!(feature = "branch-observation-study") {
            return Ok((None, 0));
        }
        let Query::Invariant(predicate) = query else {
            return Ok((None, 0));
        };
        let template = &self.template;
        let limit = work_limit.min(ANALYSIS_WORK_LIMIT);
        let meter = Meter::new(Some(limit));
        template.check_query_metered(query, Some(&meter))?;
        let result = audit(template, predicate, &self.constants, &meter, limit)?;
        Ok((result, meter.work()))
    }
}

pub(super) enum DependencyPlan {
    Certified(BTreeSet<usize>),
    Unsupported,
    AnalysisLimit,
}

/// Charge dependency analysis to the caller. If the caller has more
/// work available than the analysis cap, exhausting that cap remains
/// distinguishable from exhausting the caller's work.
pub(super) fn certified_slots(
    template: &CheckedTemplate,
    predicate: &Expr,
    constants: &[Value],
    meter: &Meter,
) -> Result<DependencyPlan, Diagnostic> {
    certified_slots_with_limit(template, predicate, constants, meter, ANALYSIS_WORK_LIMIT)
}

/// Apply the caller's analysis ceiling inside the shared work allowance.
pub(super) fn certified_slots_with_limit(
    template: &CheckedTemplate,
    predicate: &Expr,
    constants: &[Value],
    meter: &Meter,
    analysis_work_limit: u64,
) -> Result<DependencyPlan, Diagnostic> {
    let remaining = meter.limit().map_or(u64::MAX, |limit| limit - meter.work());
    let limit = remaining.min(analysis_work_limit);
    let analysis = Meter::new(Some(limit));
    let result = audit(template, predicate, constants, &analysis, limit);
    if !meter.try_charge(analysis.work()) {
        return Err(Diagnostic::WorkLimit);
    }
    match result {
        Ok(Some(plan)) => Ok(DependencyPlan::Certified(plan.transition_closure)),
        Ok(None) => Ok(DependencyPlan::Unsupported),
        Err(Diagnostic::WorkLimit) if remaining > analysis_work_limit => {
            Ok(DependencyPlan::AnalysisLimit)
        }
        Err(error) => Err(error),
    }
}

fn audit(
    template: &CheckedTemplate,
    predicate: &Expr,
    constants: &[Value],
    meter: &Meter,
    limit: u64,
) -> Result<Option<SafetyReadAudit>, Diagnostic> {
    let read = |expression| {
        let available = usize::try_from(limit - meter.work()).unwrap_or(usize::MAX);
        let mut remaining = available;
        let found = current_slots(expression, &mut remaining);
        if !meter.try_charge((available - remaining) as u64) {
            return Err(Diagnostic::WorkLimit);
        }
        found
    };
    let property_slots = read(predicate)?;
    let mut dependencies = Vec::new();
    let mut possible_diagnostic_slots = BTreeSet::new();
    let mut fixed_disabled_actions = Vec::new();
    let mut total = Analysis::new_for_audit(meter);
    total.begin_action_analysis();
    let mut types = Context {
        constants: &template.static_part.sorts,
        current: Current::Slice(&template.variables),
        next: &[],
        bindings: Vec::new(),
        scope: Default::default(),
        meter: None,
        typing: None,
        runtime: Default::default(),
        storage: None,
    };
    for (id, action) in template.actions.iter().enumerate() {
        meter.charge()?;
        let Step::Update { guard, writes } = &action.step else {
            return Ok(None);
        };
        for _ in &action.parameters {
            meter.charge()?;
        }
        types.bindings.clone_from(&action.parameters);
        let guard_truth = fixed_guard::truth(guard, constants, &mut types, &mut total, meter);
        if guard_truth == Some(Truth::Constant(false)) {
            fixed_disabled_actions.push(id);
            continue;
        }
        let guard = read(guard)?;
        let mut observe_guard = guard_truth.is_none();
        let mut assignments = Vec::new();
        for (slot, rhs) in writes {
            meter.charge()?;
            let rhs_reads = read(rhs)?;
            if total.prove(rhs, &mut types).is_none() {
                observe_guard = true;
                extend_slots(&mut possible_diagnostic_slots, &rhs_reads, meter)?;
            }
            assignments.push((*slot, rhs_reads));
        }
        if observe_guard {
            extend_slots(&mut possible_diagnostic_slots, &guard, meter)?;
        }
        dependencies.push((guard, assignments));
    }
    let mut transition_closure = property_slots.clone();
    extend_slots(&mut transition_closure, &possible_diagnostic_slots, meter)?;
    let mut pending = VecDeque::from_iter(transition_closure.iter().copied());
    while let Some(retained) = pending.pop_front() {
        for (guard, assignments) in &dependencies {
            meter.charge()?;
            for (slot, rhs) in assignments {
                meter.charge()?;
                if *slot != retained {
                    continue;
                }
                for input in guard.iter().chain(rhs) {
                    meter.charge()?;
                    if transition_closure.insert(*input) {
                        pending.push_back(*input);
                    }
                }
            }
        }
    }
    Ok(Some(SafetyReadAudit {
        property_slots,
        possible_diagnostic_slots,
        transition_closure,
        fixed_disabled_actions,
    }))
}

fn extend_slots(
    target: &mut BTreeSet<usize>,
    source: &BTreeSet<usize>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    for slot in source {
        meter.charge()?;
        target.insert(*slot);
    }
    Ok(())
}
