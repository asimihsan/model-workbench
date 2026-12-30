use std::{io::Write, path::Path};

use model_workbench::{Diagnostic, DiagnosticKind, Document};
use model_workbench_protocol::{
    contrast::{
        distinguish_temporal::{Finding, Report},
        v1::Assessment,
    },
    review::comparison::{TemporalEvidence, TemporalOutcome},
};
use sha2::{Digest, Sha256};

use crate::{args, contrast::verify_temporal_report, files, output_error};

const REPORT_BYTE_LIMIT: usize = 2 * 1024 * 1024;

pub(super) struct Capture {
    sha256: String,
    report: Report<'static>,
}

pub(super) struct Reproduced {
    pub(super) evidence: TemporalEvidence,
    // The inventory binds detailed progress to the attached report's digest.
    open_alternatives: u64,
}

impl Reproduced {
    pub(super) fn is_unresolved(&self) -> bool {
        self.evidence.outcome.is_unresolved() || self.open_alternatives != 0
    }

    pub(super) fn explain_open_loops(&self, out: &mut impl Write) -> Result<(), Diagnostic> {
        let count = self.open_alternatives;
        if count != 0 {
            let loops = if count == 1 { "loop" } else { "loops" };
            writeln!(
                out,
                "Temporal comparison {} left {count} alternative {loops} open.",
                self.evidence.id,
            )
            .map_err(output_error)?;
        }
        Ok(())
    }
}

impl Capture {
    pub(super) fn load(path: &Path) -> Result<Self, Diagnostic> {
        let bytes = files::read(path, REPORT_BYTE_LIMIT, DiagnosticKind::Input)?;
        let report = Report::decode(&bytes)
            .map_err(|error| args::input(format!("invalid temporal comparison: {error}")))?;
        Ok(Self {
            sha256: super::hex(Sha256::digest(bytes)),
            report,
        })
    }

    pub(super) fn matches(&self, evidence: &TemporalEvidence) -> bool {
        self.sha256 == evidence.report_sha256
            && self.report.baseline == evidence.baseline
            && self.report.alternative == evidence.alternative
            && self.report.property == evidence.property
            && self.report.work_limit == evidence.work_limit
            && self.report.prefix_limit == evidence.prefix_limit
            && self.report.loop_limit == evidence.loop_limit
            && self.report.value_limit == evidence.value_limit
    }

    pub(super) fn reproduce(
        mut self,
        document: &Document,
        id: usize,
        limit: u64,
    ) -> Result<Reproduced, Diagnostic> {
        verify_temporal_report(document, &mut self.report, limit)?;
        let outcome = match self.report.result {
            Finding::BoundsReached {} => TemporalOutcome::BoundsReached {},
            Finding::Cutoff { phase } => TemporalOutcome::Cutoff { phase },
            Finding::Distinguished { verification, .. } => {
                let Some(Assessment::Detailed(assessment)) = verification.assessment else {
                    return Err(args::input(
                        "missing reproduced temporal comparison assessment",
                    ));
                };
                let disposition = assessment.disposition.ok_or_else(|| {
                    args::input("missing reproduced temporal comparison disposition")
                })?;
                let verdict = verification
                    .alternative
                    .and_then(|side| side.result)
                    .map(|result| serde_json::from_value(result["verdict"].clone()))
                    .transpose()
                    .map_err(|error| {
                        args::input(format!("invalid alternative verdict: {error}"))
                    })?;
                TemporalOutcome::Distinguished {
                    disposition,
                    verification: verification.status,
                    alternative_verdict: verdict,
                }
            }
            Finding::Error { .. } => {
                return Err(args::input("temporal comparison has a diagnostic"));
            }
        };
        let open_alternatives = if matches!(outcome, TemporalOutcome::BoundsReached {}) {
            self.report
                .progress
                .expect("a reproduced bounded search has progress")
                .open_alternatives
                .0
        } else {
            0
        };
        Ok(Reproduced {
            evidence: TemporalEvidence {
                id,
                property: self.report.property.into_owned(),
                baseline: self.report.baseline.into_owned(),
                alternative: self.report.alternative.into_owned(),
                report_sha256: self.sha256,
                work_limit: self.report.work_limit,
                prefix_limit: self.report.prefix_limit,
                loop_limit: self.report.loop_limit,
                value_limit: self.report.value_limit,
                outcome,
            },
            open_alternatives,
        })
    }
}

pub(super) fn write_draft(
    out: &mut impl Write,
    comparisons: &[Reproduced],
) -> Result<(), Diagnostic> {
    for comparison in comparisons {
        let TemporalEvidence {
            id,
            property,
            baseline,
            alternative,
            ..
        } = &comparison.evidence;
        writeln!(
            out,
            "\n## Temporal comparison {id}\n\nProperty {property} in {baseline} and {alternative}.",
        )
        .map_err(output_error)?;
        comparison.explain_open_loops(out)?;
        writeln!(
            out,
            "\nTODO: Explain the bounded comparison or give a reason for omitting it.\n\n<!-- workbench-pending: {id} -->",
        )
        .map_err(output_error)?;
    }
    Ok(())
}
