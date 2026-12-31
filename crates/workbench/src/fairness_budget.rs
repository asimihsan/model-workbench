//! One logical work allowance across fairness checks and strict replays.

use crate::{CheckReport, Diagnostic, DiagnosticKind, Document, Outcome, encode_trace, replay};

/// Tracks reported comparison work and independently verified replays.
/// A caller may charge all probes together or interleave a check with its
/// replay for labelled relaxation. Publication consumes no model work.
#[derive(Debug)]
pub struct FairnessBudget {
    remaining: u64,
    verified: u64,
    incomplete: bool,
}

/// Bytes checked against the original document and the corresponding charge.
#[derive(Debug)]
pub struct FairnessTrace {
    pub bytes: Vec<u8>,
    pub work: u64,
}

impl FairnessBudget {
    pub fn new(limit: u64) -> Self {
        Self {
            remaining: limit,
            verified: 0,
            incomplete: false,
        }
    }

    /// Charge the actual work returned by a check or ordered comparison.
    /// An overcharge closes this budget.
    pub fn charge_checks(&mut self, work: u64) -> Result<(), Diagnostic> {
        let Some(left) = self.remaining.checked_sub(work) else {
            self.remaining = 0;
            return Err(Diagnostic::new(
                DiagnosticKind::Cutoff,
                "fairness checks exceeded the remaining allowance",
            ));
        };
        self.remaining = left;
        Ok(())
    }

    pub fn remaining(&self) -> u64 {
        self.remaining
    }

    /// Includes only successful strict replays, even if saving the file failed.
    pub fn verified_work(&self) -> u64 {
        self.verified
    }

    /// True once a requested replay failed or could not start.
    pub fn replay_incomplete(&self) -> bool {
        self.incomplete
    }

    /// Recheck one temporal violation. No remaining budget means unstarted.
    /// A failed replay cannot report its charged prefix, so close the budget.
    pub fn recheck(
        &mut self,
        document: &Document,
        report: &CheckReport,
    ) -> Result<Option<FairnessTrace>, Diagnostic> {
        if self.remaining == 0 {
            self.incomplete = true;
            return Ok(None);
        }
        match replay_exact(document, report, self.remaining) {
            Ok(trace) => {
                self.remaining -= trace.work;
                self.verified += trace.work;
                Ok(Some(trace))
            }
            Err(error) => {
                self.remaining = 0;
                self.incomplete = true;
                Err(error)
            }
        }
    }
}

fn replay_exact(
    document: &Document,
    report: &CheckReport,
    remaining: u64,
) -> Result<FairnessTrace, Diagnostic> {
    if report.outcome != Outcome::Violation || report.lasso.is_none() {
        return Err(Diagnostic::new(
            DiagnosticKind::InvalidReplay,
            "expected a temporal violation for fairness replay",
        ));
    }
    let bytes = encode_trace(report)?;
    let checked = replay(document, &bytes, Some(remaining))?;
    if checked.selection != report.selection
        || Some(&checked.instance) != report.instance.as_ref()
        || Some(&checked.witness) != report.witness.as_ref()
        || checked.lasso != report.lasso
        || checked.work > remaining
    {
        return Err(Diagnostic::new(
            DiagnosticKind::InvalidReplay,
            "replayed fairness counterexample differs from its check",
        ));
    }
    Ok(FairnessTrace {
        bytes,
        work: checked.work,
    })
}
