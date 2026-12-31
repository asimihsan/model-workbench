use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::PathBuf,
};

use clap::Parser;
use model_workbench::{
    CheckOptions, Diagnostic, ScenarioSelection, Value, check_scenario_selection, encode_trace,
};

use crate::{
    args,
    exit::{Status, Tally, note_failure},
    files, note, output_error, render,
};

const SCENARIO_LIMIT: usize = 64;

pub(crate) struct Request {
    model: PathBuf,
    property: String,
    scenarios: Vec<String>,
    trace_dir: Option<PathBuf>,
    options: CheckOptions,
}

#[derive(Parser)]
#[command(
    name = "compare",
    bin_name = "model-workbench compare",
    about = "Check one property across distinct scenarios in the order supplied.",
    after_long_help = concat!(
        "Prints one result per scenario and describes changes from the baseline. ",
        "An existing trace file is kept.\n\n",
        "Exit status in precedence order: 2 for an error, 1 for a failed check, ",
        "3 for a cutoff, and 0 when all checks pass.\n\n",
        "Examples:\n  model-workbench compare examples/fair-lock/fair_lock.model ",
        "--property MutualExclusion --scenario Weak --scenario Strong"
    )
)]
pub(crate) struct Arguments {
    /// Model file to check.
    #[arg(value_name = "MODEL")]
    model: PathBuf,
    /// Property to check in every scenario.
    #[arg(long, value_name = "NAME")]
    property: String,
    /// Scenario name. Repeat for 2 to 64 distinct scenarios. The first is the baseline.
    #[arg(long = "scenario", required = true, value_name = "NAME")]
    scenarios: Vec<String>,
    /// Directory for any witnesses found by the comparison.
    #[arg(long, value_name = "DIR")]
    trace_dir: Option<PathBuf>,
    #[arg(
        long,
        value_name = "N",
        help = format!("Maximum work per scenario. Defaults to {}.", model_workbench::DEFAULT_WORK_LIMIT)
    )]
    work_limit: Option<u64>,
}

impl TryFrom<Arguments> for Request {
    type Error = Diagnostic;

    fn try_from(arguments: Arguments) -> Result<Self, Diagnostic> {
        let Arguments {
            model,
            property,
            scenarios,
            trace_dir,
            work_limit,
        } = arguments;
        if !(2..=SCENARIO_LIMIT).contains(&scenarios.len()) {
            return Err(args::input(format!(
                "compare requires 2 to {SCENARIO_LIMIT} distinct --scenario values"
            )));
        }
        let mut seen = BTreeSet::new();
        for scenario in &scenarios {
            if !seen.insert(scenario) {
                return Err(args::input(format!("duplicate scenario {scenario:?}")));
            }
        }
        Ok(Self {
            model,
            property,
            scenarios,
            trace_dir,
            options: CheckOptions {
                work_limit,
                ..Default::default()
            },
        })
    }
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let document = files::source(&request.model)?;
    if let Some(directory) = &request.trace_dir {
        std::fs::create_dir_all(directory).map_err(|error| {
            args::input(format!("cannot create {}: {error}", directory.display()))
        })?;
    }
    writeln!(
        out,
        "property={:?} baseline={:?} differences=scope_and_bindings",
        request.property, request.scenarios[0],
    )
    .map_err(output_error)?;

