//! Parse sensitivity arguments and select a bounded experiment before execution.

use std::{num::NonZeroUsize, path::PathBuf};

use clap::{ArgGroup, Parser};
use model_workbench::{Diagnostic, EventSwitch, MAX_SENSITIVITY_JOBS, RuleSensitivityOptions};

use super::{Experiment, Request, Sweep};
use crate::args;

#[derive(Parser)]
#[command(
    name = "sensitivity",
    bin_name = "model-workbench sensitivity",
    about = "Measure effects of changing assumptions",
    group(ArgGroup::new("experiment").args(["rules", "events", "parameter", "effects"])
        .required(true).multiple(true)),
    after_long_help = concat!(
        "Select rule removals, Boolean events, a parameter sweep or action-effect ",
        "mutations. An event experiment can also vary one parameter.\n\n",
        "Examples:\n  model-workbench sensitivity \\\n",
        "    examples/ordered-notices/ordered_notices.model \\\n",
        "    --scenario TwoCarriers --rules rejectStale,secondCarrier --pairs \\\n",
        "    --property NeverShowOlder --property FinalNoticeIsLatest --json"
    )
)]
pub(crate) struct Arguments {
    /// Model file containing the scenarios and properties to compare.
    #[arg(value_name = "MODEL")]
    model: PathBuf,
    /// Scenario to evaluate. Repeat to compare several scenarios.
    #[arg(long = "scenario", value_name = "NAME", required = true)]
    scenarios: Vec<String>,
    /// Property to check. Repeat to select several properties.
    #[arg(long = "property", value_name = "NAME", required = true)]
    properties: Vec<String>,
    /// Optional invariant measuring whether the fault was exercised.
    #[arg(long = "activation-invariant", value_name = "NAME")]
    activations: Vec<String>,
    /// Comma-separated rule names to remove individually.
    #[arg(long, value_name = "RULES")]
    rules: Option<String>,
    /// Include each pair of rule removals.
    #[arg(long)]
    pairs: bool,
    /// Compare all subsets of the selected rules.
    #[arg(long)]
    subsets: bool,
    /// Comma-separated Boolean event bindings, such as Hail,Access=false.
    #[arg(long, value_name = "EVENTS")]
    events: Option<String>,
    /// Compare individual action-effect removals and whole-group losses with the baseline.
    #[arg(long = "mutate-effects")]
    effects: bool,
    /// Bound constant to vary. Use a fieldless enum with events, or a Boolean or fieldless enum alone.
    #[arg(long = "sweep", value_name = "NAME")]
    parameter: Option<String>,
    /// Value to try in the sweep. Repeat in comparison order.
    #[arg(long = "value", value_name = "VALUE")]
    values: Vec<String>,
    /// Total work available across the experiment.
    #[arg(long = "work-limit", value_name = "N", default_value_t = RuleSensitivityOptions::default().total_work_limit)]
    total: u64,
    /// Work available for each check and its evidence.
    #[arg(long = "cell-work-limit", value_name = "N", default_value_t = RuleSensitivityOptions::default().cell_work_limit)]
    cell: u64,
    #[arg(
        long, value_name = "N", value_parser = parse_jobs, default_value = "1",
        help = format!("Number of workers evaluating independent settings, from 1 to {MAX_SENSITIVITY_JOBS}.")
    )]
    jobs: NonZeroUsize,
    /// Directory for derived models and replayable traces.
    #[arg(long, value_name = "DIR")]
    trace_dir: Option<PathBuf>,
    /// Print progress updates to standard error.
    #[arg(long)]
    progress: bool,
    /// Print the current JSON report.
    #[arg(long)]
    json: bool,
    /// Print the v1 rule or event JSON report.
    #[arg(long = "json-v1", conflicts_with = "json")]
    legacy: bool,
}

impl TryFrom<Arguments> for Request {
    type Error = Diagnostic;

