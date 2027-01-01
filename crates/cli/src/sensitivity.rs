use std::{io::Write, num::NonZeroUsize, path::PathBuf};

use model_workbench::{
    Diagnostic, EventParameterSweep, EventSwitch, RuleSensitivityExecution, RuleSensitivityOptions,
    compare_effect_suppressions, compare_event_parameter, compare_event_subsets,
    compare_rule_sensitivity_with_jobs, compare_rule_subsets_with_jobs,
    sweep_rule_parameter_with_jobs,
};

mod arguments;
mod report;

pub(crate) use arguments::Arguments;

use crate::{args, files};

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
    report::write(
        out,
        &request,
        &document,
        &checked,
        report::Metadata {
            schema,
            subsets: summary.as_ref(),
            events: events.as_ref(),
            event_comparisons: event_comparisons.as_deref(),
            event_parameter: event_parameter.as_ref(),
            rule_removals: rule_removals.as_deref(),
        },
    )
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
