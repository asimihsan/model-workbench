use std::path::PathBuf;

use clap::{ArgGroup, Parser};
use model_workbench::{Diagnostic, FAIRNESS_PROBE_LIMIT};

use crate::fairness::{Request, Scope, Setting};

use super::input;

#[derive(Parser)]
#[command(
    name = "fairness",
    bin_name = "model-workbench fairness",
    about = "Evaluate scheduling assumptions",
    group(ArgGroup::new("selections").required(true).args(["scenarios", "settings"])),
    after_long_help = concat!(
        "Repeat --scenario or --setting to keep the comparisons in caller order. ",
        "Use --relax with one scenario to test which assumptions matter.\n\n",
        "Examples:\n  model-workbench fairness examples/fair-lock/fair_lock.model \\\n",
        "    --property NoStarvation --scenario Weak --scenario Strong \\\n",
        "    --reuse-graph"
    )
)]
pub(crate) struct Arguments {
    /// Model file containing the declared property and scenarios.
    #[arg(value_name = "MODEL")]
    model: PathBuf,
    /// Temporal property to compare.
    #[arg(long, value_name = "NAME")]
    property: String,
    /// Scenario to check. Repeat for an ordered comparison.
    #[arg(long = "scenario", value_name = "NAME")]
    scenarios: Vec<String>,
    /// Scenario and coordinates for comparing minimal settings, such as NAME=1,0.
    #[arg(long = "setting", value_name = "NAME=COORDINATES")]
    settings: Vec<String>,
    /// Drop labeled assumptions one at a time and try weakening strong fairness.
    #[arg(long, requires = "scenarios", conflicts_with_all = ["settings", "json", "reuse_graph"])]
    relax: bool,
    /// Check every row with this saved configuration.
    #[arg(long, value_name = "PATH")]
    instance: Option<PathBuf>,
    /// Write replayable evidence into this directory.
    #[arg(long, value_name = "DIR")]
    trace_dir: Option<PathBuf>,
    /// Total work budget for checks and evidence.
    #[arg(long, value_name = "N")]
    work_limit: Option<u64>,
    /// Share a transition graph when comparison rows are eligible.
    #[arg(long)]
    reuse_graph: bool,
    /// Print the comparison report as JSON.
    #[arg(long)]
    json: bool,
}

impl TryFrom<Arguments> for Request {
    type Error = Diagnostic;

    fn try_from(args: Arguments) -> Result<Self, Self::Error> {
        let Arguments {
            model,
            property,
            scenarios,
            settings,
            relax,
            instance,
            trace_dir,
            work_limit,
            reuse_graph,
            json,
        } = args;
        if scenarios.len() > FAIRNESS_PROBE_LIMIT {
            return Err(input("too many fairness scenarios"));
        }
        if settings.len() > FAIRNESS_PROBE_LIMIT {
            return Err(input("too many fairness settings"));
        }
        let scope = if relax {
            let [scenario]: [String; 1] = scenarios
                .try_into()
                .map_err(|_| input("--relax requires exactly one --scenario"))?;
            Scope::Relaxation(scenario)
        } else if settings.is_empty() {
            Scope::Scenarios(scenarios)
        } else {
            Scope::Settings(
                settings
                    .iter()
                    .map(|setting| Setting::parse(setting))
                    .collect::<Result<_, _>>()?,
            )
        };
        Ok(Request {
            model,
            property,
            scope,
            instance,
            trace_dir,
            work_limit,
            reuse_graph,
            json,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &[&str] = &["fairness", "model with spaces", "--property", "Progress"];

    fn request(extra: &[&str]) -> Result<Request, Diagnostic> {
        Arguments::try_parse_from([BASE, extra].concat())
            .map_err(|error| input(error.to_string()))?
            .try_into()
    }

    #[test]
    fn scope_preserves_selection_order_and_work_budget() {
        let check = request(&[
            "--scenario",
            "Second",
            "--scenario",
            "First",
            "--reuse-graph",
            "--work-limit",
            "0",
        ])
        .unwrap();
        assert!(matches!(check.scope, Scope::Scenarios(names) if names == ["Second", "First"]));
        assert_eq!(check.model, PathBuf::from("model with spaces"));
        assert!(check.reuse_graph);
        assert_eq!(check.work_limit, Some(0));

        let relax = request(&["--relax", "--scenario", "First"]).unwrap();
        assert!(matches!(relax.scope, Scope::Relaxation(name) if name == "First"));

        let settings = request(&["--setting", "Second=1,0", "--setting", "First=0,1"]).unwrap();
        assert!(matches!(settings.scope, Scope::Settings(rows) if rows.len() == 2));
        assert_eq!(settings.work_limit, None);
    }

    #[test]
    fn rejects_missing_conflicting_and_excessive_selections() {
        for invalid in [
            &[][..],
            &["--scenario", "S", "--setting", "T=0"],
            &["--relax", "--scenario", "S", "--scenario", "T"],
            &["--relax", "--setting", "S=0"],
            &["--setting", "S=256"],
            &["--setting", "S=0", "--work-limit", "18446744073709551616"],
        ] {
            assert!(request(invalid).is_err(), "{invalid:?}");
        }
        for (flag, value) in [("--scenario", "S"), ("--setting", "S=0")] {
            assert!(request(&[flag, value].repeat(FAIRNESS_PROBE_LIMIT)).is_ok());
            assert!(request(&[flag, value].repeat(FAIRNESS_PROBE_LIMIT + 1)).is_err());
        }
    }
}
