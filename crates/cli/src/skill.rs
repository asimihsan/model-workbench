//! Show, check and export the skill embedded in this build.
mod directory;

use std::{
    ffi::OsString,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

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

pub(crate) fn parse(mut flags: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    match args::text(&mut flags, "show or write")?.as_str() {
        "show" if flags.next().is_none() => Ok(Request::Show),
        "write" => {
            let directory = PathBuf::from(args::required(&mut flags, "DIR")?);
            if directory.as_os_str().is_empty()
                || directory.as_os_str().to_string_lossy().starts_with('-')
            {
                return Err(args::input("skill write requires DIR before any options"));
            }
            if directory
                .components()
                .any(|part| part == Component::ParentDir)
            {
                return Err(args::input(
                    "use the destination path without .. components",
                ));
            }
            let mode = match flags.next() {
                None => Mode::Preserve,
                Some(flag) if flag == "--check" => Mode::Check,
                Some(flag) if flag == "--force" => Mode::Replace,
                _ => return Err(args::input("skill write DIR accepts --check or --force")),
            };
            if flags.next().is_some() {
                return Err(args::input("skill write DIR accepts a single option"));
            }
            Ok(Request::Write { directory, mode })
        }
        _ => Err(args::input(
            "use skill show or skill write DIR [--check | --force]",
        )),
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
