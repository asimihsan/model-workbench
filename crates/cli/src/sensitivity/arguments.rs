//! Parse sensitivity arguments and select a bounded experiment before execution.

use std::{ffi::OsString, num::NonZeroUsize};

use model_workbench::{Diagnostic, EventSwitch, MAX_SENSITIVITY_JOBS, RuleSensitivityOptions};

use super::{Experiment, Request, Sweep};
use crate::args;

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
