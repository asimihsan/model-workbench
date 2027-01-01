use std::{io::Write, path::PathBuf};

use clap::Parser;

use model_workbench::{BUNDLE_MANIFEST_BYTE_LIMIT, BundleManifest, Diagnostic, DiagnosticKind};

use crate::{files, output_error};

#[derive(Parser)]
#[command(
    name = "bundle",
    bin_name = "model-workbench bundle",
    about = "Resolve a model bundle entry",
    after_long_help = concat!(
        "Print the selected model, with its dependencies, to standard output.\n\n",
        "Examples:\n  model-workbench bundle examples/rollback/releases.bundle.json \\\n",
        "    deployment"
    )
)]
pub(crate) struct Arguments {
    /// Source bundle manifest to read.
    #[arg(value_name = "MANIFEST")]
    path: PathBuf,
    /// Entry to resolve, including its dependencies.
    #[arg(value_name = "ENTRY")]
    entry: String,
}

pub(crate) fn run(out: &mut impl Write, request: Arguments) -> Result<u8, Diagnostic> {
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
