pub(crate) mod check;
mod command;
pub(crate) mod diagram;
pub(crate) mod fairness;
pub(crate) mod replay;
mod versioned;

use std::ffi::OsString;

use model_workbench::Diagnostic;

pub(crate) use crate::diagnostic::input;
pub(crate) use command::{Command, ROUTES};

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Command, Diagnostic> {
    let command = args.next();
    match command.as_deref().and_then(|command| command.to_str()) {
        Some("--version") => {
            if args.next().is_some() {
                return Err(input("--version accepts no arguments"));
            }
            Ok(Command::Version)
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
