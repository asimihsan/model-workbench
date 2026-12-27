use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    io::Write,
    path::PathBuf,
};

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

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let mut property = None;
    let mut scenarios = Vec::new();
    let mut trace_dir = None;
    let mut work_limit = None;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--property") if property.is_none() => {
                property = Some(args::text(&mut args, "--property")?);
            }
            Some("--scenario") => {
                let scenario = args::text(&mut args, "--scenario")?;
                if scenarios.len() == SCENARIO_LIMIT {
                    return Err(args::input("too many scenarios for compare"));
                }
                if scenarios.contains(&scenario) {
                    return Err(args::input(format!("duplicate scenario {scenario:?}")));
                }
                scenarios.push(scenario);
            }
            Some("--trace-dir") if trace_dir.is_none() => {
                trace_dir = Some(args::required(&mut args, "--trace-dir")?.into());
            }
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(
                    args::text(&mut args, "--work-limit")?
                        .parse()
                        .map_err(|_| args::input("--work-limit requires an unsigned integer"))?,
                );
            }
            _ => {
                return Err(args::input(format!(
                    "unknown or repeated compare option {flag:?}"
                )));
            }
        }
    }
    if scenarios.len() < 2 {
        return Err(args::input(
            "compare requires at least two distinct --scenario values",
        ));
    }
    Ok(Request {
        model,
        property: property.ok_or_else(|| args::input("missing --property"))?,
        scenarios,
        trace_dir,
        options: CheckOptions {
            work_limit,
            ..Default::default()
        },
    })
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
