//! Source-bound invariant branch observations collected during a check.

use std::ops::Range;

use super::{check_meter, check_with_options, run_selected};
pub use crate::elaborate::BranchKind;
use crate::elaborate::{BranchSites, elaborate_invariant_branches};
use crate::{CheckOptions, CheckReport, Coverage, Diagnostic, Document, Outcome, report};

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
        ..Default::default()
    };
    let mut sites = BranchSites::explicit(span);
    let meter = check_meter(&options);
    let result = (|| {
        let selected = elaborate_invariant_branches(
            document.tree.root(),
            scenario,
            property,
            options.storage,
            &mut sites,
        )?;
        let selection = report::selection(&selected, scenario, property);
        let check = run_selected(document, selected, selection, None, &options, &meter, None)?;
        let exhaustive = establishes_absence(&check);
        let site = sites
            .sites
            .pop()
            .expect("the selected expression was marked");
        Ok(InvariantBranchReport {
            check,
            span: site.span,
            arms: site.arms,
            entered: meter.observed_branches(0),
            exhaustive,
        })
    })();
    ObservedInvariantBranches {
        result,
        work: meter.work(),
    }
}

/// A discovered branch site within the invariant body, in source order.
#[derive(Debug)]
pub struct DiscoveredBranch {
    pub span: Range<usize>,
    pub kind: BranchKind,
    pub arms: u8,
    pub entered: u64,
}

/// Branch evidence from the same execution as the ordinary check.
#[derive(Debug)]
pub enum InvariantBranchCoverage {
    Observed {
        branches: Vec<DiscoveredBranch>,
        exhaustive: bool,
    },
    Unsupported(String),
}

/// Discover and observe source-level conditionals, matches and implications in
/// a declared invariant body. Helpers and transition guards are outside its scope.
pub fn check_with_branch_coverage(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &CheckOptions,
) -> (Result<CheckReport, Diagnostic>, InvariantBranchCoverage) {
    let mut sites = BranchSites::default();
    let selected = match elaborate_invariant_branches(
        document.tree.root(),
        scenario,
        property,
        options.storage,
        &mut sites,
    ) {
        Ok(selected) => selected,
        Err(error) => {
            // Some markers would change lowered evaluation, such as a marker on a
            // folded constructor operand. Retain the ordinary result in that case.
            return (
                check_with_options(document, scenario, property, options),
                InvariantBranchCoverage::Unsupported(error.message),
            );
        }
    };
    let meter = check_meter(options).with_branch_sites(sites.sites.len());
    let selection = report::selection(&selected, scenario, property);
    let result = run_selected(document, selected, selection, None, options, &meter, None);
    let branches = branch_coverage(sites, &meter, &result);
    (result, branches)
}

pub(super) fn branch_coverage(
    sites: BranchSites,
    meter: &model_workbench_core::Meter,
    result: &Result<CheckReport, Diagnostic>,
) -> InvariantBranchCoverage {
    let exhaustive = result.as_ref().is_ok_and(establishes_absence);
    let mut branches: Vec<_> = sites
        .sites
        .into_iter()
        .enumerate()
        .map(|(index, site)| DiscoveredBranch {
            span: site.span,
            kind: site.kind,
            arms: site.arms,
            entered: meter.observed_branches(index),
        })
        .collect();
    branches.sort_by_key(|branch| (branch.span.start, branch.span.end));
    InvariantBranchCoverage::Observed {
        branches,
        exhaustive,
    }
}

fn establishes_absence(check: &CheckReport) -> bool {
    check.outcome == Outcome::Holds && check.coverage == Coverage::Labeled && check.stats.states > 0
}
