//! Convert parsed check options into the selected execution request.

mod syntax;

use std::num::NonZeroUsize;

use model_workbench::{CheckOptions, Diagnostic, SolverMode};
use model_workbench_protocol::check::v2::BatchFilters;

use super::{Command, input, versioned};
use crate::check::{BatchOutput, Output};

pub(crate) use syntax::Arguments;
use syntax::{Artifacts, Report, Search};

impl TryFrom<Arguments> for Command {
    type Error = Diagnostic;

    fn try_from(arguments: Arguments) -> Result<Self, Diagnostic> {
        select(arguments)
    }
}

pub(crate) fn disabled_option(error: &clap::Error) -> Option<Diagnostic> {
    use clap::error::{ContextKind, ContextValue, ErrorKind};

    if error.kind() != ErrorKind::UnknownArgument {
        return None;
    }
    let ContextValue::String(argument) = error.get(ContextKind::InvalidArg)? else {
        return None;
    };
    let name = argument.split('=').next()?;
    match name {
        #[cfg(not(feature = "shared-safety-study"))]
        "--share-safety" => Some(input(
            "--share-safety requires a CLI build with the shared-safety-study feature",
        )),
        #[cfg(not(feature = "behavioral-reduction-study"))]
        "--reduce-safety"
        | "--symmetry-class"
        | "--analysis-work-limit"
        | "--binding-strategy"
        | "--empty-cache-limits" => Some(input(
            "this CLI was built without certified safety reduction support",
        )),
        _ => None,
    }
}

