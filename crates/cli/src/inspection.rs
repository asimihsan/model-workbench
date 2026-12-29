use std::{ffi::OsString, io, io::Write, path::PathBuf};

use model_workbench::{Diagnostic, DiagnosticKind, inspect_property, inspect_property_influence};
use model_workbench_protocol::property_influence::{Action, Influence, Reads};
use model_workbench_protocol::property_observations::{
    Access, ExpressionRole, Observation, Origin, Report, TypeInventory,
};

use crate::{args, files, output_error};

#[cfg(feature = "behavioral-reduction-study")]
mod search;

enum Mode {
    Reads,
    Influence,
    #[cfg(feature = "behavioral-reduction-study")]
    Search {
        classes: Vec<(String, Vec<String>)>,
        analysis_work_limit: Option<u64>,
    },
}

pub(crate) struct Request {
    model: PathBuf,
    scenario: String,
    property: String,
    allowance: u64,
    json: bool,
    mode: Mode,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let (mut scenario, mut property, mut allowance, mut json) = (None, None, None, false);
    let mut influence = false;
    #[cfg(feature = "behavioral-reduction-study")]
    let (mut explain, mut classes, mut analysis_work_limit) = (false, Vec::new(), None);
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--scenario") if scenario.is_none() => {
                scenario = Some(args::text(&mut args, "--scenario")?)
            }
            Some("--property") if property.is_none() => {
                property = Some(args::text(&mut args, "--property")?)
            }
            Some("--json") if !json => json = true,
            Some("--influence") if !influence => influence = true,
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--explain-search") if !explain => explain = true,
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--symmetry-class") => {
                classes.push(crate::check::reduced::class(&args::text(
                    &mut args,
                    "--symmetry-class",
                )?)?);
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--analysis-work-limit") if analysis_work_limit.is_none() => {
                analysis_work_limit = Some(
                    args::text(&mut args, "--analysis-work-limit")?
                        .parse()
                        .map_err(|_| {
                            args::input("--analysis-work-limit requires an unsigned integer")
                        })?,
                );
            }
            #[cfg(not(feature = "behavioral-reduction-study"))]
            Some("--explain-search" | "--symmetry-class" | "--analysis-work-limit") => {
                return Err(args::input(
                    "this CLI was built without certified safety reduction support",
                ));
            }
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
    #[cfg(feature = "behavioral-reduction-study")]
    {
        if explain && influence {
            return Err(args::input(
                "--explain-search cannot be combined with --influence",
            ));
        }
        if analysis_work_limit.is_some() && !explain {
            return Err(args::input(
                "--analysis-work-limit requires --explain-search",
            ));
        }
        if !classes.is_empty() && !explain {
            return Err(args::input(
                "--symmetry-class requires --explain-search with inspect-property",
            ));
        }
    }
    let mode = if influence {
        Mode::Influence
    } else {
        Mode::Reads
    };
    #[cfg(feature = "behavioral-reduction-study")]
    let (mode, default_limit) = if explain {
        (
            Mode::Search {
                classes,
                analysis_work_limit,
            },
            model_workbench::DEFAULT_WORK_LIMIT,
        )
    } else {
        (mode, 100_000)
    };
    #[cfg(not(feature = "behavioral-reduction-study"))]
    let default_limit = 100_000;
    Ok(Request {
        model,
        scenario: scenario.ok_or_else(|| args::input("missing --scenario"))?,
        property: property.ok_or_else(|| args::input("missing --property"))?,
        allowance: allowance.unwrap_or(default_limit),
        json,
        mode,
    })
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    #[cfg(feature = "behavioral-reduction-study")]
    if let Mode::Search {
        classes,
        analysis_work_limit,
    } = &request.mode
    {
        return search::run(out, &request, classes, *analysis_work_limit);
    }
    let document = files::source(&request.model)?;
    if matches!(request.mode, Mode::Influence) {
        let report = inspect_property_influence(
            &document,
            &request.scenario,
            &request.property,
            request.allowance,
        )?;
        if request.json {
            write_json(out, &report)?;
        } else {
            render(out, &report.observations, Some(&report.influence)).map_err(output_error)?;
            writeln!(
                out,
                "Influence work {} of {}",
                report.analysis_work.0, report.analysis_work_limit.0
            )
            .map_err(output_error)?;
        }
        let status = observation_status(&report.observations);
        if status != 0 {
            return Ok(status);
        }
        return Ok(match report.influence {
            Influence::Known { .. } => 0,
            Influence::Unknown {
                diagnostic: DiagnosticKind::Cutoff,
                ..
            } => 3,
            Influence::Unknown { .. } => 2,
        });
    }
    let report = inspect_property(
        &document,
        &request.scenario,
        &request.property,
        request.allowance,
    )?;
    if request.json {
        write_json(out, &report)?;
    } else {
        render(out, &report, None).map_err(output_error)?;
    }
    Ok(observation_status(&report))
}

