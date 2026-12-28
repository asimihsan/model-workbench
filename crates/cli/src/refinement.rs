use std::{ffi::OsString, io::Write, path::PathBuf};

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, RefinementEvidence, RefinementMapping,
    RefinementObligation, RefinementSelection, check_refinement, replay_refinement,
};
use serde::Deserialize;

use crate::{args, files, output_error};

const MAPPING_BYTE_LIMIT: usize = 128 * 1024;

pub(crate) struct Request {
    concrete: PathBuf,
    abstraction: PathBuf,
    mapping: PathBuf,
    scenario: String,
    property: String,
    abstract_scenario: String,
    abstract_property: String,
    work_limit: u64,
    evidence_dir: Option<PathBuf>,
    json: bool,
}

pub(crate) struct ReplayRequest {
    concrete: PathBuf,
    abstraction: PathBuf,
    evidence: PathBuf,
    work_limit: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum MappingSchema {
    #[serde(rename = "model-workbench/refinement-mapping/v1")]
    V1,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MappingDocument {
    #[serde(rename = "schema")]
    _schema: MappingSchema,
    mapping: RefinementMapping,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let concrete = args::required(&mut args, "CONCRETE")?.into();
    let abstraction = args::required(&mut args, "ABSTRACT")?.into();
    let mapping = args::required(&mut args, "MAPPING")?.into();
    let (mut scenario, mut property, mut abstract_scenario, mut abstract_property) =
        (None, None, None, None);
    let (mut work_limit, mut evidence_dir, mut json) = (None, None, false);
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--scenario") if scenario.is_none() => {
                scenario = Some(args::text(&mut args, "--scenario")?)
            }
            Some("--property") if property.is_none() => {
                property = Some(args::text(&mut args, "--property")?)
            }
            Some("--abstract-scenario") if abstract_scenario.is_none() => {
                abstract_scenario = Some(args::text(&mut args, "--abstract-scenario")?)
            }
            Some("--abstract-property") if abstract_property.is_none() => {
                abstract_property = Some(args::text(&mut args, "--abstract-property")?)
            }
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(parse_limit(&mut args)?)
            }
            Some("--evidence-dir") if evidence_dir.is_none() => {
                evidence_dir = Some(args::required(&mut args, "--evidence-dir")?.into())
            }
            Some("--json" | "--json-v1") if !json => json = true,
            _ => {
                return Err(args::input(format!(
                    "unknown or repeated refinement option {flag:?}"
                )));
            }
        }
    }
    Ok(Request {
        concrete,
        abstraction,
        mapping,
        scenario: scenario.ok_or_else(|| args::input("missing --scenario"))?,
        property: property.ok_or_else(|| args::input("missing --property"))?,
        abstract_scenario: abstract_scenario
            .ok_or_else(|| args::input("missing --abstract-scenario"))?,
        abstract_property: abstract_property
            .ok_or_else(|| args::input("missing --abstract-property"))?,
        work_limit: work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        evidence_dir,
        json,
    })
}

pub(crate) fn parse_replay(
    mut args: impl Iterator<Item = OsString>,
) -> Result<ReplayRequest, Diagnostic> {
    let concrete = args::required(&mut args, "CONCRETE")?.into();
    let abstraction = args::required(&mut args, "ABSTRACT")?.into();
    let evidence = args::required(&mut args, "EVIDENCE")?.into();
    let work_limit = match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
        None => DEFAULT_WORK_LIMIT,
        Some("--work-limit") => parse_limit(&mut args)?,
        _ => return Err(args::input("replay-refinement accepts --work-limit")),
    };
    if args.next().is_some() {
        return Err(args::input("unexpected extra replay-refinement argument"));
    }
    Ok(ReplayRequest {
        concrete,
        abstraction,
        evidence,
        work_limit,
    })
}

fn parse_limit(args: &mut impl Iterator<Item = OsString>) -> Result<u64, Diagnostic> {
    args::text(args, "--work-limit")?
        .parse()
        .map_err(|_| args::input("--work-limit requires an unsigned integer"))
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let concrete = files::source(&request.concrete)?;
    let abstraction = files::source(&request.abstraction)?;
    let bytes = files::read(&request.mapping, MAPPING_BYTE_LIMIT, DiagnosticKind::Input)?;
    let mapping: MappingDocument = serde_json::from_slice(&bytes)
        .map_err(|error| args::input(format!("invalid refinement mapping: {error}")))?;
    let result = check_refinement(
        RefinementSelection {
            document: &concrete,
            scenario: &request.scenario,
            property: &request.property,
        },
        RefinementSelection {
            document: &abstraction,
            scenario: &request.abstract_scenario,
            property: &request.abstract_property,
        },
        &mapping.mapping,
        request.work_limit,
    )?;
    if request.json {
        serde_json::to_writer(&mut *out, &result)
            .map_err(|error| args::input(format!("could not write refinement report: {error}")))?;
        writeln!(out).map_err(output_error)?;
    } else {
        let verdict = if result.rejects() {
            "Rejected"
        } else {
            "Obligations satisfied"
        };
        writeln!(
            out,
            "{verdict} across {} states and {} named edges",
            result.states.0, result.named_edges.0
        )
        .map_err(output_error)?;
        writeln!(
            out,
            "Initial failures {}\nUnmatched named edges {}\nSafety transfer failures {}\nWork {}",
            result.initial.count.0,
            result.transitions.count.0,
            result.safety.count.0,
            result.work.0,
        )
        .map_err(output_error)?;
    }
    if let Some(dir) = &request.evidence_dir {
        for (obligation, name) in [
            (RefinementObligation::Initial, "initial.refinement.json"),
            (
                RefinementObligation::Transition,
                "transition.refinement.json",
            ),
            (RefinementObligation::Safety, "safety.refinement.json"),
        ] {
            if let Some(evidence) = result.evidence(obligation) {
                let bytes = serde_json::to_vec(&evidence).map_err(|error| {
                    args::input(format!("could not encode refinement evidence: {error}"))
                })?;
                if bytes.len() > model_workbench::TRACE_BYTE_LIMIT {
                    return Err(Diagnostic {
                        kind: DiagnosticKind::Cutoff,
                        message: "refinement evidence exceeds the trace size limit".to_owned(),
                        span: None,
                    });
                }
                files::publish(&dir.join(name), &bytes)?;
            }
        }
    }
    Ok(u8::from(result.rejects()))
}

pub(crate) fn run_replay(out: &mut impl Write, request: ReplayRequest) -> Result<u8, Diagnostic> {
    let concrete = files::source(&request.concrete)?;
    let abstraction = files::source(&request.abstraction)?;
    let bytes = files::trace(&request.evidence)?;
    let evidence: RefinementEvidence = serde_json::from_slice(&bytes)
        .map_err(|error| args::input(format!("invalid refinement evidence: {error}")))?;
    let work = replay_refinement(&concrete, &abstraction, &evidence, request.work_limit)?;
    writeln!(
        out,
        "Verified {:?} failure after {} steps, work {work}",
        evidence.obligation,
        evidence.prefix.steps.len()
    )
    .map_err(output_error)?;
    Ok(0)
}