fn select(arguments: Arguments) -> Result<Command, Diagnostic> {
    let Arguments {
        model,
        scenarios,
        properties,
        all,
        #[cfg(feature = "shared-safety-study")]
        share_safety,
        jobs,
        ad_hoc,
        declared_or_ad_hoc,
        derived_model,
        search:
            Search {
                work_limit,
                solver,
                generation,
                execution,
                symmetry,
            },
        artifacts:
            Artifacts {
                instance,
                instance_out,
                trace,
                replace_trace,
                trace_dir,
                proof_out,
                proof_work_limit,
            },
        report:
            Report {
                progress,
                json: automatic_json,
                json_v1: json,
                json_v2: pinned_v2,
                verdict_words,
                quality,
            },
        #[cfg(feature = "behavioral-reduction-study")]
            reduction:
            syntax::Reduction {
                reduce_safety,
                classes,
                analysis_work_limit,
                binding_strategy,
                empty_cache_limits,
            },
        drawing,
    } = arguments;
    let mut filters = BatchFilters {
        scenarios,
        properties,
    };
    let solver = solver.map(Into::into);
    let generation = generation.map(Into::into);
    let execution = execution.map(Into::into);
    let drawing = super::diagram::DiagramFlags::try_from(drawing)?;
    #[cfg(not(feature = "shared-safety-study"))]
    let share_safety = false;
    let json_v2 = automatic_json || pinned_v2;
    if declared_or_ad_hoc && (ad_hoc || all) {
        return Err(input(
            "--declared-or-ad-hoc requires one check and cannot be combined with --ad-hoc",
        ));
    }
    if declared_or_ad_hoc && json && solver == Some(SolverMode::Owned) {
        return Err(input(
            "--declared-or-ad-hoc with --solver owned requires --json or --json-v2",
        ));
    }
    if replace_trace && trace.is_none() {
        return Err(input("--replace-trace requires --trace"));
    }
    let (scenario, property) = if all {
        if !filters.is_empty() && (json || pinned_v2) {
            return Err(input("batch filters require --json or text output"));
        }
        (None, None)
    } else {
        if filters.scenarios.len() > 1 || filters.properties.len() > 1 {
            return Err(input(
                "repeatable scenario and property filters require --all",
            ));
        }
        (filters.scenarios.pop(), filters.properties.pop())
    };
    if quality
        && (json
            || json_v2
            || verdict_words
            || matches!(solver, Some(SolverMode::Auto | SolverMode::Owned)))
    {
        return Err(input("--quality requires exhaustive text output"));
    }
    if quality && !all {
        let incompatible = [
            (progress, "--progress"),
            (ad_hoc, "--ad-hoc"),
            (declared_or_ad_hoc, "--declared-or-ad-hoc"),
            (instance.is_some(), "--instance"),
        ];
        if let Some((_, flag)) = incompatible.into_iter().find(|(active, _)| *active) {
            return Err(input(format!("--quality cannot be combined with {flag}")));
        }
    }
    if share_safety && (!all || json || quality || solver == Some(SolverMode::Owned)) {
        return Err(input(
            "--share-safety requires --all with text or v2 JSON and automatic or exhaustive solver selection",
        ));
    }
    if share_safety && !json_v2 && solver == Some(SolverMode::Exhaustive) {
        return Err(input(
            "--share-safety with --solver exhaustive requires --json",
        ));
    }
    if jobs.is_some()
        && (!all
            || json
            || verdict_words
            || (!quality
                && !json_v2
                && matches!(solver, Some(SolverMode::Exhaustive | SolverMode::Owned))))
    {
        return Err(input(
            "--jobs requires --all with automatic text, quality text, or v2 JSON",
        ));
    }
    let incompatible = [
        (json, "--json-v1"),
        (
            ad_hoc || (derived_model.is_some() && !declared_or_ad_hoc),
            "ad hoc queries",
        ),
        (progress, "--progress"),
        (verdict_words, "--verdict-words"),
        (
            proof_work_limit.is_some(),
            "--proof-work-limit (proof checking uses --work-limit)",
        ),
        (drawing.is_used(), "diagram options"),
    ];
    #[cfg(feature = "behavioral-reduction-study")]
    {
        if !classes.is_empty() && !reduce_safety {
            return Err(input("--symmetry-class requires --reduce-safety"));
        }
        if analysis_work_limit.is_some() && !reduce_safety {
            return Err(input("--analysis-work-limit requires --reduce-safety"));
        }
        if binding_strategy.is_some() && (!reduce_safety || classes.is_empty()) {
            return Err(input(
                "--binding-strategy requires --reduce-safety with --symmetry-class",
            ));
        }
        // In reduced v1 reports an absent binding strategy denotes enumeration.
        // Resolve omission only after parsing all flags, including the classes.
        let binding_strategy = binding_strategy.map(Into::into).unwrap_or_else(|| {
            (!classes.is_empty())
                .then_some(model_workbench_protocol::reduced_safety::BindingStrategy::Membership)
        });
        if empty_cache_limits.is_some()
            && binding_strategy
                != Some(model_workbench_protocol::reduced_safety::BindingStrategy::Membership)
        {
            return Err(input(
                "--empty-cache-limits requires --binding-strategy membership",
            ));
        }
        if reduce_safety {
            let reduced_conflicts = [
                (pinned_v2, "--json-v2"),
                (declared_or_ad_hoc, "--declared-or-ad-hoc"),
                (share_safety && !all, "--share-safety"),
                (
                    share_safety && !classes.is_empty(),
                    "--share-safety with symmetry classes",
                ),
                (quality, "--quality"),
                (solver.is_some(), "--solver"),
                (generation.is_some(), "--generation"),
                (symmetry.is_some(), "--canonical-keys"),
                (execution.is_some(), "--execution"),
                (proof_out.is_some(), "--proof-out"),
                (instance.is_some(), "--instance"),
                (instance_out.is_some(), "--instance-out"),
                (trace_dir.is_some() && !all, "--trace-dir"),
                (trace.is_some() && all, "--trace"),
            ];
            if let Some((_, option)) = reduced_conflicts
                .into_iter()
                .chain(incompatible)
                .find(|(present, _)| *present)
            {
                return Err(input(format!(
                    "--reduce-safety cannot be combined with {option}"
                )));
            }
            if all {
                return Ok(Command::ReducedBatch(
                    crate::check::reduced::batch::Request {
                        model,
                        output: Output::select(json_v2),
                        filters,
                        classes,
                        work_limit,
                        analysis_work_limit,
                        binding_strategy,
                        empty_cache_limits,
                        share_safety,
                        jobs: jobs.unwrap_or(NonZeroUsize::MIN),
                        trace_dir,
                    },
                ));
            }
            return Ok(Command::ReducedCheck(crate::check::reduced::Request {
                model,
                output: Output::select(json_v2),
                scenario: scenario.ok_or_else(|| input("--reduce-safety requires --scenario"))?,
                property: property.ok_or_else(|| input("--reduce-safety requires --property"))?,
                work_limit,
                analysis_work_limit,
                binding_strategy,
                empty_cache_limits,
                classes,
                trace,
                replace_trace,
            }));
        }
    }
    let default_verified = (solver.is_none()
        || (declared_or_ad_hoc && solver == Some(SolverMode::Owned)))
        && !quality
        && !incompatible.iter().any(|(present, _)| *present);
    let automatic_text = !json
        && (default_verified
            || solver == Some(SolverMode::Auto)
            || share_safety
            || (jobs.is_some() && !quality));
    if json_v2 || automatic_text {
        return versioned::select(
            versioned::Selection {
                model,
                all,
                output: Output::select(json_v2),
                share_safety,
                jobs: jobs.unwrap_or(NonZeroUsize::MIN),
                scenario,
                property,
                filters,
                solver,
                proof_out,
                trace,
                replace_trace,
                trace_dir,
                instance,
                instance_out,
                declared_or_ad_hoc,
                derived_model,
                options: CheckOptions {
                    storage: Default::default(),
                    work_limit,
                    generation: generation.unwrap_or_default(),
                    symmetry,
                    execution: execution.unwrap_or_default(),
                },
            },
            incompatible,
        );
    }
    if solver == Some(SolverMode::Auto) {
        return Err(input("--solver auto cannot use --json-v1"));
    }
    if proof_out.is_some() && solver != Some(SolverMode::Owned) {
        return Err(input("--proof-out requires --solver owned"));
    }
    if proof_work_limit.is_some() && proof_out.is_none() {
        return Err(input("--proof-work-limit requires --proof-out"));
    }
    if solver == Some(SolverMode::Owned) {
        if all
            || progress
            || trace.is_some()
            || instance.is_some()
            || instance_out.is_some()
            || trace_dir.is_some()
            || ad_hoc
            || declared_or_ad_hoc
            || derived_model.is_some()
            || verdict_words
            || generation.is_some()
            || symmetry.is_some()
            || execution.is_some()
            || drawing.is_used()
        {
            return Err(input(
                "--solver owned accepts one declared structural query, --work-limit and --json-v1",
            ));
        }
        return Ok(Command::OwnedCheck(crate::owned_check::Request {
            model,
            scenario: scenario.ok_or_else(|| input("missing --scenario"))?,
            property: property.ok_or_else(|| input("missing --property"))?,
            work_limit,
            output: Output::select(json),
            proof_out,
            proof_work_limit,
        }));
    }
    let diagram = drawing.finish()?;
    let options = CheckOptions {
        storage: Default::default(),
        work_limit,
        generation: generation.unwrap_or_default(),
        symmetry,
        execution: execution.unwrap_or_default(),
    };
    if verdict_words && !all {
        return Err(input("--verdict-words requires --all"));
    }
    if verdict_words && json {
        return Err(input("--verdict-words cannot be combined with --json-v1"));
    }
    if all {
        // These name or write one query's results; --all runs many.
        let single = [
            (ad_hoc, "--ad-hoc"),
            (derived_model.is_some(), "--derived-model"),
            (progress, "--progress"),
            (trace.is_some(), "--trace"),
            (instance.is_some(), "--instance"),
            (instance_out.is_some(), "--instance-out"),
            (diagram.is_some(), "--mermaid"),
        ]
        .into_iter()
        .find_map(|(given, flag)| given.then_some(flag));
        if let Some(flag) = single {
            return Err(input(format!("--all cannot be combined with {flag}")));
        }
        return Ok(Command::CheckAll(crate::check::BatchRequest {
            model,
            options,
            trace_dir,
            filters,
            output: if json {
                BatchOutput::Json
            } else if verdict_words {
                BatchOutput::VerdictWords
            } else {
                BatchOutput::Text
            },
            quality,
            jobs: jobs.unwrap_or(NonZeroUsize::MIN),
        }));
    }
    if trace_dir.is_some() {
        return Err(input("--trace-dir requires --all"));
    }
    if ad_hoc {
        if instance.is_some() {
            return Err(input("--ad-hoc cannot be combined with --instance"));
        }
        if derived_model.is_none()
            && (trace.is_some() || instance_out.is_some() || diagram.is_some())
        {
            return Err(input("ad hoc evidence requires --derived-model"));
        }
    } else if derived_model.is_some() && !declared_or_ad_hoc {
        return Err(input(
            "--derived-model requires --ad-hoc or --declared-or-ad-hoc",
        ));
    }
    Ok(Command::Check(crate::check::Request {
        model,
        scenario: scenario.ok_or_else(|| input("missing --scenario (or --all)"))?,
        property: property.ok_or_else(|| input("missing --property"))?,
        options,
        progress,
        quality,
        output: Output::select(json),
        ad_hoc,
        declared_or_ad_hoc,
        derived_model,
        trace,
        replace_trace,
        instance,
        instance_out,
        diagram,
    }))
}
