use std::{num::NonZeroUsize, path::PathBuf};

use model_workbench::{CheckOptions, Diagnostic, SolverMode};
use model_workbench_protocol::check::v2::BatchFilters;

use super::{Command, input};
use crate::check::{Output, versioned};

pub(super) struct Selection {
    pub(super) model: PathBuf,
    pub(super) all: bool,
    pub(super) output: Output,
    pub(super) share_safety: bool,
    pub(super) jobs: NonZeroUsize,
    pub(super) scenario: Option<String>,
    pub(super) property: Option<String>,
    pub(super) filters: BatchFilters,
    pub(super) solver: Option<SolverMode>,
    pub(super) options: CheckOptions,
    pub(super) proof_out: Option<PathBuf>,
    pub(super) trace: Option<PathBuf>,
    pub(super) replace_trace: bool,
    pub(super) trace_dir: Option<PathBuf>,
    pub(super) instance: Option<PathBuf>,
    pub(super) instance_out: Option<PathBuf>,
    pub(super) declared_or_ad_hoc: bool,
    pub(super) derived_model: Option<PathBuf>,
}

pub(super) fn batch_jobs(value: &str) -> Result<NonZeroUsize, Diagnostic> {
    let max = versioned::batch::MAX_JOBS;
    value
        .parse::<NonZeroUsize>()
        .ok()
        .filter(|count| count.get() <= max)
        .ok_or_else(|| input(format!("--jobs requires an integer from 1 to {max}")))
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
        let format = if selection.output.is_json() {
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
        output,
        share_safety,
        jobs,
        scenario,
        property,
        filters,
        solver,
        options,
        proof_out,
        trace,
        replace_trace,
        trace_dir,
        instance,
        instance_out,
        declared_or_ad_hoc,
        derived_model,
    } = selection;
    if all {
        if instance.is_some() {
            return Err(input(if output.is_json() {
                "--instance requires a single check"
            } else {
                "--all cannot be combined with --instance"
            }));
        }
        if trace.is_some() {
            return Err(input(if output.is_json() {
                "--trace requires a single check"
            } else {
                "--all cannot be combined with --trace"
            }));
        }
        if instance_out.is_some() {
            return Err(input(if output.is_json() {
                "--instance-out requires a single check"
            } else {
                "--all cannot be combined with --instance-out"
            }));
        }
        if proof_out.is_some() {
            return Err(input("--all cannot be combined with --proof-out"));
        }
        Ok(Command::VerifiedBatch(versioned::batch::Request {
            model,
            output,
            share_safety,
            jobs,
            solver,
            options,
            trace_dir,
            filters,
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
        if proof_out.is_some() && solver == Some(SolverMode::Exhaustive) {
            return Err(input(
                "--proof-out requires automatic selection or --solver owned",
            ));
        }
        Ok(Command::VerifiedCheck(versioned::Request {
            model,
            output,
            scenario: scenario.ok_or_else(|| {
                input(if output.is_json() {
                    "missing --scenario"
                } else {
                    "missing --scenario (or --all)"
                })
            })?,
            property: property.ok_or_else(|| input("missing --property"))?,
            solver,
            options,
            proof_out,
            trace,
            replace_trace,
            instance,
            instance_out,
            declared_or_ad_hoc,
            derived_model,
        }))
    }
}
