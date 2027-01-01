//! Show, check and export the skill embedded in this build.
mod directory;

use std::{
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

use clap::{ArgGroup, Args, Parser, Subcommand};
use model_workbench::Diagnostic;
use model_workbench_protocol::skill::{Manifest, Member, Schema};

use crate::{args, check::versioned::engine, output_error, result_json::sha256};
use directory::Directory;

const SKILL: &[u8] = include_bytes!("../../../skills/model-checking/SKILL.md");
const CONTENT: &[(&str, &[u8])] = &[
    ("SKILL.md", SKILL),
    (
        "references/outcomes.md",
        include_bytes!("../../../skills/model-checking/references/outcomes.md"),
    ),
    (
        "references/review.md",
        include_bytes!("../../../skills/model-checking/references/review.md"),
    ),
    (
        "references/verification.md",
        include_bytes!("../../../skills/model-checking/references/verification.md"),
    ),
];
const MANIFEST: &str = "manifest.json";

pub(crate) enum Request {
    Show,
    Write { directory: PathBuf, mode: Mode },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Check,
    Preserve,
    Replace,
}

#[derive(Parser)]
#[command(
    name = "skill",
    bin_name = "model-workbench skill",
    about = "Export the embedded modeling skill",
    disable_help_subcommand = true
)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Print the embedded skill instructions.
    #[command(after_long_help = "Examples:\n  model-workbench skill show")]
    Show,
    /// Export the skill, references and build manifest.
    #[command(after_long_help = concat!(
        "Examples:\n  model-workbench skill write \"exported skill\"\n",
        "  model-workbench skill write \"exported skill\" --check"
    ))]
    Write(WriteArguments),
}

#[derive(Args)]
#[command(group(ArgGroup::new("write_mode").args(["check", "force"])))]
struct WriteArguments {
    /// Directory where the skill and references are installed.
    #[arg(value_name = "DIR")]
    directory: PathBuf,
    /// Compare installed files without writing.
    #[arg(long)]
    check: bool,
    /// Replace conflicting files belonging to this skill.
    #[arg(long)]
    force: bool,
}

impl TryFrom<Arguments> for Request {
    type Error = Diagnostic;

    fn try_from(arguments: Arguments) -> Result<Self, Diagnostic> {
        let Action::Write(WriteArguments {
            directory,
            check,
            force,
        }) = arguments.action
        else {
            return Ok(Self::Show);
        };
        if directory.as_os_str().is_empty()
            || directory.as_os_str().to_string_lossy().starts_with('-')
        {
            return Err(args::input("skill write requires a destination directory"));
        }
        if directory
            .components()
            .any(|part| part == Component::ParentDir)
        {
            return Err(args::input(
                "use the destination path without .. components",
            ));
        }
        let mode = if check {
            Mode::Check
        } else if force {
            Mode::Replace
        } else {
            Mode::Preserve
        };
        Ok(Self::Write { directory, mode })
    }
}

struct Package {
    manifest: Vec<u8>,
}

impl Package {
    fn new() -> Result<Self, Diagnostic> {
        let manifest = Manifest {
            schema: Schema::V1,
            name: "model-checking".into(),
            engine: engine(),
            files: CONTENT
                .iter()
                .map(|(path, bytes)| Member {
                    path: (*path).into(),
                    sha256: sha256(bytes),
                })
                .collect(),
        };
        let mut manifest = serde_json::to_vec_pretty(&manifest)
            .map_err(|error| args::input(format!("cannot encode skill manifest: {error}")))?;
        manifest.push(b'\n');
        Ok(Self { manifest })
    }

    fn files(&self) -> impl Iterator<Item = (&'static str, &[u8])> {
        CONTENT
            .iter()
            .copied()
            .chain([(MANIFEST, self.manifest.as_slice())])
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Current,
    Missing,
    Changed,
    Stale,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Missing => "missing",
            Self::Changed => "changed",
            Self::Stale => "stale build",
        }
    }
}

struct Destination {
    root: Option<Directory>,
    references: Option<Directory>,
}

impl Destination {
    fn open(path: &Path) -> Result<Self, Diagnostic> {
        let root = Directory::open(path, false).map_err(|error| destination_error(path, error))?;
        let references = root
            .as_ref()
            .map(|root| root.child("references", false))
            .transpose()
            .map_err(|error| destination_error(&path.join("references"), error))?
            .flatten();
        Ok(Self { root, references })
    }

    fn prepare(mut self, path: &Path) -> Result<Self, Diagnostic> {
        if self.root.is_none() {
            self.root =
                Directory::open(path, true).map_err(|error| destination_error(path, error))?;
        }
        if self.references.is_none() {
            self.references = self
                .root
                .as_ref()
                .map(|root| root.child("references", true))
                .transpose()
                .map_err(|error| destination_error(&path.join("references"), error))?
                .flatten();
        }
        Ok(self)
    }

