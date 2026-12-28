use std::{ffi::OsString, io::Write, path::PathBuf};

use model_workbench::{
    Diagnostic, DiagnosticKind, Outcome, RuleSensitivityCell, RuleSensitivityEvidence,
    RuleSensitivityOptions, RuleSettingIdentity, SelectionInfo, WorkUnits, check_rule_sensitivity,
    derive_rule_setting,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{args, files, output_error};

pub(crate) struct Request {
    model: PathBuf,
    scenario: String,
    properties: Vec<String>,
    rules: String,
    limits: RuleSensitivityOptions,
    trace_dir: Option<PathBuf>,
    json: bool,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let (mut scenario, mut rules, mut total, mut cell, mut trace_dir) =
        (None, None, None, None, None);
    let mut properties = Vec::new();
    let mut json = false;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--scenario") if scenario.is_none() => {
                scenario = Some(args::text(&mut args, "--scenario")?);
            }
            Some("--property") => properties.push(args::text(&mut args, "--property")?),
            Some("--rules") if rules.is_none() => rules = Some(args::text(&mut args, "--rules")?),
            Some("--trace-dir") if trace_dir.is_none() => {
                trace_dir = Some(args::required(&mut args, "--trace-dir")?.into());
            }
            Some("--work-limit") if total.is_none() => {
                total = Some(parse_limit(&mut args, "--work-limit")?);
            }
            Some("--cell-work-limit") if cell.is_none() => {
                cell = Some(parse_limit(&mut args, "--cell-work-limit")?);
            }
            Some("--json" | "--json-v1") if !json => json = true,
            _ => {
                return Err(args::input(format!(
                    "unknown or repeated sensitivity option {flag:?}"
                )));
            }
        }
    }
    if properties.is_empty() {
        return Err(args::input("sensitivity requires at least one --property"));
    }
    let defaults = RuleSensitivityOptions::default();
    Ok(Request {
        model,
        scenario: scenario.ok_or_else(|| args::input("missing --scenario"))?,
        rules: rules.ok_or_else(|| args::input("missing --rules"))?,
        properties,
        limits: RuleSensitivityOptions {
            total_work_limit: total.unwrap_or(defaults.total_work_limit),
            cell_work_limit: cell.unwrap_or(defaults.cell_work_limit),
        },
        trace_dir,
        json,
    })
}

fn parse_limit(args: &mut impl Iterator<Item = OsString>, flag: &str) -> Result<u64, Diagnostic> {
    args::text(args, flag)?
        .parse()
        .map_err(|_| args::input(format!("{flag} requires an unsigned integer")))
}

#[derive(Serialize)]
struct Report<'a> {
    schema: &'static str,
    work_limit: WorkUnits,
    cell_work_limit: WorkUnits,
    charged_work: WorkUnits,
    rows: Vec<Row<'a>>,
}

#[derive(Serialize)]
struct Row<'a> {
    identity: &'a RuleSettingIdentity,
    cells: Vec<Cell<'a>>,
}

#[derive(Serialize)]
struct Cell<'a> {
    property: &'a str,
    status: Status,
    selection: Option<&'a SelectionInfo>,
    diagnostic: Option<DiagnosticKind>,
    work: Option<WorkUnits>,
    evidence: Evidence,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Holds,
    Violation,
    Cutoff,
    Unstarted,
    NoAdmissibleConfiguration,
    Error,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Holds => "Holds",
            Self::Violation => "Violation",
            Self::Cutoff => "Cutoff",
            Self::Unstarted => "Unstarted",
            Self::NoAdmissibleConfiguration => "No admissible configuration",
            Self::Error => "Error",
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Evidence {
    NotApplicable,
    Verified {
        trace_sha256: String,
        work: WorkUnits,
        model_file: Option<String>,
        trace_file: Option<String>,
    },
    Incomplete {
        diagnostic: DiagnosticKind,
        reserved_work: WorkUnits,
    },
}

