use std::path::PathBuf;

use model_workbench::{CheckOptions, Diagnostic, SolverMode};

use super::{Command, input};
use crate::check::versioned;

pub(super) struct Selection {
    pub(super) model: PathBuf,
    pub(super) all: bool,
    pub(super) json: bool,
    pub(super) scenario: Option<String>,
    pub(super) property: Option<String>,
    pub(super) solver: Option<SolverMode>,
    pub(super) options: CheckOptions,
    pub(super) proof_out: Option<PathBuf>,
    pub(super) trace: Option<PathBuf>,
    pub(super) trace_dir: Option<PathBuf>,
    pub(super) instance: Option<PathBuf>,
    pub(super) instance_out: Option<PathBuf>,
}

pub(super) fn select(
    selection: Selection,
    flags: impl IntoIterator<Item = (bool, &'static str)>,
) -> Result<Command, Diagnostic> {
    if let Some((_, flag)) = flags.into_iter().find(|(present, _)| *present) {
        let legacy = if !selection.all
            && matches!(selection.solver, None | Some(SolverMode::Exhaustive))
            && !matches!(flag, "--json-v1" | "--verdict-words")
            && !flag.starts_with("--proof-work-limit")
        {
            ". Use --json-v1 for a legacy JSON report with those options"
        } else {
            ""
        };
        let format = if selection.json {
            "v2 check reports"
        } else {
            "automatic text checks"
        };
        return Err(input(format!(
            "{format} cannot be combined with {flag}{legacy}"
        )));
    }
    let Selection {
        model,
        all,
        json,
        scenario,
        property,
        solver,
        options,
        proof_out,
        trace,
        trace_dir,
        instance,
        instance_out,
    } = selection;
    if all {
        if instance.is_some() {
            return Err(input("--instance requires a single check"));
        }
        if trace.is_some() {
            return Err(input("--trace requires a single check"));
        }
        if instance_out.is_some() {
            return Err(input("--instance-out requires a single check"));
        }
        if proof_out.is_some() {
            return Err(input(
                "--json-v2 with --all cannot be combined with --proof-out",
            ));
        }
        if scenario.is_some() || property.is_some() {
            return Err(input(
                "--json-v2 with --all cannot be combined with --scenario or --property",
            ));
        }
        Ok(Command::CheckAllV2(versioned::batch::Request {
            model,
            solver,
            options,
            trace_dir,
        }))
    } else {
        if trace_dir.is_some() {
            return Err(input("--trace-dir requires --all"));
        }
        if instance.is_some() && (solver == Some(SolverMode::Owned) || proof_out.is_some()) {
            return Err(input(
                "--instance cannot be combined with --solver owned or --proof-out",
            ));
        }
        if proof_out.is_some() && !matches!(solver, Some(SolverMode::Auto | SolverMode::Owned)) {
            return Err(input(
                "--proof-out with --json-v2 requires --solver auto or owned",
            ));
        }
        Ok(Command::VerifiedCheck(versioned::Request {
            model,
            json,
            scenario: scenario.ok_or_else(|| input("missing --scenario"))?,
            property: property.ok_or_else(|| input("missing --property"))?,
            solver,
            options,
            proof_out,
            trace,
            instance,
            instance_out,
        }))
    }
}
