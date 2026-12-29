//! Publish only fresh checked evidence, and keep input files out of replacement.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use model_workbench::{CheckReport, Diagnostic, QueryDescription, encode_trace};

use crate::{args, files, note, result_json};

const MAX_BATCH_FILENAME_BYTES: usize = 255;

pub(crate) fn batch_path(directory: &Path, query: &QueryDescription) -> PathBuf {
    directory.join(batch_name(query))
}

pub(crate) fn batch_name(query: &QueryDescription) -> String {
    let name = format!("{}-{}.trace.json", query.scenario, query.property);
    if name.len() <= MAX_BATCH_FILENAME_BYTES {
        return name;
    }
    // A dot separates this namespace from names built from model identifiers.
    format!("batch.{}.trace.json", result_json::sha256(name.as_bytes()))
}

pub(crate) fn write<'a>(
    path: &Path,
    report: Option<&CheckReport>,
    replace: bool,
    protected: impl IntoIterator<Item = &'a Path>,
) -> Result<Option<String>, Diagnostic> {
    let Some(report) = report.filter(|report| report.witness.is_some()) else {
        note_existing(path);
        return Ok(None);
    };
    publish(path, &encode_trace(report)?, replace, protected).map(Some)
}

pub(super) fn publish<'a>(
    path: &Path,
    bytes: &[u8],
    replace: bool,
    protected: impl IntoIterator<Item = &'a Path>,
) -> Result<String, Diagnostic> {
    if replace {
        check_replacement(path, protected)?;
        files::replace(path, bytes)?;
    } else {
        files::publish(path, bytes)?;
    }
    Ok(result_json::sha256(bytes))
}

pub(super) fn note_existing(path: &Path) {
    if fs::symlink_metadata(path).is_ok() {
        note(&format!(
            "no fresh trace for this check (existing file retained at {})",
            path.display()
        ));
    }
}

fn check_replacement<'a>(
    path: &Path,
    protected: impl IntoIterator<Item = &'a Path>,
) -> Result<(), Diagnostic> {
    match fs::metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(args::input(format!(
                "trace replacement requires a regular file at {}",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(inspect_error(path, error)),
    }
    check_aliases(path, protected)
}

pub(super) fn check_aliases<'a>(
    path: &Path,
    protected: impl IntoIterator<Item = &'a Path>,
) -> Result<(), Diagnostic> {
    let exists = fs::metadata(path).is_ok_and(|metadata| metadata.is_file());
    let normalized = normalized_entry(path);
    for input in protected {
        let same_entry = path == input
            || normalized
                .as_ref()
                .is_some_and(|entry| Some(entry) == normalized_entry(input).as_ref());
        let same_file = if exists && fs::metadata(input).is_ok_and(|metadata| metadata.is_file()) {
            match same_file::is_same_file(path, input) {
                Ok(same) => same,
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(inspect_error(path, error)),
            }
        } else {
            false
        };
        if same_entry || same_file {
            return Err(args::input(format!(
                "trace path {} aliases protected path {}",
                path.display(),
                input.display(),
            )));
        }
    }
    Ok(())
}

fn inspect_error(path: &Path, error: io::Error) -> Diagnostic {
    args::input(format!(
        "cannot inspect trace path {}: {error}",
        path.display()
    ))
}

fn normalized_entry(path: &Path) -> Option<PathBuf> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Some(fs::canonicalize(parent).ok()?.join(path.file_name()?))
}
