//! The root command tree pairs each grammar with its execution request.

use std::ffi::OsString;

use clap::{Arg, ArgAction, ArgMatches, CommandFactory, FromArgMatches, error::ErrorKind};
use model_workbench::Diagnostic;

use super::Command;
use crate::{
    bundle, capabilities, compare_runs, contrast, enumeration, inspection, proof_replay, quality,
    recording, refinement, review, scenario_compare, sensitivity, skill,
};

type Decoded = Result<Result<Command, Diagnostic>, clap::Error>;

struct Route {
    grammar: clap::Command,
    available: bool,
    decode: fn(&ArgMatches) -> Decoded,
}

macro_rules! route {
    ($arguments:ty, $convert:expr $(, $available:expr)?) => {
        Route {
            grammar: <$arguments>::command(),
            available: true $(&& $available)?,
            decode: |matches| Ok(($convert)(<$arguments>::from_arg_matches(matches)?)),
        }
    };
}

fn routes() -> impl Iterator<Item = Route> {
    [
        route!(bundle::Arguments, |value| Ok(Command::Bundle(value))),
        route!(super::check::Arguments, Command::try_from),
        route!(recording::Arguments, |value: recording::Arguments| value
            .try_into()
            .map(Command::CheckRecording)),
        route!(
            scenario_compare::Arguments,
            |value: scenario_compare::Arguments| value.try_into().map(Command::Compare)
        ),
        route!(compare_runs::Arguments, |value| Ok(Command::CompareRuns(
            value
        ))),
        route!(contrast::Arguments, |value: contrast::Arguments| value
            .try_into()
            .map(Box::new)
            .map(Command::Contrast)),
        route!(enumeration::Request, |value| Ok(Command::Enumerate(value))),
        route!(
            super::fairness::Arguments,
            |value: super::fairness::Arguments| value.try_into().map(Command::Fairness)
        ),
        route!(inspection::Arguments, |value: inspection::Arguments| value
            .try_into()
            .map(Command::InspectProperty)),
        route!(quality::Arguments, |value| Ok(Command::Quality(value))),
        route!(refinement::Request, |value| Ok(Command::Refine(value))),
        route!(super::replay::Arguments, Command::try_from),
        route!(
            proof_replay::Request,
            |value| Ok(Command::ReplayProof(value)),
            proof_replay::AVAILABLE
        ),
        route!(refinement::ReplayRequest, |value| Ok(
            Command::ReplayRefinement(value)
        )),
        Route {
            grammar: review::Arguments::command(),
            available: true,
            decode: |matches| Ok(review::request_from_matches(matches)?.map(Command::Review)),
        },
        route!(sensitivity::Arguments, |value: sensitivity::Arguments| {
            value.try_into().map(Command::Sensitivity)
        }),
        route!(skill::Arguments, |value: skill::Arguments| value
            .try_into()
            .map(Command::Skill)),
    ]
    .into_iter()
}

pub(crate) fn library_commands() -> impl Iterator<Item = (clap::Command, bool)> {
    routes().map(|route| (route.grammar, route.available))
}

pub(crate) fn parse(argv: impl IntoIterator<Item = OsString>) -> Decoded {
    let routes: Vec<_> = routes().collect();
    let mut root = clap::Command::new("model-workbench")
        .bin_name("model-workbench")
        .no_binary_name(true)
        .disable_help_subcommand(true)
        .args_conflicts_with_subcommands(true)
        .arg(
            Arg::new("version")
                .long("version")
                .action(ArgAction::SetTrue)
                .exclusive(true)
                .help("Print the version and build revision"),
        )
        .arg(
            Arg::new(capabilities::FLAG)
                .long(capabilities::FLAG)
                .action(ArgAction::SetTrue)
                .exclusive(true)
                .hide(true),
        )
        .after_help("Use model-workbench COMMAND --help for scoped options.")
        .subcommands(routes.iter().map(|route| route.grammar.clone()));
    let matches = root.try_get_matches_from_mut(argv)?;
    if let Some((name, subcommand)) = matches.subcommand() {
        let route = routes
            .iter()
            .find(|route| route.grammar.get_name() == name)
            .expect("clap matched a registered command");
        return (route.decode)(subcommand);
    }
    if matches.get_flag("version") {
        return Ok(Ok(Command::Version));
    }
    if matches.get_flag(capabilities::FLAG) {
        return Ok(Ok(Command::Capabilities));
    }
    Err(root.error(ErrorKind::MissingSubcommand, "expected a command"))
}
