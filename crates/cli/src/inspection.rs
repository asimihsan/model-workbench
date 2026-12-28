use std::{ffi::OsString, io, io::Write, path::PathBuf};

use model_workbench::{Diagnostic, DiagnosticKind, inspect_property};
use model_workbench_protocol::property_observations::{
    Access, ExpressionRole, Observation, Origin, Report, TypeInventory,
};

use crate::{args, files, output_error};

pub(crate) struct Request {
    model: PathBuf,
    scenario: String,
    property: String,
    allowance: u64,
    json: bool,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let (mut scenario, mut property, mut allowance, mut json) = (None, None, None, false);
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--scenario") if scenario.is_none() => {
                scenario = Some(args::text(&mut args, "--scenario")?)
            }
            Some("--property") if property.is_none() => {
                property = Some(args::text(&mut args, "--property")?)
            }
            Some("--json") if !json => json = true,
            Some("--work-limit") if allowance.is_none() => {
                allowance = Some(
                    args::text(&mut args, "--work-limit")?
                        .parse()
                        .map_err(|_| args::input("--work-limit requires an unsigned integer"))?,
                );
            }
            _ => {
                return Err(args::input(format!(
                    "unknown or repeated inspect-property option {flag:?}"
                )));
            }
        }
    }
    Ok(Request {
        model,
        scenario: scenario.ok_or_else(|| args::input("missing --scenario"))?,
        property: property.ok_or_else(|| args::input("missing --property"))?,
        allowance: allowance.unwrap_or(100_000),
        json,
    })
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let document = files::source(&request.model)?;
    let report = inspect_property(
        &document,
        &request.scenario,
        &request.property,
        request.allowance,
    )?;
    if request.json {
        serde_json::to_writer(&mut *out, &report).map_err(|error| output_error(error.into()))?;
        writeln!(out).map_err(output_error)?;
    } else {
        render(out, &report).map_err(output_error)?;
    }
    let mut cutoff = matches!(report.types, TypeInventory::Unknown { .. });
    for section in report.sections {
        match section.observation {
            Observation::Unknown {
                diagnostic: DiagnosticKind::Cutoff,
                ..
            } => cutoff = true,
            Observation::Unknown { .. } => return Ok(2),
            Observation::Known { .. } => {}
        }
    }
    Ok(if cutoff { 3 } else { 0 })
}

fn render(out: &mut impl Write, report: &Report) -> io::Result<()> {
    writeln!(out, "{} in {}", report.property, report.scenario)?;
    for section in &report.sections {
        let role = match section.role {
            ExpressionRole::Property => "Property",
            ExpressionRole::Trigger => "Trigger",
            ExpressionRole::Response => "Response",
        };
        match &section.observation {
            Observation::Unknown { message, .. } => {
                writeln!(out, "{role} reads unknown: {message}")?
            }
            Observation::Known { reads } if reads.is_empty() => {
                writeln!(out, "{role} reads no model bindings")?;
            }
            Observation::Known { reads } => {
                writeln!(out, "{role} possible reads")?;
                for read in reads {
                    let access = match read.access {
                        Access::Constant => "constant",
                        Access::Current => "current state",
                        Access::Next => "next state",
                    };
                    let origin = match read.origin {
                        Origin::Direct => "direct",
                        Origin::Helper => "helper",
                    };
                    writeln!(out, "  {origin} {access}: {}", read.name)?;
                }
            }
        }
    }
    match &report.types {
        TypeInventory::Known { constants, state } => {
            for (kind, fields) in [("constant", constants), ("state", state)] {
                if fields.is_empty() {
                    continue;
                }
                writeln!(out, "Declared {kind} types")?;
                for field in fields {
                    writeln!(out, "  {}: {}", field.name, field.ty)?;
                }
            }
        }
        TypeInventory::Unknown { reason } => writeln!(out, "Declared types unknown: {reason}")?,
    }
    writeln!(out, "Upstream influence: unknown")?;
    writeln!(
        out,
        "Expression work {} of {}",
        report.expression_work.0, report.expression_work_limit.0
    )
}
