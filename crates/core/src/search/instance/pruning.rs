//! Fact projections and the earliest safe end of a rejected prefix.

use crate::budget::Meter;
use crate::expression::dependencies::projections;
use crate::{Diagnostic, Expr, Value};

#[derive(Debug)]
pub(super) struct FactPlan {
    projections: Vec<Vec<usize>>,
    reject_prefixes: Vec<usize>,
    arity: usize,
}

impl FactPlan {
    /// Widths come from `Sort::axis_width`, which checks portable cardinality
    /// and materialization bounds. A positive certified axis can decode any
    /// ordinal in range, with only the work meter able to interrupt.
    pub(super) fn for_checked_domains(
        facts: &[Expr],
        fixed: &[Option<Value>],
        widths: &[usize],
    ) -> Option<Self> {
        if widths.is_empty() || widths.contains(&0) {
            return None;
        }
        let projections = projections(facts, fixed)?;
        let mut prefix = 0;
        let reject_prefixes = projections
            .iter()
            .map(|axes| {
                if let Some(&last) = axes.last() {
                    prefix = prefix.max(last + 1);
                }
                prefix
            })
            .collect();
        Some(Self {
            projections,
            reject_prefixes,
            arity: widths.len(),
        })
    }

    pub(super) fn projections(&self) -> &[Vec<usize>] {
        &self.projections
    }

    pub(super) fn reject(&self, fact: usize, meter: &Meter) -> Result<Option<usize>, Diagnostic> {
        let prefix = self.reject_prefixes[fact];
        if prefix == self.arity {
            return Ok(None);
        }
        // Facts before the rejection can diagnose errors. Only skip tuples
        // that agree on every axis read by the entire evaluated fact prefix.
        // Precharge the decision and an upper bound on reset and carry work.
        for _ in 0..=self.arity {
            meter.charge()?;
        }
        Ok(Some(prefix))
    }
}
