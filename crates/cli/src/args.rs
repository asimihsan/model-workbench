pub(crate) mod check;
mod command;
mod diagram;
mod fairness;
pub(crate) mod replay;
mod versioned;

use std::ffi::OsString;

use model_workbench::Diagnostic;

pub(crate) use crate::diagnostic::input;
pub(crate) use command::{Command, ROUTES};
pub(crate) use diagram::lane;

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Command, Diagnostic> {
    let command = args.next();
    match command.as_deref().and_then(|command| command.to_str()) {
        Some("--version") => {
            if args.next().is_some() {
                return Err(input("--version accepts no arguments"));
            }
            Ok(Command::Version)
        }
        Some("skill") => crate::skill::parse(args).map(Command::Skill),
        Some("review") => crate::review::parse(args).map(Command::Review),
        Some("contrast") => crate::contrast::parse(args)
            .map(Box::new)
            .map(Command::Contrast),
        Some("replay-proof") => crate::proof_replay::parse(args).map(Command::ReplayProof),
        Some("sensitivity") => crate::sensitivity::parse(args).map(Command::Sensitivity),
        Some("refine") => crate::refinement::parse(args).map(Command::Refine),
        Some("replay-refinement") => {
            crate::refinement::parse_replay(args).map(Command::ReplayRefinement)
        }
        Some("check-recording") => crate::recording::parse(args).map(Command::CheckRecording),
        Some("fairness") => {
            let model = required(&mut args, "MODEL")?.into();
            fairness::parse(model, args).map(Command::Fairness)
        }
        _ => Err(input(
            "expected a command. Run model-workbench --help for usage.",
        )),
    }
}

pub(crate) fn disabled_option(command: &str, error: &clap::Error) -> Option<Diagnostic> {
    use clap::error::{ContextKind, ContextValue, ErrorKind};

    if error.kind() != ErrorKind::UnknownArgument {
        return None;
    }
    let ContextValue::String(argument) = error.get(ContextKind::InvalidArg)? else {
        return None;
    };
    let name = argument.split('=').next()?;
    match (command, name) {
        #[cfg(not(feature = "shared-safety-study"))]
        ("check", "--share-safety") => Some(input(
            "--share-safety requires a CLI build with the shared-safety-study feature",
        )),
        #[cfg(not(feature = "behavioral-reduction-study"))]
        ("check", "--reduce-safety" | "--binding-strategy" | "--empty-cache-limits")
        | ("check" | "inspect-property", "--symmetry-class" | "--analysis-work-limit")
        | ("inspect-property", "--explain-search") => Some(input(
            "this CLI was built without certified safety reduction support",
        )),
        _ => None,
    }
}

pub(crate) fn required(
    args: &mut impl Iterator<Item = OsString>,
    name: &str,
) -> Result<OsString, Diagnostic> {
    args.next()
        .filter(|value| !value.as_encoded_bytes().starts_with(b"--") && value != "-h")
        .ok_or_else(|| input(format!("missing value for {name}")))
}

pub(crate) fn text(
    args: &mut impl Iterator<Item = OsString>,
    name: &str,
) -> Result<String, Diagnostic> {
    required(args, name)?
        .into_string()
        .map_err(|_| input(format!("{name} requires UTF-8 text")))
}
