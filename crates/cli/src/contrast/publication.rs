use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use model_workbench::{ContrastReport, Diagnostic, VerifiedContrastTrace};

use crate::{
    args, files,
    result_json::{SavedTrace, sha256},
};

type Saved = Result<Option<SavedTrace>, Diagnostic>;

pub(super) struct Publication {
    pub requested: bool,
    pub baseline: Saved,
    pub alternative: Saved,
}

pub(super) fn save(directory: Option<&Path>, report: Option<&ContrastReport>) -> Publication {
    let mut publication = Publication {
        requested: directory.is_some(),
        baseline: Ok(None),
        alternative: Ok(None),
    };
    let (Some(directory), Some(report)) = (directory, report) else {
        return publication;
    };
    if report.baseline.trace.is_none() && report.alternative.trace.is_none() {
        return publication;
    }
    let setup = fs::create_dir_all(directory)
        .map_err(|error| args::input(format!("cannot create {}: {error}", directory.display())));
    let save_one = |trace: Option<&VerifiedContrastTrace>, name: &str| {
        trace
            .map(|trace| {
                setup.as_ref().map_err(Clone::clone)?;
                files::publish(&directory.join(name), trace.bytes())?;
                Ok(SavedTrace {
                    name: name.to_owned(),
                    sha256: Some(sha256(trace.bytes())),
                })
            })
            .transpose()
    };
    publication.baseline = save_one(report.baseline.trace.as_ref(), "01-baseline.trace.json");
    publication.alternative = save_one(
        report.alternative.trace.as_ref(),
        "02-alternative.trace.json",
    );
    publication
}

impl Publication {
    pub(super) fn render(&self, out: &mut impl Write) -> io::Result<()> {
        if !self.requested {
            return Ok(());
        }
        for (side, saved) in [
            ("baseline", &self.baseline),
            ("alternative", &self.alternative),
        ] {
            match saved {
                Ok(Some(trace)) => writeln!(
                    out,
                    "{side} publication=saved name={} sha256={}",
                    trace.name,
                    trace.sha256.as_deref().expect("verified trace digest")
                )?,
                Ok(None) => writeln!(out, "{side} publication=unavailable")?,
                Err(error) => writeln!(
                    out,
                    "{side} publication=failed diagnostic={:?}",
                    error.message
                )?,
            }
        }
        Ok(())
    }

    pub(super) fn error(self) -> Option<Diagnostic> {
        self.baseline.err().or_else(|| self.alternative.err())
    }
}
