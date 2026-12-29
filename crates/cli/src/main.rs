mod args;
mod bundle;
mod check;
mod compare_runs;
mod contrast;
mod enumeration;
mod exit;
mod fairness;
mod files;
mod inspection;
mod owned_check;
mod proof_replay;
mod quality;
mod recording;
mod refinement;
mod render;
mod result_json;
mod scenario_compare;
mod sensitivity;

use std::{
    io::{self, Write},
    process::ExitCode,
};

use model_workbench as workbench;

use crate::args::Command;

fn main() -> ExitCode {
    match args::parse(std::env::args_os().skip(1)).and_then(run) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            ExitCode::from(if error.kind == workbench::DiagnosticKind::Cutoff {
                3
            } else {
                2
            })
        }
    }
}

fn run(command: Command) -> Result<u8, workbench::Diagnostic> {
    let mut out = io::stdout().lock();
    match command {
        Command::Help => {
            writeln!(out, "{}", args::USAGE).map_err(output_error)?;
            #[cfg(feature = "behavioral-reduction-study")]
            writeln!(out, "     model-workbench check MODEL --scenario S --property P --reduce-safety [--symmetry-class SORT=MEMBER,MEMBER ...] [--analysis-work-limit N] [--work-limit N] [--json] [--trace PATH [--replace-trace]]").map_err(output_error)?;
            #[cfg(feature = "behavioral-reduction-study")]
            writeln!(out, "     model-workbench inspect-property MODEL --scenario S --property P --explain-search [--symmetry-class SORT=MEMBER,MEMBER ...] [--analysis-work-limit N] [--work-limit N] [--json]").map_err(output_error)?;
            #[cfg(feature = "behavioral-reduction-study")]
            writeln!(out, "     model-workbench check MODEL --all --reduce-safety [--scenario S ...] [--property P ...] [--analysis-work-limit N] [--work-limit N] [--trace-dir DIR] [--json]").map_err(output_error)?;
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
            diagram,
        } => {
            let document = files::source(&model)?;
            let bytes = files::trace(&trace)?;
            let options = workbench::ReplayOptions {
                work_limit,
                ..Default::default()
            };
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
