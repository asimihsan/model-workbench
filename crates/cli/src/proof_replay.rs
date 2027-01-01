use std::{ffi::OsString, io::Write, path::PathBuf};

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, WorkUnits, satisfiability::StructuralProofPhase,
};
use model_workbench_protocol::proof_replay::{Report, Schema, Status};

#[cfg(feature = "owned-structural-solver")]
use crate::result_json;
use crate::{args, check::versioned, output_error};

pub(crate) const AVAILABLE: bool = cfg!(feature = "owned-structural-solver");

pub(crate) struct Request {
    model: PathBuf,
    proof: PathBuf,
    scenario: String,
    property: String,
    phase: StructuralProofPhase,
    work_limit: u64,
    json: bool,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let proof = args::required(&mut args, "PROOF")?.into();
    let (mut scenario, mut property, mut phase, mut work_limit) = (None, None, None, None);
    let mut json = false;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--scenario") if scenario.is_none() => {
                scenario = Some(args::text(&mut args, "--scenario")?);
            }
            Some("--property") if property.is_none() => {
                property = Some(args::text(&mut args, "--property")?);
            }
            Some("--phase") if phase.is_none() => {
                phase = Some(match args::text(&mut args, "--phase")?.as_str() {
                    "target" => StructuralProofPhase::Target,
                    "facts" => StructuralProofPhase::Facts,
                    _ => return Err(args::input("--phase requires target or facts")),
                });
            }
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(
                    args::text(&mut args, "--work-limit")?
                        .parse()
                        .map_err(|_| args::input("--work-limit requires an unsigned integer"))?,
                );
            }
            Some("--json") if !json => json = true,
            _ => {
                return Err(args::input(format!(
                    "unknown or repeated proof replay option {flag:?}"
                )));
            }
        }
    }
    Ok(Request {
        model,
        proof,
        scenario: scenario.ok_or_else(|| args::input("missing --scenario"))?,
        property: property.ok_or_else(|| args::input("missing --property"))?,
        phase: phase.ok_or_else(|| args::input("missing --phase"))?,
        work_limit: work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        json,
    })
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let mut report = Report {
        schema: Schema::V1,
        engine: versioned::engine(),
        source_sha256: None,
        proof_sha256: None,
        scenario: request.scenario.as_str().into(),
        property: request.property.as_str().into(),
        phase: request.phase,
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
        let phase = match request.phase {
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
    let checked = formula.replay_proof(&proof, request.phase, request.work_limit)?;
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
