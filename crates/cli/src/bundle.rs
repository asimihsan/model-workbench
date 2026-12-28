use std::{ffi::OsString, io::Write, path::PathBuf};

use model_workbench::{BUNDLE_MANIFEST_BYTE_LIMIT, BundleManifest, Diagnostic, DiagnosticKind};

use crate::{args, files, output_error};

pub(crate) struct Request {
    path: PathBuf,
    entry: String,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let path = args::required(&mut args, "MANIFEST")?.into();
    let entry = args::text(&mut args, "ENTRY")?;
    if args.next().is_some() {
        return Err(args::input("bundle accepts one manifest and one entry"));
    }
    Ok(Request { path, entry })
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let bytes = files::read(
        &request.path,
        BUNDLE_MANIFEST_BYTE_LIMIT,
        DiagnosticKind::Cutoff,
    )?;
    let bundle = BundleManifest::decode(&bytes)?;
    let model = bundle.resolve(&request.entry)?;
    out.write_all(model.source().as_bytes())
        .map_err(output_error)?;
    Ok(0)
}
