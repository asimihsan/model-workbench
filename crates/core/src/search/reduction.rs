//! Audit the syntactic enabling and write dependencies of a safety query.
use std::collections::{BTreeSet, VecDeque};

mod fixed_guard;

use super::execution::total::Analysis;
use super::{CheckedModel, Query, Step};
use crate::expression::{Context, Current, dependencies::current_slots};
use crate::{Diagnostic, Meter};
use fixed_guard::Truth;

const ANALYSIS_WORK_LIMIT: u64 = 65_536;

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
        let read = |expression| {
            let available = usize::try_from(limit - meter.work()).expect("bounded audit work");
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
        let mut total = Analysis::new_for_audit(&meter);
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
                return Ok((None, meter.work()));
            };
            for _ in &action.parameters {
                meter.charge()?;
            }
            types.bindings.clone_from(&action.parameters);
            let guard_truth =
                fixed_guard::truth(guard, &self.constants, &mut types, &mut total, &meter);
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
                    extend_slots(&mut possible_diagnostic_slots, &rhs_reads, &meter)?;
                }
                assignments.push((*slot, rhs_reads));
            }
            if observe_guard {
                extend_slots(&mut possible_diagnostic_slots, &guard, &meter)?;
            }
            dependencies.push((guard, assignments));
        }
        let mut transition_closure = property_slots.clone();
        extend_slots(&mut transition_closure, &possible_diagnostic_slots, &meter)?;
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
        Ok((
            Some(SafetyReadAudit {
                property_slots,
                possible_diagnostic_slots,
                transition_closure,
                fixed_disabled_actions,
            }),
            meter.work(),
        ))
    }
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