    fn try_from(args: Arguments) -> Result<Self, Diagnostic> {
        let Arguments {
            model,
            scenarios,
            properties,
            activations,
            rules,
            pairs,
            subsets,
            events,
            effects,
            parameter,
            values,
            total,
            cell,
            jobs,
            trace_dir,
            progress,
            json,
            legacy,
        } = args;
        if subsets
            && (rules.is_none() || pairs || parameter.is_some() || legacy || !values.is_empty())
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
        Ok(Request {
            model,
            scenarios,
            experiment,
            properties,
            activations,
            limits: RuleSensitivityOptions {
                total_work_limit: total,
                cell_work_limit: cell,
                pairs,
            },
            jobs,
            trace_dir,
            json: json || legacy,
            progress,
        })
    }
}

fn parse_jobs(value: &str) -> Result<NonZeroUsize, Diagnostic> {
    value
        .parse::<NonZeroUsize>()
        .ok()
        .filter(|count| count.get() <= MAX_SENSITIVITY_JOBS)
        .ok_or_else(|| {
            args::input(format!(
                "--jobs requires an integer from 1 to {MAX_SENSITIVITY_JOBS}"
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &[&str] = &[
        "sensitivity",
        "model file",
        "--property",
        "Safe",
        "--scenario",
        "Base",
    ];

    fn request(extra: &[&str]) -> Result<Request, Diagnostic> {
        Arguments::try_parse_from([BASE, extra].concat())
            .map_err(|error| args::input(error.to_string()))?
            .try_into()
    }

    #[test]
    fn experiment_order_and_work_budgets_remain_distinct() {
        let selected = request(&[
            "--scenario",
            "Second",
            "--scenario",
            "First",
            "--events",
            "Rain,Damage=false",
            "--sweep",
            "Capacity",
            "--value",
            "Two",
            "--value",
            "One",
            "--work-limit",
            "9",
            "--cell-work-limit",
            "3",
            "--jobs",
            "2",
        ])
        .unwrap();
        assert_eq!(selected.model, PathBuf::from("model file"));
        assert_eq!(selected.scenarios, ["Base", "Second", "First"]);
        assert_eq!(selected.limits.total_work_limit, 9);
        assert_eq!(selected.limits.cell_work_limit, 3);
        assert_eq!(selected.jobs.get(), 2);
        let Experiment::Events {
            switches,
            legacy,
            sweep,
        } = selected.experiment
        else {
            panic!("expected an event sweep");
        };
        assert!(!legacy);
        assert_eq!(switches[0].name, "Rain");
        assert!(switches[0].enabled_when);
        assert_eq!(switches[1].name, "Damage");
        assert!(!switches[1].enabled_when);
        assert_eq!(sweep.unwrap().values, ["Two", "One"]);
    }

    #[test]
    fn rejects_conflicting_experiments_and_worker_limits() {
        let missing = Arguments::try_parse_from([
            "sensitivity",
            "model file",
            "--property",
            "Safe",
            "--rules",
            "R",
        ])
        .err()
        .expect("scenario must be required");
        assert_eq!(
            missing.kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
        assert!(missing.to_string().contains("--scenario"));
        for options in [
            &[][..],
            &["--mutate-effects", "--rules", "R"],
            &["--events", "Rain", "--rules", "R"],
            &["--rules", "R", "--subsets", "--pairs"],
            &["--sweep", "Capacity"],
            &[
                "--events",
                "Rain",
                "--sweep",
                "Capacity",
                "--value",
                "One",
                "--json-v1",
            ],
            &["--rules", "R", "--json", "--json-v1"],
            &["--rules", "R", "--jobs", "0"],
        ] {
            assert!(request(options).is_err(), "{options:?}");
        }
        let over = (MAX_SENSITIVITY_JOBS + 1).to_string();
        assert!(request(&["--rules", "R", "--jobs", &over]).is_err());
        let maximum = MAX_SENSITIVITY_JOBS.to_string();
        assert_eq!(
            request(&["--rules", "R", "--jobs", &maximum])
                .unwrap()
                .jobs
                .get(),
            MAX_SENSITIVITY_JOBS,
        );
    }
}