    fn location(&self, name: &'static str) -> (Option<&Directory>, &'static str) {
        if let Some(leaf) = name.strip_prefix("references/") {
            (self.references.as_ref(), leaf)
        } else {
            (self.root.as_ref(), name)
        }
    }

    fn observe(
        &self,
        path: &Path,
        name: &'static str,
        expected: &[u8],
    ) -> Result<Status, Diagnostic> {
        let (directory, leaf) = self.location(name);
        let actual = directory
            .map(|directory| {
                directory.read(
                    leaf,
                    expected.len().max(if name == MANIFEST { 16384 } else { 0 }),
                )
            })
            .transpose()
            .map_err(|error| destination_error(&path.join(name), error))?
            .flatten();
        Ok(match actual {
            None => Status::Missing,
            Some(bytes) if bytes == expected => Status::Current,
            Some(bytes) if name == MANIFEST && stale(&bytes) => Status::Stale,
            Some(_) => Status::Changed,
        })
    }
}

fn stale(bytes: &[u8]) -> bool {
    let current = engine();
    serde_json::from_slice::<Manifest<'_>>(bytes).is_ok_and(|previous| {
        previous.name == "model-checking"
            && (previous.engine.version != current.version
                || previous.engine.revision != current.revision)
    })
}

fn destination_error(path: &Path, error: io::Error) -> Diagnostic {
    args::input(format!("skill destination {}: {error}", path.display()))
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let Request::Write {
        directory: path,
        mode,
    } = request
    else {
        out.write_all(SKILL).map_err(output_error)?;
        return Ok(0);
    };
    let package = Package::new()?;
    let destination = Destination::open(&path)?;
    let statuses: Vec<_> = package
        .files()
        .map(|(name, bytes)| destination.observe(&path, name, bytes))
        .collect::<Result<_, _>>()?;
    if mode == Mode::Check {
        for ((name, _), status) in package.files().zip(&statuses) {
            writeln!(out, "{} {}", status.label(), path.join(name).display())
                .map_err(output_error)?;
        }
        return Ok(u8::from(
            statuses.contains(&Status::Missing)
                || statuses.contains(&Status::Changed)
                || statuses.contains(&Status::Stale),
        ));
    }

    let conflicts: Vec<_> = package
        .files()
        .zip(&statuses)
        .filter(|(_, status)| matches!(status, Status::Changed | Status::Stale))
        .map(|((name, _), _)| path.join(name).display().to_string())
        .collect();
    if mode == Mode::Preserve && !conflicts.is_empty() {
        return Err(args::input(format!(
            "skill export would replace {}. Use --force to replace these skill files.",
            conflicts.join(", ")
        )));
    }

    let destination = destination.prepare(&path)?;
    for ((name, bytes), status) in package.files().zip(statuses) {
        let (directory, leaf) = destination.location(name);
        let directory = directory.ok_or_else(|| {
            args::input(format!("skill directory disappeared at {}", path.display()))
        })?;
        if status != Status::Current {
            let replace = mode == Mode::Replace && status != Status::Missing;
            directory
                .publish(leaf, bytes, replace)
                .map_err(|error| destination_error(&path.join(name), error))?;
        }
        if destination.observe(&path, name, bytes)? != Status::Current {
            return Err(args::input(format!(
                "skill file changed during export: {}",
                path.join(name).display()
            )));
        }
        writeln!(
            out,
            "{} {}",
            if status == Status::Current {
                "current"
            } else {
                "wrote"
            },
            path.join(name).display()
        )
        .map_err(output_error)?;
    }
    let reopened = Destination::open(&path)?;
    for (name, bytes) in package.files() {
        if reopened.observe(&path, name, bytes)? != Status::Current {
            return Err(args::input(format!(
                "skill destination changed during export: {}",
                path.display()
            )));
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_routes_preserve_explicit_export_modes() {
        let show: Request = Arguments::try_parse_from(["skill", "show"])
            .unwrap()
            .try_into()
            .unwrap();
        assert!(matches!(show, Request::Show));
        for (extra, expected) in [
            (&[][..], Mode::Preserve),
            (&["--check"], Mode::Check),
            (&["--force"], Mode::Replace),
        ] {
            let request: Request = Arguments::try_parse_from(
                [&["skill", "write", "exported skill"][..], extra].concat(),
            )
            .unwrap()
            .try_into()
            .unwrap();
            match request {
                Request::Write { directory, mode } => {
                    assert_eq!(directory, PathBuf::from("exported skill"));
                    assert!(mode == expected);
                }
                Request::Show => panic!("expected a write request"),
            }
        }
    }

    #[test]
    fn invalid_destinations_and_conflicting_modes_fail_during_conversion() {
        assert!(Arguments::try_parse_from(["skill", "write"]).is_err());
        assert!(
            Arguments::try_parse_from(["skill", "write", "dir", "--check", "--force"]).is_err()
        );
        let parent = Arguments::try_parse_from(["skill", "write", "dir/../other"]).unwrap();
        let diagnostic = Request::try_from(parent).err().unwrap();
        assert!(diagnostic.message.contains("without .. components"));
    }
}
