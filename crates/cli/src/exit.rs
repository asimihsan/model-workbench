//! Exit status and tally for declared checks.

use std::io::{self, Write};

use model_workbench as workbench;

use crate::render;

/// A query's result as the exit status sees it. With an `expect` clause the declared
/// verdict passes; without one, holds, found and instance-found pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Passed,
    Failed,
    Cutoff,
}

impl Status {
    pub(crate) fn of(report: &workbench::CheckReport) -> Self {
        Self::from_verdict(report.outcome, report.judgement())
    }

    pub(crate) fn from_verdict(
        outcome: workbench::Outcome,
        judgement: Option<workbench::Judgement>,
    ) -> Self {
        use workbench::{Judgement, Outcome};
        match (judgement, outcome) {
            (Some(Judgement::Met), _) => Self::Passed,
            (Some(Judgement::Unmet), _) => Self::Failed,
            (Some(Judgement::Unresolved), _) | (None, Outcome::Cutoff) => Self::Cutoff,
            (None, Outcome::Holds | Outcome::Found | Outcome::InstanceFound) => Self::Passed,
            (None, Outcome::Violation | Outcome::Unreachable | Outcome::InstanceNotFound) => {
                Self::Failed
            }
        }
    }

    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Passed => "ok",
            Self::Failed => "FAILED",
            Self::Cutoff => "cutoff",
        }
    }

    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Passed => 0,
            Self::Failed => 1,
            Self::Cutoff => 3,
        }
    }
}

#[derive(Default)]
pub(crate) struct Tally {
    pub(crate) passed: usize,
    pub(crate) failed: usize,
    pub(crate) cutoff: usize,
    pub(crate) errors: usize,
    pub(crate) expected: usize,
    pub(crate) completed: usize,
    pub(crate) work_cutoffs: usize,
    pub(crate) check_diagnostics: usize,
    pub(crate) unstarted: usize,
}

impl Tally {
    pub(crate) fn count(&mut self, status: Status) {
        match status {
            Status::Passed => self.passed += 1,
            Status::Failed => self.failed += 1,
            Status::Cutoff => self.cutoff += 1,
        }
    }

    /// An error outranks a failed query, which outranks a cutoff.
    pub(crate) fn code(&self) -> u8 {
        if self.errors > 0 {
            2
        } else if self.failed > 0 {
            1
        } else if self.cutoff > 0 {
            3
        } else {
            0
        }
    }
}

/// Name the query whose verdict differs from its `expect` clause.
pub(crate) fn note_failure(report: &workbench::CheckReport) {
    if let Some(expectation) = report.expectation {
        note_expectation_failure(&report.selection, expectation, report.outcome);
    }
}

pub(crate) fn note_expectation_failure(
    selection: &workbench::SelectionInfo,
    expectation: workbench::Expectation,
    outcome: workbench::Outcome,
) {
    let _ = writeln!(
        io::stderr().lock(),
        "expectation failed: {} {} in {} expects {}, got {}",
        expectation.query_keyword(),
        selection.property,
        selection.scenario,
        render::verdict(expectation.outcome()),
        render::verdict(outcome)
    );
}
