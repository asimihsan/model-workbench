use std::{ffi::OsString, io::Write, num::NonZeroUsize, path::PathBuf};

use model_workbench::{
    Diagnostic, DiagnosticKind, EventParameterSweep, EventSwitch, FaultActivation, Instance,
    MAX_SENSITIVITY_JOBS, Outcome, QualityFinding, RuleInteraction, RuleSensitivityCell,
    RuleSensitivityEvidence, RuleSensitivityExecution, RuleSensitivityOptions, RuleSettingIdentity,
    SelectionInfo, WorkUnits, compare_effect_suppressions, compare_event_parameter,
    compare_event_subsets, compare_rule_sensitivity_with_jobs, compare_rule_subsets_with_jobs,
    recreate_rule_setting, sweep_rule_parameter_with_jobs,
};
use model_workbench_protocol::event_subsets::{
    EventComparison, EventParameterSummary, EventSummary,
};
use model_workbench_protocol::rule_subsets::SubsetSummary;
use model_workbench_protocol::sensitivity::RuleRemovalComparison;
use serde::Serialize;

mod explain;
mod subsets;
mod text;

use crate::{args, files, output_error};

pub(crate) struct Request {
    model: PathBuf,
    scenarios: Vec<String>,
    properties: Vec<String>,
    activations: Vec<String>,
    experiment: Experiment,
    limits: RuleSensitivityOptions,
    jobs: NonZeroUsize,
    trace_dir: Option<PathBuf>,
    json: bool,
    progress: bool,
}

enum Experiment {
    Effects,
    Events {
        switches: Vec<EventSwitch>,
        legacy: bool,
        sweep: Option<Sweep>,
    },
    Rules {
        names: String,
        legacy: bool,
    },
    Subsets(String),
    Sweep(Sweep),
}

