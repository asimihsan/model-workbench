//! Audit the syntactic enabling and write dependencies of a safety query.
use std::collections::{BTreeSet, VecDeque};

use super::{CheckedModel, Query, Step};
use crate::expression::dependencies::current_slots;
use crate::{Diagnostic, Meter};

const ANALYSIS_WORK_LIMIT: u64 = 65_536;

/// A diagnostic aid for the reduction study. These slots alone cannot
/// certify state merging, since omitted actions can still produce errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafetyReadAudit {
    pub property_slots: BTreeSet<usize>,
    pub transition_closure: BTreeSet<usize>,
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
        for action in &template.actions {
            meter.charge()?;
            let Step::Update { guard, writes } = &action.step else {
                return Ok((None, meter.work()));
            };
            let guard = read(guard)?;
            let mut assignments = Vec::new();
            for (slot, rhs) in writes {
                meter.charge()?;
                assignments.push((*slot, read(rhs)?));
            }
            dependencies.push((guard, assignments));
        }
        let mut transition_closure = property_slots.clone();
        let mut pending = VecDeque::from_iter(property_slots.iter().copied());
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
                transition_closure,
            }),
            meter.work(),
        ))
    }
}