fn result(cell: &RuleSensitivityCell) -> (Status, Option<&SelectionInfo>, Option<DiagnosticKind>) {
    match cell.check.as_ref().map(|check| &check.result) {
        None => (Status::Unstarted, None, None),
        Some(Ok(result)) => {
            let status = match result.outcome {
                Outcome::Holds => Status::Holds,
                Outcome::Violation => Status::Violation,
                Outcome::Cutoff => Status::Cutoff,
                _ => Status::Error,
            };
            (status, Some(&result.selection), None)
        }
        Some(Err(error)) => {
            let status = match error.kind {
                DiagnosticKind::NoInstance => Status::NoAdmissibleConfiguration,
                DiagnosticKind::Cutoff => Status::Cutoff,
                _ => Status::Error,
            };
            (status, None, Some(error.kind))
        }
    }
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let document = files::source(&request.model)?;
    let properties: Vec<_> = request.properties.iter().map(String::as_str).collect();
    let rules: Vec<_> = request.rules.split(',').map(str::trim).collect();
    let checked = check_rule_sensitivity(
        &document,
        &request.scenario,
        &properties,
        &rules,
        request.limits,
    )?;
    let mut report = Report {
        schema: "model-workbench/rule-sensitivity/v1",
        work_limit: WorkUnits(request.limits.total_work_limit),
        cell_work_limit: WorkUnits(request.limits.cell_work_limit),
        charged_work: WorkUnits(checked.charged_work),
        rows: Vec::with_capacity(checked.rows.len()),
    };
    let mut tally = crate::exit::Tally::default();
    for (row_index, row) in checked.rows.iter().enumerate() {
        let mut cells = Vec::with_capacity(row.cells.len());
        let mut model_file = None;
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let (status, selection, diagnostic) = result(cell);
            match status {
                Status::Holds => tally.passed += 1,
                Status::Violation => tally.failed += 1,
                Status::Cutoff | Status::Unstarted => tally.cutoff += 1,
                Status::NoAdmissibleConfiguration | Status::Error => tally.errors += 1,
            }
            let evidence = match &cell.evidence {
                RuleSensitivityEvidence::NotApplicable => Evidence::NotApplicable,
                RuleSensitivityEvidence::Verified { trace, work } => {
                    let mut trace_file = None;
                    if let Some(dir) = &request.trace_dir {
                        if model_file.is_none() {
                            let removed: Vec<_> =
                                row.identity.removed.iter().map(String::as_str).collect();
                            let derived = derive_rule_setting(
                                &document,
                                &request.scenario,
                                &properties,
                                &removed,
                            )?;
                            let name = format!("{row_index:03}.model");
                            files::publish(&dir.join(&name), derived.source.as_bytes())?;
                            model_file = Some(name);
                        }
                        let name = format!("{row_index:03}-{cell_index:03}.trace.json");
                        files::publish(&dir.join(&name), trace)?;
                        trace_file = Some(name);
                    }
                    Evidence::Verified {
                        trace_sha256: format!("{:x}", Sha256::digest(trace)),
                        work: WorkUnits(*work),
                        model_file: model_file.clone(),
                        trace_file,
                    }
                }
                RuleSensitivityEvidence::Incomplete {
                    diagnostic,
                    reserved_work,
                } => {
                    tally.cutoff += 1;
                    Evidence::Incomplete {
                        diagnostic: diagnostic.kind,
                        reserved_work: WorkUnits(*reserved_work),
                    }
                }
            };
            cells.push(Cell {
                property: &cell.property,
                status,
                selection,
                diagnostic,
                work: cell.check.as_ref().map(|check| WorkUnits(check.work)),
                evidence,
            });
        }
        report.rows.push(Row {
            identity: &row.identity,
            cells,
        });
    }

    if request.json {
        serde_json::to_writer(&mut *out, &report)
            .map_err(|error| args::input(format!("could not write sensitivity report: {error}")))?;
        writeln!(out).map_err(output_error)?;
    } else {
        text(out, &report, &request.scenario)?;
    }
    Ok(tally.code())
}

fn text(out: &mut impl Write, report: &Report<'_>, scenario: &str) -> Result<(), Diagnostic> {
    writeln!(out, "Safeguard sensitivity in {scenario}").map_err(output_error)?;
    write!(out, "Disabled").map_err(output_error)?;
    for cell in &report.rows[0].cells {
        write!(out, "\t{}", cell.property).map_err(output_error)?;
    }
    writeln!(out).map_err(output_error)?;
    for row in &report.rows {
        let removed = &row.identity.removed;
        let label = if removed.is_empty() {
            "Baseline".to_owned()
        } else {
            removed.join(", ")
        };
        write!(out, "{label}").map_err(output_error)?;
        for cell in &row.cells {
            let annotation = if matches!(cell.evidence, Evidence::Incomplete { .. }) {
                " (replay incomplete)"
            } else {
                ""
            };
            write!(out, "\t{}{}", cell.status.label(), annotation).map_err(output_error)?;
        }
        writeln!(out).map_err(output_error)?;
    }
    writeln!(
        out,
        "Charged work {} of {}",
        report.charged_work.0, report.work_limit.0
    )
    .map_err(output_error)
}
