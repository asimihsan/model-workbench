use std::fmt::Write as _;

use model_workbench::{
    CheckOptions, Diagnostic, DiagnosticKind, Document, Outcome, ReplayOptions,
    check_with_trigger_coverage, encode_trace, replay_with_options,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Serialize)]
pub(super) struct Observation {
    pub(super) outcome: &'static str,
    pub(super) reason: Option<String>,
    pub(super) trace_sha256: Option<String>,
    #[serde(skip)]
    pub(super) trace: Option<Vec<u8>>,
}

impl Observation {
    pub(super) fn unavailable(outcome: &'static str, reason: impl Into<String>) -> Self {
        Self {
            outcome,
            reason: Some(reason.into()),
            trace_sha256: None,
            trace: None,
        }
    }
}

pub(super) struct Budget {
    pub(super) remaining: u64,
    pub(super) known_work: u64,
    // Some replay errors do not report the work already consumed. Stop
    // subsequent stages rather than letting them spend the same allowance.
    pub(super) unknown_charge: bool,
}

impl Budget {
    pub(super) fn charge(&mut self, work: u64) {
        self.remaining = self
            .remaining
            .checked_sub(work)
            .expect("work exceeds allowance");
        self.known_work += work;
    }

    pub(super) fn observe(
        &mut self,
        document: &Document,
        scenario: &str,
        property: &str,
    ) -> Observation {
        if self.remaining == 0 || self.unknown_charge {
            return Observation::unavailable("cutoff", "no accountable work remaining");
        }
        let observed = check_with_trigger_coverage(
            document,
            scenario,
            property,
            None,
            &CheckOptions {
                work_limit: Some(self.remaining),
                ..Default::default()
            },
        );
        self.charge(observed.work);
        let report = match observed.result {
            Ok(report) => report,
            Err(error) => return invalid(error),
        };
        let outcome = match report.outcome {
            Outcome::Holds => "holds",
            Outcome::Found => "found",
            Outcome::Violation => "violation",
            Outcome::Unreachable => "unreachable",
            Outcome::Cutoff => "cutoff",
            Outcome::InstanceFound | Outcome::InstanceNotFound => {
                return Observation::unavailable("error", "expected a behavioral query");
            }
        };
        let mut observation = Observation {
            outcome,
            reason: None,
            trace_sha256: None,
            trace: None,
        };
        if matches!(outcome, "violation" | "found") {
            if self.remaining == 0 {
                return Observation::unavailable("cutoff", "no work remains for strict replay");
            }
            let bytes = match encode_trace(&report) {
                Ok(bytes) => bytes,
                Err(error) => return invalid(error),
            };
            match replay_with_options(
                document,
                &bytes,
                &ReplayOptions {
                    work_limit: Some(self.remaining),
                    ..Default::default()
                },
            ) {
                Ok(replay) => self.charge(replay.work),
                Err(error) => {
                    self.unknown_charge = true;
                    return invalid(error);
                }
            }
            observation.trace_sha256 = Some(trace_digest(&bytes));
            observation.trace = Some(bytes);
        }
        observation
    }
}

fn invalid(error: Diagnostic) -> Observation {
    let outcome = if error.kind == DiagnosticKind::Cutoff {
        "cutoff"
    } else {
        "error"
    };
    Observation::unavailable(outcome, error.message)
}

fn trace_digest(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}
