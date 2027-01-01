//! Build-specific CLI metadata consumed by the cross-runtime inventory check.
use std::{collections::BTreeSet, io::Write};

use model_workbench::Diagnostic;
use serde::Serialize;

use crate::{args, help, output_error};

pub(crate) const FLAG: &str = "--capabilities-json";

#[derive(Serialize)]
struct Inventory {
    schema: &'static str,
    revision: Option<&'static str>,
    features: Features,
    routes: &'static [&'static str],
    leaves: Vec<Leaf>,
}

#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
struct Features {
    behavioral_reduction_study: bool,
    branch_coverage: bool,
    owned_structural_solver: bool,
    shared_safety_study: bool,
}

#[derive(Serialize)]
struct Leaf {
    path: String,
    available: bool,
    options: BTreeSet<String>,
}

pub(crate) fn write(out: &mut impl Write) -> Result<u8, Diagnostic> {
    let mut leaves = Vec::new();
    for (path, topic) in help::legacy_leaves() {
        let mut rendered = Vec::new();
        help::write_topic(&mut rendered, topic).map_err(output_error)?;
        let rendered =
            String::from_utf8(rendered).map_err(|error| args::input(error.to_string()))?;
        leaves.push(Leaf {
            path,
            available: topic.available,
            options: advertised_options(&rendered),
        });
    }

    for (command, available) in help::library_commands() {
        collect_clap_leaves(&command, None, available, &mut leaves);
    }

    let report = Inventory {
        schema: "model-workbench/cli-capabilities/v1",
        revision: option_env!("MODEL_WORKBENCH_REVISION"),
        features: Features {
            behavioral_reduction_study: cfg!(feature = "behavioral-reduction-study"),
            branch_coverage: cfg!(feature = "branch-coverage"),
            owned_structural_solver: cfg!(feature = "owned-structural-solver"),
            shared_safety_study: cfg!(feature = "shared-safety-study"),
        },
        routes: args::ROUTES,
        leaves,
    };
    serde_json::to_writer(&mut *out, &report)
        .map_err(|error| output_error(std::io::Error::other(error)))?;
    writeln!(out).map_err(output_error)?;
    Ok(0)
}

fn collect_clap_leaves(
    command: &clap::Command,
    parent: Option<&str>,
    available: bool,
    leaves: &mut Vec<Leaf>,
) {
    let name = command.get_name();
    let path = parent.map_or_else(|| name.to_owned(), |parent| format!("{parent} {name}"));
    if command.has_subcommands() {
        for child in command
            .get_subcommands()
            .filter(|child| !child.is_hide_set())
        {
            collect_clap_leaves(child, Some(&path), available, leaves);
        }
    } else {
        leaves.push(Leaf {
            path,
            available,
            options: command
                .get_arguments()
                .filter(|argument| !argument.is_hide_set())
                .filter_map(clap::Arg::get_long)
                .filter(|option| *option != "help")
                .map(|option| format!("--{option}"))
                .collect(),
        });
    }
}

// Legacy help owns advertised long options until the corresponding parser migrates.
fn advertised_options(help: &str) -> BTreeSet<String> {
    help.split("\nExamples:\n")
        .next()
        .unwrap_or(help)
        .split(|character: char| !character.is_ascii_alphanumeric() && character != '-')
        .filter(|word| {
            word.strip_prefix("--")
                .and_then(|name| name.as_bytes().first())
                .is_some_and(u8::is_ascii_alphabetic)
        })
        .filter(|word| *word != "--help")
        .map(str::to_owned)
        .collect()
}