struct Sweep {
    constant: String,
    values: Vec<String>,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let (mut rules, mut total, mut cell, mut trace_dir) = (None, None, None, None);
    let mut events = None;
    let mut effects = false;
    let mut parameter = None;
    let mut values = Vec::new();
    let mut jobs = None;
    let mut scenarios = Vec::new();
    let mut pairs = false;
    let mut subsets = false;
    let mut properties = Vec::new();
    let mut activations = Vec::new();
    let mut json = false;
    let mut progress = false;
    let mut legacy = false;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--scenario") => scenarios.push(args::text(&mut args, "--scenario")?),
            Some("--pairs") if !pairs => pairs = true,
            Some("--subsets") if !subsets => subsets = true,
            Some("--property") => properties.push(args::text(&mut args, "--property")?),
            Some("--activation-invariant") => {
                activations.push(args::text(&mut args, "--activation-invariant")?);
            }
            Some("--events") if events.is_none() => {
                events = Some(args::text(&mut args, "--events")?)
            }
            Some("--mutate-effects") if !effects => effects = true,
            Some("--rules") if rules.is_none() => rules = Some(args::text(&mut args, "--rules")?),
            Some("--sweep") if parameter.is_none() => {
                parameter = Some(args::text(&mut args, "--sweep")?)
            }
            Some("--value") => values.push(args::text(&mut args, "--value")?),
            Some("--jobs") if jobs.is_none() => {
                jobs = Some(
                    args::text(&mut args, "--jobs")?
                        .parse::<NonZeroUsize>()
                        .ok()
                        .filter(|count| count.get() <= MAX_SENSITIVITY_JOBS)
                        .ok_or_else(|| {
                            args::input(format!(
                                "--jobs requires an integer from 1 to {MAX_SENSITIVITY_JOBS}"
                            ))
                        })?,
                );
            }
            Some("--trace-dir") if trace_dir.is_none() => {
                trace_dir = Some(args::required(&mut args, "--trace-dir")?.into());
            }
            Some("--work-limit") if total.is_none() => {
                total = Some(parse_limit(&mut args, "--work-limit")?);
            }
            Some("--cell-work-limit") if cell.is_none() => {
                cell = Some(parse_limit(&mut args, "--cell-work-limit")?);
            }
            Some("--progress") if !progress => progress = true,
            Some("--json" | "--json-v1") if !json => {
                json = true;
                legacy = flag == "--json-v1";
            }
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
    if subsets && (rules.is_none() || pairs || parameter.is_some() || legacy || !values.is_empty())
    {
        return Err(args::input(
            "--subsets requires --rules and cannot use --pairs, --sweep, --value, or --json-v1",
        ));
    }
    let experiment = if effects {
        if events.is_some()
            || rules.is_some()
            || parameter.is_some()
            || pairs
            || subsets
            || legacy
            || !values.is_empty()
            || !activations.is_empty()
        {
            return Err(args::input(
                "--mutate-effects requires its own experiment without rule, event, sweep, activation, or legacy JSON options",
            ));
        }
        Experiment::Effects
    } else if let Some(events) = events {
        if rules.is_some() || pairs || subsets {
            return Err(args::input(
                "--events cannot use --rules, --pairs, or --subsets",
            ));
        }
        let sweep = match parameter {
            Some(constant) if !legacy && !values.is_empty() => Some(Sweep { constant, values }),
            Some(_) => {
                return Err(args::input(
                    "an event sweep requires one or more --value flags and the current JSON format",
                ));
            }
            None if !values.is_empty() => return Err(args::input("--value requires --sweep")),
            None => None,
        };
        let switches = events
            .split(',')
            .map(|item| {
                let (name, value) = item.split_once('=').unwrap_or((item, "true"));
                let enabled_when = value.trim().parse::<bool>().map_err(|_| {
                    args::input("use --events NAME,OTHER=false with Boolean bindings")
                })?;
                Ok(EventSwitch {
                    name: name.trim().into(),
                    enabled_when,
                })
            })
            .collect::<Result<_, Diagnostic>>()?;
        Experiment::Events {
            switches,
            legacy,
            sweep,
        }
    } else {
        match (rules, parameter) {
            (Some(rules), None) if subsets => Experiment::Subsets(rules),
            (Some(names), None) if values.is_empty() => Experiment::Rules { names, legacy },
            (None, Some(constant)) if !pairs && !legacy && !values.is_empty() => {
                Experiment::Sweep(Sweep { constant, values })
            }
            (_, Some(_)) => {
                return Err(args::input(
                    "--sweep requires one or more --value flags and cannot use --rules, --pairs, or --json-v1",
                ));
            }
            _ if !values.is_empty() => return Err(args::input("--value requires --sweep")),
            _ => {
                return Err(args::input(
                    "sensitivity requires --rules, --events, --sweep or --mutate-effects",
                ));
            }
        }
    };
    let defaults = RuleSensitivityOptions::default();
    Ok(Request {
        model,
        scenarios,
        experiment,
        properties,
        activations,
        limits: RuleSensitivityOptions {
            total_work_limit: total.unwrap_or(defaults.total_work_limit),
            cell_work_limit: cell.unwrap_or(defaults.cell_work_limit),
            pairs,
        },
        jobs: jobs.unwrap_or(NonZeroUsize::MIN),
        trace_dir,
        json,
        progress,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    subsets: Option<&'a SubsetSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    events: Option<&'a EventSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event_comparisons: Option<&'a [EventComparison]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event_parameter: Option<&'a EventParameterSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rule_removals: Option<&'a [RuleRemovalComparison]>,
}

#[derive(Serialize)]
struct Row<'a> {
    identity: &'a RuleSettingIdentity,
    #[serde(skip_serializing_if = "Option::is_none")]
    effective: Option<&'a Instance>,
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
    interaction: Option<RuleInteraction>,
    trigger: Trigger,
    #[serde(skip_serializing_if = "Option::is_none")]
    fault_activation: Option<FaultActivation>,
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
        artifact_error: Option<String>,
    },
    Incomplete {
        diagnostic: DiagnosticKind,
        reserved_work: WorkUnits,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Trigger {
    NotApplicable,
    Observed,
    Absent,
    Unknown,
}

fn trigger(cell: &RuleSensitivityCell) -> Trigger {
    use model_workbench::TriggerCoverage;

    let Some(check) = &cell.check else {
        return Trigger::Unknown;
    };
    match check.trigger_finding() {
        QualityFinding::TriggerPresent => Trigger::Observed,
        QualityFinding::TriggerAbsent => Trigger::Absent,
        _ if check.trigger_coverage == TriggerCoverage::NotApplicable => Trigger::NotApplicable,
        _ => Trigger::Unknown,
    }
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
    if request.progress {
        model_workbench::with_rule_sensitivity_progress(report_progress, || execute(out, request))
    } else {
        execute(out, request)
    }
}

fn execute(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let document = files::source(&request.model)?;
    if let Some(directory) = &request.trace_dir {
        files::prepare_trace_directory(directory)?;
    }
    let properties: Vec<_> = request.properties.iter().map(String::as_str).collect();
    let scenarios: Vec<_> = request.scenarios.iter().map(String::as_str).collect();
    let activations: Vec<_> = request.activations.iter().map(String::as_str).collect();
    let execution = RuleSensitivityExecution {
        limits: request.limits,
        jobs: request.jobs,
    };
    let mut events = None;
    let mut event_comparisons = None;
    let mut event_parameter = None;
    let mut rule_removals = None;
    let (checked, schema, summary) = match &request.experiment {
        Experiment::Effects => (
            compare_effect_suppressions(&document, &scenarios, &properties, execution)?,
            "model-workbench/effect-sensitivity/v1",
            None,
        ),
        Experiment::Events {
            switches,
            legacy,
            sweep,
        } => {
            let result = if let Some(Sweep { constant, values }) = sweep {
                let values: Vec<_> = values.iter().map(String::as_str).collect();
                compare_event_parameter(
                    &document,
                    &scenarios,
                    &properties,
                    &activations,
                    switches,
                    EventParameterSweep {
                        name: constant,
                        values: &values,
                    },
                    execution,
                )
            } else {
                compare_event_subsets(
                    &document,
                    &scenarios,
                    &properties,
                    &activations,
                    switches,
                    execution,
                )
            }?;
            events = Some(result.summary);
            event_parameter = result.parameter;
            let schema = if *legacy {
                "model-workbench/event-sensitivity/v1"
            } else {
                event_comparisons = Some(result.comparisons);
                "model-workbench/event-sensitivity/v2"
            };
            (result.checked, schema, None)
        }
        Experiment::Subsets(rules) => {
            let rules: Vec<_> = rules.split(',').map(str::trim).collect();
            let result = compare_rule_subsets_with_jobs(
                &document,
                &scenarios,
                &properties,
                &activations,
                &rules,
                execution,
            )?;
            (
                result.checked,
                "model-workbench/rule-sensitivity/v3",
                Some(result.summary),
            )
        }
        Experiment::Rules { names, legacy } => {
            let rules: Vec<_> = names.split(',').map(str::trim).collect();
            let checked = compare_rule_sensitivity_with_jobs(
                &document,
                &scenarios,
                &properties,
                &activations,
                &rules,
                execution,
            )?;
            let schema = if *legacy {
                "model-workbench/rule-sensitivity/v1"
            } else {
                rule_removals = Some(
                    checked
                        .rule_removals()
                        .ok_or_else(|| args::input("inconsistent rule removal comparison"))?,
                );
                "model-workbench/rule-sensitivity/v4"
            };
            (checked, schema, None)
        }
        Experiment::Sweep(Sweep { constant, values }) => {
            let values: Vec<_> = values.iter().map(String::as_str).collect();
            (
                sweep_rule_parameter_with_jobs(
                    &document,
                    &scenarios,
                    &properties,
                    &activations,
                    constant,
                    &values,
                    execution,
                )?,
                "model-workbench/rule-sensitivity/v2",
                None,
            )
        }
    };
    let mut report = Report {
        schema,
        work_limit: WorkUnits(request.limits.total_work_limit),
        cell_work_limit: WorkUnits(request.limits.cell_work_limit),
        charged_work: WorkUnits(checked.charged_work),
        rows: Vec::with_capacity(checked.rows.len()),
        subsets: summary.as_ref(),
        events: events.as_ref(),
        event_comparisons: event_comparisons.as_deref(),
        event_parameter: event_parameter.as_ref(),
        rule_removals: rule_removals.as_deref(),
    };
    let mut tally = crate::exit::Tally::default();
    for (row_index, row) in checked.rows.iter().enumerate() {
        let mut cells = Vec::with_capacity(row.cells.len());
        let mut model_file = None;
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let (status, selection, diagnostic) = result(cell);
            match status {
                Status::Holds if cell.activation.is_none() => tally.passed += 1,
                Status::Violation if cell.activation.is_none() => tally.failed += 1,
                Status::Holds | Status::Violation => {}
                Status::Cutoff | Status::Unstarted => tally.cutoff += 1,
                Status::NoAdmissibleConfiguration | Status::Error => tally.errors += 1,
            }
            let evidence = match &cell.evidence {
                RuleSensitivityEvidence::NotApplicable => Evidence::NotApplicable,
                RuleSensitivityEvidence::Verified { trace, work } => {
                    let (mut trace_file, mut artifact_error) = (None, None);
                    if let Some(dir) = &request.trace_dir {
                        let model = model_file.get_or_insert_with(|| {
                            let derived = recreate_rule_setting(&document, &row.identity)?;
                            let name = format!("{row_index:03}.model");
                            files::publish(&dir.join(&name), derived.source.as_bytes())?;
                            Ok::<_, Diagnostic>(name)
                        });
                        match model {
                            Ok(_) => {
                                let name = format!("{row_index:03}-{cell_index:03}.trace.json");
                                match files::publish(&dir.join(&name), trace) {
                                    Ok(()) => trace_file = Some(name),
                                    Err(error) => artifact_error = Some(error.to_string()),
                                }
                            }
                            Err(error) => artifact_error = Some(error.to_string()),
                        }
                    }
                    if artifact_error.is_some() {
                        tally.errors += 1;
                    }
                    Evidence::Verified {
                        trace_sha256: crate::result_json::sha256(trace),
                        work: WorkUnits(*work),
                        model_file: model_file
                            .as_ref()
                            .and_then(|file| file.as_ref().ok())
                            .cloned(),
                        trace_file,
                        artifact_error,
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
                interaction: cell.interaction,
                trigger: trigger(cell),
                fault_activation: cell.activation,
            });
        }
        report.rows.push(Row {
            identity: &row.identity,
            effective: row.effective.as_ref(),
            cells,
        });
    }

    if request.json {
        serde_json::to_writer(&mut *out, &report)
            .map_err(|error| args::input(format!("could not write sensitivity report: {error}")))?;
        writeln!(out).map_err(output_error)?;
    } else {
        text::write(out, &report, request.trace_dir.as_deref())?;
    }
    Ok(tally.code())
}

fn report_progress(progress: model_workbench::RuleSensitivityProgress) {
    // A closed progress sink must not change the check or its exit status.
    let _ = writeln!(
        std::io::stderr().lock(),
        "sensitivity progress: processed={}/{} completed={} verified_replays={} work={}",
        progress.processed_cells,
        progress.planned_cells,
        progress.completed_checks,
        progress.verified_replays,
        progress.charged_work,
    );
}
