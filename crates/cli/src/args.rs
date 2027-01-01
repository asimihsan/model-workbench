mod check;
mod diagram;
mod fairness;
mod replay;
mod versioned;

use std::{ffi::OsString, path::PathBuf};

use model_workbench::Diagnostic;

pub(crate) use crate::diagnostic::input;
pub(crate) use diagram::lane;

pub(crate) enum Command {
    Help(Option<crate::help::Topic>),
    Version,
    Skill(crate::skill::Request),
    CompareRuns {
        before: PathBuf,
        after: PathBuf,
    },
    Bundle(crate::bundle::Request),
    Check(crate::check::Request),
    VerifiedCheck(crate::check::versioned::Request),
    #[cfg(feature = "behavioral-reduction-study")]
    ReducedCheck(crate::check::reduced::Request),
    #[cfg(feature = "behavioral-reduction-study")]
    ReducedBatch(crate::check::reduced::batch::Request),
    /// Every declared query, in source order.
    CheckAll(crate::check::BatchRequest),
    VerifiedBatch(crate::check::versioned::batch::Request),
    OwnedCheck(crate::owned_check::Request),
    ReplayProof(crate::proof_replay::Request),
    Fairness(crate::fairness::Request),
    Compare(crate::scenario_compare::Request),
    Contrast(Box<crate::contrast::Request>),
    Quality(crate::quality::Request),
    InspectProperty(crate::inspection::Request),
    Refine(crate::refinement::Request),
    ReplayRefinement(crate::refinement::ReplayRequest),
    Sensitivity(crate::sensitivity::Request),
    CheckRecording(crate::recording::Request),
    Review(crate::review::Request),
    Enumerate(crate::enumeration::Request),
    Replay(crate::replay::Request),
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Command, Diagnostic> {
    let command = args.next();
    if command.as_deref().and_then(|command| command.to_str()) == Some("--version") {
        if args.next().is_some() {
            return Err(input("--version accepts no arguments"));
        }
        return Ok(Command::Version);
    }
    if command.as_deref().and_then(|command| command.to_str()) == Some("compare-runs") {
        let before = required(&mut args, "BEFORE")?.into();
        let after = required(&mut args, "AFTER")?.into();
        if args.next().is_some() {
            return Err(input("compare-runs accepts exactly two report files"));
        }
        return Ok(Command::CompareRuns { before, after });
    }
    let command = match command.as_deref().and_then(|command| command.to_str()) {
        Some("skill") => return crate::skill::parse(args).map(Command::Skill),
        Some("review") => return crate::review::parse(args).map(Command::Review),
        Some("contrast") => {
            return crate::contrast::parse(args)
                .map(Box::new)
                .map(Command::Contrast);
        }
        Some("enumerate") => return crate::enumeration::parse(args).map(Command::Enumerate),
        Some("replay-proof") => return crate::proof_replay::parse(args).map(Command::ReplayProof),
        Some("sensitivity") => return crate::sensitivity::parse(args).map(Command::Sensitivity),
        Some("bundle") => return crate::bundle::parse(args).map(Command::Bundle),
        Some("refine") => return crate::refinement::parse(args).map(Command::Refine),
        Some("replay-refinement") => {
            return crate::refinement::parse_replay(args).map(Command::ReplayRefinement);
        }
        Some("quality") => return crate::quality::parse(args).map(Command::Quality),
        Some("inspect-property") => {
            return crate::inspection::parse(args).map(Command::InspectProperty);
        }
        Some("check-recording") => {
            return crate::recording::parse(args).map(Command::CheckRecording);
        }
        Some(command @ ("check" | "replay" | "fairness")) => command,
        _ => {
            return Err(input(
                "expected a command. Run model-workbench --help for usage.",
            ));
        }
    };
    let model = required(&mut args, "MODEL")?.into();
    if command == "fairness" {
        return fairness::parse(model, args).map(Command::Fairness);
    }
    if command == "replay" {
        return replay::parse(model, args).map(Command::Replay);
    }
    check::parse(model, args)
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

fn work_limit(args: &mut impl Iterator<Item = OsString>) -> Result<u64, Diagnostic> {
    text(args, "--work-limit")?
        .parse()
        .map_err(|_| input("--work-limit requires an unsigned integer"))
}
