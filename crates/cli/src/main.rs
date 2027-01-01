mod args;
mod bundle;
mod capabilities;
mod check;
mod compare_runs;
mod contrast;
mod diagnostic;
mod diagram;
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
mod replay;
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
    if arguments
        .first()
        .is_some_and(|name| name == capabilities::FLAG)
    {
        let result = match arguments.as_slice() {
            [_] => capabilities::write(&mut io::stdout().lock()),
            _ => Err(args::input(format!(
                "{} accepts no arguments",
                capabilities::FLAG
            ))),
        };
        return match result {
            Ok(code) => ExitCode::from(code),
            Err(error) => exit_with_error(error),
        };
    }
    let name = arguments.first().and_then(|name| name.to_str());
    let feature_command = ["check", "inspect-property"]
        .into_iter()
        .find(|command| Some(*command) == name);
    let parsed = match name {
        Some("bundle") => {
            bundle::Arguments::try_parse_from(arguments).map(|args| Ok(Command::Bundle(args)))
        }
        Some("check") => args::check::Arguments::try_parse_from(arguments).map(Command::try_from),
        Some("replay") => args::replay::Arguments::try_parse_from(arguments).map(Command::try_from),
        Some("inspect-property") => inspection::Arguments::try_parse_from(arguments)
            .map(|args| args.try_into().map(Command::InspectProperty)),
        Some("enumerate") => {
            enumeration::Request::try_parse_from(arguments).map(|args| Ok(Command::Enumerate(args)))
        }
        Some("quality") => {
            quality::Arguments::try_parse_from(arguments).map(|args| Ok(Command::Quality(args)))
        }
        Some("compare-runs") => compare_runs::Arguments::try_parse_from(arguments)
            .map(|args| Ok(Command::CompareRuns(args))),
        Some("refine") => {
            refinement::Request::try_parse_from(arguments).map(|args| Ok(Command::Refine(args)))
        }
        Some("replay-proof") => proof_replay::Request::try_parse_from(arguments)
            .map(|args| Ok(Command::ReplayProof(args))),
        Some("replay-refinement") => refinement::ReplayRequest::try_parse_from(arguments)
            .map(|args| Ok(Command::ReplayRefinement(args))),
        Some("fairness") => args::fairness::Arguments::try_parse_from(arguments)
            .map(|args| args.try_into().map(Command::Fairness)),
        Some("contrast") => contrast::Arguments::try_parse_from(arguments)
            .map(|args| args.try_into().map(Box::new).map(Command::Contrast)),
        Some("sensitivity") => sensitivity::Arguments::try_parse_from(arguments)
            .map(|args| args.try_into().map(Command::Sensitivity)),
        Some("review") => review::parse(arguments).map(|request| request.map(Command::Review)),
        Some("skill") => skill::Arguments::try_parse_from(arguments)
            .map(|args| args.try_into().map(Command::Skill)),
        Some("check-recording") => recording::Arguments::try_parse_from(arguments)
            .map(|args| args.try_into().map(Command::CheckRecording)),
        Some("compare") => scenario_compare::Arguments::try_parse_from(arguments)
            .map(|input| input.try_into().map(Command::Compare)),
        _ => Ok(help::select(&arguments).map_or_else(|| args::parse(arguments.into_iter()), Ok)),
    };
    let request = match parsed {
        Ok(request) => request,
        Err(error) => {
            if let Some(command) = feature_command
                && let Some(diagnostic) = args::disabled_option(command, &error)
            {
                return exit_with_error(diagnostic);
            }
            let code = if error.use_stderr() { 2 } else { 0 };
            return match error.print() {
                Ok(()) => ExitCode::from(code),
                Err(error) => exit_with_error(output_error(error)),
            };
        }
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
        Command::Help => {
            help::write(&mut out).map_err(output_error)?;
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
        Command::Contrast(request) => contrast::run(&mut out, *request),
        Command::Enumerate(request) => enumeration::run(&mut out, request),
        Command::Sensitivity(request) => sensitivity::run(&mut out, request),
        Command::Refine(request) => refinement::run(&mut out, request),
        Command::ReplayRefinement(request) => refinement::run_replay(&mut out, request),
        Command::Quality(request) => quality::run(&mut out, request),
        Command::InspectProperty(request) => inspection::run(&mut out, request),
        Command::CheckRecording(request) => recording::run(&mut out, request),
        Command::Review(request) => review::run(&mut out, request),
        Command::Compare(request) => scenario_compare::run(&mut out, request),
        Command::CompareRuns(request) => compare_runs::run(&mut out, request),
        Command::Check(request) => check::run(&mut out, request),
        #[cfg(feature = "behavioral-reduction-study")]
        Command::ReducedCheck(request) => check::reduced::run(&mut out, request),
        #[cfg(feature = "behavioral-reduction-study")]
        Command::ReducedBatch(request) => check::reduced::batch::run(&mut out, request),
        Command::VerifiedCheck(request) => check::versioned::run(&mut out, request),
        Command::CheckAll(request) => check::run_batch(&mut out, request),
        Command::VerifiedBatch(request) => check::versioned::batch::run(&mut out, request),
        Command::Fairness(request) => fairness::run(&mut out, request),
        Command::Replay(request) => replay::run(&mut out, request),
    }
}

fn note(message: &str) {
    let _ = writeln!(io::stderr().lock(), "note: {message}");
}

fn output_error(error: io::Error) -> workbench::Diagnostic {
    diagnostic::input(format!("cannot write report: {error}"))
}
