//! Bounded comparison of one selected baseline execution with multiple policies.

use std::collections::BTreeSet;

use crate::{DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document};

use super::{ContrastOptions, ContrastReport, assess_behavior_contrast};

pub use model_workbench_protocol::contrast::v1::MAX_CONTRAST_ALTERNATIVES;

#[derive(Debug)]
pub struct BehaviorContrastBatch {
    pub work_limit: u64,
    pub known_work: u64,
    pub unknown_charge: bool,
    pub rows: Vec<BehaviorContrastRow>,
}

#[derive(Debug)]
pub enum BehaviorContrastRow {
    Report(Box<ContrastReport>),
    Rejected(Diagnostic),
    Unstarted,
}

/// Evaluate alternatives in order under one work allowance. Once a baseline
/// violation has a verified trace, subsequent alternatives strictly replay
/// those same bytes against the same document instead of choosing a new trace.
/// Each alternative still receives an independent check.
pub fn assess_behavior_contrast_batch(
    document: &Document,
    property: &str,
    baseline: &str,
    alternatives: &[&str],
    options: &ContrastOptions<'_>,
) -> Result<BehaviorContrastBatch, Diagnostic> {
    if alternatives.is_empty() || alternatives.len() > MAX_CONTRAST_ALTERNATIVES {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("contrast needs 1 to {MAX_CONTRAST_ALTERNATIVES} alternatives"),
        ));
    }
    let unique: BTreeSet<_> = alternatives.iter().copied().collect();
    if unique.len() != alternatives.len() || unique.contains(baseline) {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            "contrast alternatives must be distinct from each other and the baseline",
        ));
    }

    let work_limit = options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let mut remaining = work_limit;
    let mut unknown_charge = false;
    let mut generated_trace = None;
    let mut rows = Vec::with_capacity(alternatives.len());
    for alternative in alternatives {
        if remaining == 0 || unknown_charge {
            rows.push(BehaviorContrastRow::Unstarted);
            continue;
        }
        let result = assess_behavior_contrast(
            document,
            property,
            baseline,
            alternative,
            &ContrastOptions {
                work_limit: Some(remaining),
                baseline_trace: options.baseline_trace.or(generated_trace.as_deref()),
                ..*options
            },
        );
        match result {
            Ok(report) => {
                remaining = remaining
                    .checked_sub(report.work)
                    .expect("contrast cannot charge more than its work limit");
                unknown_charge = report.stages.iter().any(|stage| stage.charged.is_none());
                if options.baseline_trace.is_none() && generated_trace.is_none() {
                    generated_trace = report
                        .baseline
                        .trace
                        .as_ref()
                        .map(|trace| trace.bytes().to_vec());
                }
                rows.push(BehaviorContrastRow::Report(Box::new(report)));
            }
            Err(error) => {
                // An early cutoff has no stage receipt. Do not give another
                // comparison work that the cutoff may already have consumed.
                unknown_charge = error.kind == DiagnosticKind::Cutoff;
                rows.push(BehaviorContrastRow::Rejected(error));
            }
        }
    }
    Ok(BehaviorContrastBatch {
        work_limit,
        known_work: work_limit - remaining,
        unknown_charge,
        rows,
    })
}
