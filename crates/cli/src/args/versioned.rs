use std::path::PathBuf;

use model_workbench::{CheckOptions, Diagnostic, SolverMode};

use super::{Command, input};
use crate::check::versioned;

pub(super) fn select(
    model: PathBuf,
    all: bool,
    scenario: Option<String>,
    property: Option<String>,
    solver: Option<SolverMode>,
    options: CheckOptions,
    flags: impl IntoIterator<Item = (bool, &'static str)>,
) -> Result<Command, Diagnostic> {
    if let Some((_, flag)) = flags.into_iter().find(|(present, _)| *present) {
        return Err(input(format!("--json-v2 cannot be combined with {flag}")));
    }
    if all {
        if scenario.is_some() || property.is_some() {
            return Err(input(
                "--json-v2 with --all cannot be combined with --scenario or --property",
            ));
        }
        Ok(Command::CheckAllV2(versioned::batch::Request {
            model,
            solver,
            options,
        }))
    } else {
        Ok(Command::CheckV2(versioned::Request {
            model,
            scenario: scenario.ok_or_else(|| input("missing --scenario"))?,
            property: property.ok_or_else(|| input("missing --property"))?,
            solver,
            options,
        }))
    }
}