fn write_json(out: &mut impl Write, report: &impl serde::Serialize) -> Result<(), Diagnostic> {
    serde_json::to_writer(&mut *out, report).map_err(|error| output_error(error.into()))?;
    writeln!(out).map_err(output_error)
}

fn observation_status(report: &Report) -> u8 {
    let mut cutoff = matches!(report.types, TypeInventory::Unknown { .. });
    for section in &report.sections {
        match &section.observation {
            Observation::Unknown {
                diagnostic: DiagnosticKind::Cutoff,
                ..
            } => cutoff = true,
            Observation::Unknown { .. } => return 2,
            Observation::Known { .. } => {}
        }
    }
    if cutoff { 3 } else { 0 }
}

fn render(out: &mut impl Write, report: &Report, influence: Option<&Influence>) -> io::Result<()> {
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
    if let Some(influence) = influence {
        render_influence(out, influence)?;
    } else {
        writeln!(out, "Upstream influence: unknown")?;
    }
    writeln!(
        out,
        "Expression work {} of {}",
        report.expression_work.0, report.expression_work_limit.0
    )
}

fn render_influence(out: &mut impl Write, influence: &Influence) -> io::Result<()> {
    let (upstream_state, initializer, facts, actions) = match influence {
        Influence::Known {
            upstream_state,
            initializer,
            facts,
            actions,
        } => (upstream_state, initializer, facts, actions),
        Influence::Unknown { message, .. } => {
            return writeln!(out, "Upstream influence unknown ({message})");
        }
    };
    writeln!(out, "Possible upstream inputs")?;
    if !upstream_state.is_empty() {
        writeln!(out, "  State {}", upstream_state.join(", "))?;
    }
    render_reads(out, "Initializer", initializer)?;
    for (index, fact) in facts.iter().enumerate() {
        render_reads(out, &format!("Fact {}", index + 1), fact)?;
    }
    for action in actions {
        match action {
            Action::Update {
                name,
                guard,
                writes,
            } => {
                writeln!(out, "  Action {name}")?;
                render_reads(out, "Guard", guard)?;
                for write in writes {
                    render_reads(out, &format!("Writes {}", write.target), &write.reads)?;
                }
            }
            Action::Relation { name, predicate } => {
                render_reads(out, &format!("Relation {name}"), predicate)?;
            }
        }
    }
    Ok(())
}

fn render_reads(out: &mut impl Write, label: &str, reads: &Reads) -> io::Result<()> {
    if reads.constants.is_empty() && reads.current.is_empty() && reads.next.is_empty() {
        return writeln!(out, "  {label} reads no model bindings");
    }
    writeln!(out, "  {label}")?;
    for (phase, names) in [
        ("constants", &reads.constants),
        ("current state", &reads.current),
        ("next state", &reads.next),
    ] {
        if !names.is_empty() {
            writeln!(out, "    {phase} {}", names.join(", "))?;
        }
    }
    Ok(())
}
