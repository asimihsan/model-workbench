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
        Some("compare-runs") => {
            let before = required(&mut args, "BEFORE")?.into();
            let after = required(&mut args, "AFTER")?.into();
            if args.next().is_some() {
                return Err(input("compare-runs accepts exactly two report files"));
            }
            Ok(Command::CompareRuns { before, after })
        }
        Some("skill") => crate::skill::parse(args).map(Command::Skill),
        Some("review") => crate::review::parse(args).map(Command::Review),
        Some("contrast") => crate::contrast::parse(args)
            .map(Box::new)
            .map(Command::Contrast),
        Some("enumerate") => crate::enumeration::parse(args).map(Command::Enumerate),
        Some("replay-proof") => crate::proof_replay::parse(args).map(Command::ReplayProof),
        Some("sensitivity") => crate::sensitivity::parse(args).map(Command::Sensitivity),
        Some("bundle") => crate::bundle::parse(args).map(Command::Bundle),
        Some("refine") => crate::refinement::parse(args).map(Command::Refine),
        Some("replay-refinement") => {
            crate::refinement::parse_replay(args).map(Command::ReplayRefinement)
        }
        Some("quality") => crate::quality::parse(args).map(Command::Quality),
        Some("inspect-property") => crate::inspection::parse(args).map(Command::InspectProperty),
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
