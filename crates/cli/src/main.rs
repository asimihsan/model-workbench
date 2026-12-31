mod args;
mod bundle;
mod check;
mod compare_runs;
mod contrast;
mod enumeration;
mod exit;
mod fairness;
mod files;
mod help;
mod inspection;
mod owned_check;
mod proof_replay;
mod quality;
mod recording;
mod refinement;
mod render;
mod replay_shortening;
mod result_json;
mod review;
mod scenario_compare;
mod sensitivity;
mod skill;

use std::{
    io::{self, Write},
    process::ExitCode,
};

use clap::Parser;
use model_workbench as workbench;

use crate::args::Command;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let request = if arguments.first().is_some_and(|name| name == "compare") {
        match scenario_compare::Arguments::try_parse_from(arguments) {
            Ok(request) => request.try_into().map(Command::Compare),
            Err(error) => {
                let code = if error.use_stderr() { 2 } else { 0 };
                return match error.print() {
                    Ok(()) => ExitCode::from(code),
                    Err(error) => exit_with_error(output_error(error)),
                };
            }
        }
    } else if let Some(help) = help::select(&arguments) {
        Ok(help)
    } else {
        args::parse(arguments.into_iter())
    };
    match request.and_then(run) {
        Ok(code) => ExitCode::from(code),
        Err(error) => exit_with_error(error),
    }
}

fn exit_with_error(error: workbench::Diagnostic) -> ExitCode {
    let _ = writeln!(io::stderr().lock(), "{error}");
    ExitCode::from(if error.kind == workbench::DiagnosticKind::Cutoff {
        3
    } else {
        2
    })
}

fn run(command: Command) -> Result<u8, workbench::Diagnostic> {
    let mut out = io::stdout().lock();
    match command {
        Command::Help(topic) => {
            help::write(&mut out, topic).map_err(output_error)?;
            Ok(0)
        }
        Command::Version => {
            let engine = check::versioned::engine();
            writeln!(
                out,
                "model-workbench {} (revision {})",
                engine.version,
                engine.revision.as_deref().unwrap_or("unknown")
            )
            .map_err(output_error)?;
            Ok(0)
        }
        Command::Skill(request) => skill::run(&mut out, request),
        Command::Bundle(request) => bundle::run(&mut out, request),
        Command::ReplayProof(request) => proof_replay::run(&mut out, request),
        Command::OwnedCheck(request) => owned_check::run(&mut out, request),
        Command::Contrast(request) => contrast::run(&mut out, request),
        Command::Enumerate(request) => enumeration::run(&mut out, request),
        Command::Sensitivity(request) => sensitivity::run(&mut out, request),
        Command::Refine(request) => refinement::run(&mut out, request),
        Command::ReplayRefinement(request) => refinement::run_replay(&mut out, request),
        Command::Quality(request) => quality::run(&mut out, request),
        Command::InspectProperty(request) => inspection::run(&mut out, request),
        Command::CheckRecording(request) => recording::run(&mut out, request),
        Command::Review(request) => review::run(&mut out, request),
        Command::Compare(request) => scenario_compare::run(&mut out, request),
        Command::CompareRuns { before, after } => compare_runs::run(&mut out, &before, &after),
        Command::Check(request) => check::run(&mut out, request),
        #[cfg(feature = "behavioral-reduction-study")]
        Command::ReducedCheck(request) => check::reduced::run(&mut out, request),
        #[cfg(feature = "behavioral-reduction-study")]
        Command::ReducedBatch(request) => check::reduced::batch::run(&mut out, request),
        Command::VerifiedCheck(request) => check::versioned::run(&mut out, request),
        Command::CheckAll(request) => check::run_batch(&mut out, request),
        Command::VerifiedBatch(request) => check::versioned::batch::run(&mut out, request),
        Command::Fairness(request) => fairness::run(&mut out, request),
        Command::Replay {
            model,
            trace,
            work_limit,
            explain_fairness,
            guard_work,
            shorten_loop,
            diagram,
        } => {
            let document = files::source(&model)?;
            let bytes = files::trace(&trace)?;
            let options = workbench::ReplayOptions {
                work_limit,
                ..Default::default()
            };
            if let Some(path) = shorten_loop {
                return replay_shortening::run(&mut out, &document, &bytes, &options, &path);
            }
            let (report, fairness, disabling_edges, guards) = if let Some(guard_work) = guard_work {
                let observed = workbench::replay_with_fairness_guards(
                    &document, &bytes, &options, guard_work,
                )?;
                (
                    observed.transitions.replay.report,
                    observed.transitions.replay.fairness,
                    observed.transitions.disabling_edges,
                    Some(observed.guards),
                )
            } else if explain_fairness {
                let observed =
                    workbench::replay_with_fairness_transitions(&document, &bytes, &options)?;
                (
                    observed.replay.report,
                    observed.replay.fairness,
                    observed.disabling_edges,
                    None,
                )
            } else {
                (
                    workbench::replay_with_options(&document, &bytes, &options)?,
                    None,
                    Vec::new(),
                    None,
                )
            };
            let drawing = diagram
                .as_ref()
                .map(|diagram| {
                    files::draw(
                        diagram,
                        workbench::WitnessDiagramInput {
                            selection: &report.selection,
                            instance: Some(&report.instance),
                            ending: workbench::WitnessEnding::Replayed,
                            witness: &report.witness,
                            lasso: report.lasso.as_ref(),
                        },
                    )
                })
                .transpose();
            render::replay(&mut out, &report).map_err(output_error)?;
            if explain_fairness {
                render::replay_fairness(
                    &mut out,
                    &report.witness,
                    fairness.as_ref(),
                    &disabling_edges,
                )
                .map_err(output_error)?;
            }
            if let Some(guards) = guards {
                render::replay_guards(&mut out, &guards).map_err(output_error)?;
            }
            drawing?;
            Ok(0)
        }
    }
}

fn note(message: &str) {
    let _ = writeln!(io::stderr().lock(), "note: {message}");
}

fn output_error(error: io::Error) -> workbench::Diagnostic {
    args::input(format!("cannot write report: {error}"))
}
