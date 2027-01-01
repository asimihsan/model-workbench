use std::{io::Write, path::PathBuf};

use clap::{Parser, ValueEnum};

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, WorkUnits, satisfiability::StructuralProofPhase,
};
use model_workbench_protocol::proof_replay::{Report, Schema, Status};

#[cfg(feature = "owned-structural-solver")]
use crate::result_json;
use crate::{check::versioned, output_error};

pub(crate) const AVAILABLE: bool = cfg!(feature = "owned-structural-solver");

#[derive(Clone, Copy, ValueEnum)]
enum Phase {
    /// Verify that no counterexample or matching instance exists for the selected query.
    Target,
    /// Verify that the model facts are inconsistent.
    Facts,
}

impl From<Phase> for StructuralProofPhase {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Target => Self::Target,
            Phase::Facts => Self::Facts,
        }
    }
}

#[derive(Parser)]
#[command(
    name = "replay-proof",
    bin_name = "model-workbench replay-proof",
    about = if AVAILABLE {
        "Verify a structural proof"
    } else {
        "Unavailable without the owned-structural-solver feature"
    }
)]
#[cfg_attr(feature = "owned-structural-solver", command(after_long_help = concat!(
    "Produce a target proof with check, then verify the saved evidence.\n\n",
    "Examples:\n  model-workbench check examples/structural-proof/publishing.model \\\n",
    "    --scenario S --property Valid --solver owned \\\n",
    "    --proof-out proof.json --json\n",
    "  model-workbench replay-proof \\\n",
    "    examples/structural-proof/publishing.model \\\n",
    "    proof.json --scenario S --property Valid --phase target"
)))]
pub(crate) struct Request {
    /// Model used to produce the proof.
    #[arg(value_name = "MODEL")]
    model: PathBuf,
    /// Saved structural proof to verify.
    #[arg(value_name = "PROOF")]
    proof: PathBuf,
    /// Scenario used to produce the proof.
    #[arg(long, value_name = "NAME")]
    scenario: String,
    /// Property used to produce the proof.
    #[arg(long, value_name = "NAME")]
    property: String,
    /// Phase covered by the saved proof.
    #[arg(long, value_enum)]
    phase: Phase,
    /// Total work budget for verifying the proof.
    #[arg(long, value_name = "N", default_value_t = DEFAULT_WORK_LIMIT)]
    work_limit: u64,
    /// Print the model-workbench/structural-proof-replay/v1 report as JSON.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let mut report = Report {
        schema: Schema::V1,
        engine: versioned::engine(),
        source_sha256: None,
        proof_sha256: None,
        scenario: request.scenario.as_str().into(),
        property: request.property.as_str().into(),
        phase: request.phase.into(),
        work_limit: WorkUnits(request.work_limit),
        work: None,
        status: Status::Unverified,
        diagnostic: None,
    };
    let result = replay(&request, &mut report);
    if request.json {
        report.diagnostic = result.as_ref().err().map(versioned::diagnostic);
        // Preserve the legacy object's ordering and compact JSON layout.
        let report = serde_json::to_value(report)
            .map_err(|error| output_error(std::io::Error::other(error)))?;
        writeln!(out, "{report}").map_err(output_error)?;
    } else if result.is_ok() {
        let phase = match report.phase {
            StructuralProofPhase::Target => "target",
            StructuralProofPhase::Facts => "facts",
        };
        writeln!(out, "verified Boolean contradiction for {phase:?} phase")
            .map_err(output_error)?;
    }
    result.map(|()| 0)
}

#[cfg(feature = "owned-structural-solver")]
fn replay(request: &Request, report: &mut Report<'_>) -> Result<(), Diagnostic> {
    use model_workbench::satisfiability::{STRUCTURAL_PROOF_BYTE_LIMIT, compile};

    let mut digest = None;
    let document = result_json::source(&request.model, Some(&mut digest));
    report.source_sha256 = digest.map(Into::into);
    let document = document?;
    let proof = crate::files::read(
        &request.proof,
        STRUCTURAL_PROOF_BYTE_LIMIT,
        DiagnosticKind::Cutoff,
    )?;
    report.proof_sha256 = Some(result_json::sha256(&proof).into());
    let formula = compile(&document, &request.scenario, &request.property)?;
    let checked = formula.replay_proof(&proof, report.phase, request.work_limit)?;
    report.work = Some(WorkUnits(checked.used));
    report.status = Status::Verified;
    Ok(())
}

#[cfg(not(feature = "owned-structural-solver"))]
fn replay(request: &Request, _report: &mut Report<'_>) -> Result<(), Diagnostic> {
    let _ = (&request.model, &request.proof);
    Err(Diagnostic {
        kind: DiagnosticKind::Unsupported,
        message: "replay-proof requires a CLI build with the owned-structural-solver feature"
            .into(),
        span: None,
    })
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;

    use super::*;

    const ARGS: &[&str] = &[
        "replay-proof",
        "model file",
        "proof file",
        "--scenario",
        "S",
        "--property",
        "P",
    ];

    #[test]
    fn phases_map_to_the_existing_proof_protocol() {
        for (name, expected) in [
            ("target", StructuralProofPhase::Target),
            ("facts", StructuralProofPhase::Facts),
        ] {
            let request = Request::try_parse_from([ARGS, &["--phase", name]].concat()).unwrap();
            assert_eq!(request.model, PathBuf::from("model file"));
            assert_eq!(request.proof, PathBuf::from("proof file"));
            assert_eq!(StructuralProofPhase::from(request.phase), expected);
            assert_eq!(request.work_limit, DEFAULT_WORK_LIMIT);
            assert!(!request.json);
        }
        for (values, expected) in [
            (&[][..], ErrorKind::MissingRequiredArgument),
            (&["--phase", "other"], ErrorKind::InvalidValue),
            (
                &["--phase", "target", "--phase", "facts"],
                ErrorKind::ArgumentConflict,
            ),
        ] {
            let error = Request::try_parse_from([ARGS, values].concat())
                .err()
                .unwrap();
            assert_eq!(error.kind(), expected);
        }
    }
}
