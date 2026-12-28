//! One source-bound invariant branch site in a labeled exhaustive check.

use std::ops::Range;

use super::{check_meter, run_selected};
use crate::elaborate::{BranchSite, elaborate_invariant_branches};
use crate::{
    CheckOptions, CheckReport, Coverage, Diagnostic, Document, ExecutionMode, GenerationMode,
    Outcome, report,
};

/// Evidence of arm entry, indexed by source order at the selected site.
/// An implication reports antecedent false at index zero and true at index one.
#[derive(Debug)]
pub struct InvariantBranchReport {
    pub check: CheckReport,
    pub span: Range<usize>,
    pub arms: u8,
    pub entered: u64,
    /// Only a completed, initialized, labeled check establishes absence.
    pub exhaustive: bool,
}

/// One branch check, retaining charged work even if evaluation fails.
#[derive(Debug)]
pub struct ObservedInvariantBranches {
    pub result: Result<InvariantBranchReport, Diagnostic>,
    pub work: u64,
}

/// Inspect a conditional, match, or implication in the invariant without changing its work.
/// A folded operand cannot be observed because it has no runtime arm entry.
/// A normal evaluation error is returned as an error, independently of coverage.
pub fn observe_invariant_branches(
    document: &Document,
    scenario: &str,
    property: &str,
    span: Range<usize>,
    work_limit: Option<u64>,
) -> Result<InvariantBranchReport, Diagnostic> {
    observe_invariant_branch_attempt(document, scenario, property, span, work_limit).result
}

pub fn observe_invariant_branch_attempt(
    document: &Document,
    scenario: &str,
    property: &str,
    span: Range<usize>,
    work_limit: Option<u64>,
) -> ObservedInvariantBranches {
    let options = CheckOptions {
        work_limit,
        execution: ExecutionMode::Enumerate,
        generation: GenerationMode::Generic,
        ..Default::default()
    };
    let mut site = BranchSite { span, arms: None };
    let meter = check_meter(&options);
    let result = (|| {
        let selected = elaborate_invariant_branches(
            document.tree.root(),
            scenario,
            property,
            options.storage,
            &mut site,
        )?;
        let selection = report::selection(&selected, scenario, property);
        let check = run_selected(document, selected, selection, None, &options, &meter, None)?;
        let exhaustive = check.outcome == Outcome::Holds
            && check.coverage == Coverage::Labeled
            && check.stats.states > 0;
        Ok(InvariantBranchReport {
            check,
            span: site.span,
            arms: site.arms.expect("the selected expression was marked"),
            entered: meter.observed_branches(),
            exhaustive,
        })
    })();
    ObservedInvariantBranches {
        result,
        work: meter.work(),
    }
}