    let mut baseline = None;
    let mut tally = Tally::default();
    for (index, scenario) in request.scenarios.iter().enumerate() {
        let checked =
            check_scenario_selection(&document, scenario, &request.property, &request.options);
        write!(out, "scenario={scenario:?}").map_err(output_error)?;
        match checked.result {
            Ok(report) => {
                let status = Status::of(&report);
                writeln!(
                    out,
                    " verdict={} work={} states={}",
                    render::verdict(report.outcome),
                    report.stats.work,
                    report.stats.states,
                )
                .map_err(output_error)?;
                if let (Some(expect), Some(judgement)) = (report.expectation, report.judgement()) {
                    writeln!(
                        out,
                        "  expect={} judgement={}",
                        render::verdict(expect.outcome()),
                        render::judgement(judgement)
                    )
                    .map_err(output_error)?;
                }
                if status == Status::Failed && report.expectation.is_some() {
                    note_failure(&report);
                }
                tally.count(status);
                if let Some(directory) = &request.trace_dir
                    && report.witness.is_some()
                {
                    let path = directory.join(format!("{:02}-{scenario}.trace.json", index + 1));
                    match encode_trace(&report).and_then(|bytes| files::publish(&path, &bytes)) {
                        Ok(()) => writeln!(out, "  trace_saved={path:?}").map_err(output_error)?,
                        Err(error) => {
                            writeln!(out, "  trace_error={error}").map_err(output_error)?;
                            tally.errors += 1;
                        }
                    }
                }
            }
            Err(error) => {
                writeln!(out, " diagnostic={error}").map_err(output_error)?;
                note(&format!("compare {scenario:?}: {error}"));
                tally.errors += 1;
            }
        }
        if index == 0 {
            if let Some(inputs) = &checked.inputs {
                describe_baseline(out, inputs).map_err(output_error)?;
            } else {
                writeln!(out, "  inputs=unavailable").map_err(output_error)?;
            }
            baseline = checked.inputs;
        } else {
            match (&baseline, &checked.inputs) {
                (Some(first), Some(current)) => {
                    differences(out, first, current).map_err(output_error)?
                }
                _ => writeln!(out, "  differences=unavailable").map_err(output_error)?,
            }
        }
    }
    Ok(tally.code())
}

fn describe_baseline(out: &mut impl Write, inputs: &ScenarioSelection) -> std::io::Result<()> {
    for (sort, atoms) in &inputs.selection.scope {
        writeln!(out, "  scope {sort}={atoms:?}")?;
    }
    for (name, value) in constants(inputs) {
        write!(out, "  binding {name}=")?;
        binding(out, Some(value))?;
        writeln!(out)?;
    }
    Ok(())
}

fn constants(inputs: &ScenarioSelection) -> BTreeMap<&str, Option<&Value>> {
    inputs
        .selection
        .bindings
        .iter()
        .map(|item| (item.name.as_str(), Some(&item.value)))
        .chain(
            inputs
                .unbound_constants
                .iter()
                .map(|name| (name.as_str(), None)),
        )
        .collect()
}

fn differences(
    out: &mut impl Write,
    first: &ScenarioSelection,
    current: &ScenarioSelection,
) -> std::io::Result<()> {
    let old_scope = &first.selection.scope;
    let new_scope = &current.selection.scope;
    let mut changed = false;
    for sort in old_scope
        .keys()
        .chain(new_scope.keys())
        .collect::<BTreeSet<_>>()
    {
        let before = old_scope.get(sort);
        let after = new_scope.get(sort);
        if before != after {
            changed = true;
            writeln!(out, "  scope {sort} before={before:?} after={after:?}")?;
        }
    }
    let old = constants(first);
    let new = constants(current);
    for name in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        let before = old.get(name).copied();
        let after = new.get(name).copied();
        if before != after {
            changed = true;
            write!(out, "  binding {name} before=")?;
            binding(out, before)?;
            write!(out, " after=")?;
            binding(out, after)?;
            writeln!(out)?;
        }
    }
    if !changed {
        writeln!(out, "  differences=none")?;
    }
    Ok(())
}

fn binding(out: &mut impl Write, value: Option<Option<&Value>>) -> std::io::Result<()> {
    match value {
        Some(Some(value)) => write!(out, "{value}"),
        Some(None) => write!(out, "<unbound>"),
        None => write!(out, "<unavailable>"),
    }
}

#[cfg(test)]
mod argument_tests {
    use super::{Arguments, Request};
    use clap::{CommandFactory, Parser};

    #[test]
    fn compare_grammar_and_distinct_scenario_limits() {
        Arguments::command().debug_assert();
        for count in [1, 2, 64, 65] {
            let mut argv = vec![
                "compare".to_owned(),
                "./--model".into(),
                "--property=P".into(),
            ];
            argv.extend((0..count).map(|index| format!("--scenario=S{index}")));
            let arguments = Arguments::try_parse_from(argv).unwrap();
            let request = Request::try_from(arguments);
            assert_eq!(request.is_ok(), (2..=64).contains(&count));
            if let Ok(request) = request {
                assert_eq!(
                    request.scenarios.iter().map(String::as_str).next(),
                    Some("S0")
                );
                assert_eq!(request.scenarios.len(), count);
            }
        }
    }
}
