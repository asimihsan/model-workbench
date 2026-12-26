use std::collections::BTreeSet;

use super::{FairnessKind, GroundFairness, ReplayFairnessPosition};
use crate::Value;

/// Fairness of a structurally valid, pending lasso under the supplied rules.
/// Strict replay remains responsible for accepting or rejecting a trace.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LassoAssessment {
    pub loop_start: usize,
    pub loop_positions: usize,
    /// Every raw grounded rule, in grounding order, including duplicates.
    pub rules: Vec<AssessedFairnessRule>,
}

/// Exact counts and absolute source positions for one grounded rule.
#[derive(Debug, PartialEq, Eq)]
pub struct AssessedFairnessRule {
    pub action: usize,
    pub arguments: Vec<Value>,
    pub kind: FairnessKind,
    pub enabled_count: usize,
    pub satisfied_count: usize,
    pub first_enabled: Option<usize>,
    pub first_disabled: Option<usize>,
    pub first_satisfied: Option<usize>,
    /// At most the first 128 positions, for up to 32 distinct rules.
    /// Rejecting rules take priority, then grounding order.
    pub positions: Vec<ReplayFairnessPosition>,
    pub rejects: bool,
}

impl LassoAssessment {
    pub(super) fn initialize(&mut self, loop_start: usize, rules: &[GroundFairness]) {
        self.loop_start = loop_start;
        self.rules = rules
            .iter()
            .map(|rule| AssessedFairnessRule {
                action: rule.key.action,
                arguments: rule.key.bindings.clone(),
                kind: rule.kind,
                enabled_count: 0,
                satisfied_count: 0,
                first_enabled: None,
                first_disabled: None,
                first_satisfied: None,
                positions: Vec::new(),
                rejects: false,
            })
            .collect();
    }

    pub(super) fn sample_rows(&self, limit: usize) -> Vec<usize> {
        let mut seen = BTreeSet::new();
        [true, false]
            .into_iter()
            .flat_map(|rejects| {
                self.rules
                    .iter()
                    .enumerate()
                    .filter(move |(_, row)| row.rejects == rejects)
            })
            .filter_map(|(index, row)| {
                seen.insert((row.kind, row.action, row.arguments.as_slice()))
                    .then_some(index)
            })
            .take(limit)
            .collect()
    }
}

impl AssessedFairnessRule {
    pub(super) fn record(&mut self, source: usize, enabled: bool, satisfies: bool) {
        if enabled {
            self.enabled_count += 1;
            self.first_enabled.get_or_insert(source);
        } else {
            self.first_disabled.get_or_insert(source);
        }
        if satisfies {
            self.satisfied_count += 1;
            self.first_satisfied.get_or_insert(source);
        }
    }
}
