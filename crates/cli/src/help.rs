//! Command usage shared by global and scoped help.

use std::io::{self, Write};

use clap::CommandFactory;

pub(crate) fn select(arguments: &[std::ffi::OsString]) -> Option<crate::args::Command> {
    match arguments {
        [flag] if flag == "--help" || flag == "-h" => Some(crate::args::Command::Help),
        _ => None,
    }
}

pub(crate) fn write(out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "Usage: model-workbench <COMMAND> [OPTIONS]")?;
    writeln!(out, "       model-workbench --version")?;
    writeln!(out, "\nCommands:")?;
    for (command, _) in library_commands() {
        writeln!(
            out,
            "  {:<19} {}",
            command.get_name(),
            command.get_about().unwrap()
        )?;
    }
    writeln!(
        out,
        "\nUse model-workbench COMMAND --help for scoped options."
    )
}

pub(crate) fn library_commands() -> impl Iterator<Item = (clap::Command, bool)> {
    [
        crate::args::check::Arguments::command(),
        crate::bundle::Arguments::command(),
        crate::compare_runs::Arguments::command(),
        crate::quality::Arguments::command(),
        crate::args::fairness::Arguments::command(),
        crate::contrast::Arguments::command(),
        crate::sensitivity::Arguments::command(),
        crate::skill::Arguments::command(),
        crate::review::Arguments::command(),
        crate::recording::Arguments::command(),
        crate::refinement::Request::command(),
        crate::refinement::ReplayRequest::command(),
        crate::enumeration::Request::command(),
        crate::inspection::Arguments::command(),
        crate::scenario_compare::Arguments::command(),
        crate::args::replay::Arguments::command(),
    ]
    .into_iter()
    .map(|command| (command, true))
    .chain(std::iter::once((
        crate::proof_replay::Request::command(),
        crate::proof_replay::AVAILABLE,
    )))
}
