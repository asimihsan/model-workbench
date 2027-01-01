use std::{
    io::Write,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use clap::{Parser, ValueEnum};
use model_workbench::{Diagnostic, EnumerationStatus, INSTANCE_PAGE_LIMIT, enumerate_instances};
use model_workbench_protocol::{
    WorkUnits,
    configuration::Configuration,
    enumeration::{Coverage, Report, Schema},
};

use crate::{args::input, files, output_error};

#[cfg(feature = "owned-structural-solver")]
mod owned;

#[derive(Clone, Copy, ValueEnum)]
enum Solver {
    Exhaustive,
    #[value(hide = !cfg!(feature = "owned-structural-solver"))]
    Owned,
}

#[derive(Parser)]
#[command(
    name = "enumerate",
    bin_name = "model-workbench enumerate",
    about = "List admissible configurations",
    after_long_help = concat!(
        "The report tells you whether enumeration is exhausted, there are more configurations, ",
        "or the search reached its work limit.\n\n",
        "Examples:\n  model-workbench enumerate examples/startup/startup.model \\\n",
        "    --scenario Fair --property HasDependency --limit 1"
    )
)]
pub(crate) struct Request {
    /// Model file to enumerate.
    #[arg(value_name = "MODEL")]
    model: PathBuf,
    /// Declared scenario to use.
    #[arg(long, value_name = "NAME")]
    scenario: String,
    /// Declared structural query to enumerate.
    #[arg(long, value_name = "NAME")]
    property: String,
    #[arg(
        long,
        value_name = "N",
        default_value_t = NonZeroUsize::MIN,
        value_parser = page_limit,
        help = format!("Maximum configurations per page, from 1 to {INSTANCE_PAGE_LIMIT}.")
    )]
    limit: NonZeroUsize,
    #[arg(long, value_name = "PATH", help = if cfg!(feature = "owned-structural-solver") {
        "Resume after a saved instance or an owned solver cursor."
    } else {
        "Resume after a saved instance."
    })]
    after: Option<PathBuf>,
    #[arg(long, value_name = "DIR", help = if cfg!(feature = "owned-structural-solver") {
        "Save configurations and any continuation cursor in a new directory."
    } else {
        "Save configurations in a new directory."
    })]
    out_dir: Option<PathBuf>,
    /// Maximum work to find configurations in this page.
    #[arg(long, value_name = "N")]
    work_limit: Option<u64>,
    /// Select the enumeration backend.
    #[arg(long, value_enum, default_value = "exhaustive")]
    solver: Solver,
}

fn page_limit(value: &str) -> Result<NonZeroUsize, Diagnostic> {
    value
        .parse::<NonZeroUsize>()
        .ok()
        .filter(|limit| limit.get() <= INSTANCE_PAGE_LIMIT)
        .ok_or_else(|| {
            input(format!(
                "--limit requires an integer from 1 to {INSTANCE_PAGE_LIMIT}"
            ))
        })
}

pub(crate) fn run(mut out: impl Write, request: Request) -> Result<u8, Diagnostic> {
    if matches!(request.solver, Solver::Owned) {
        #[cfg(feature = "owned-structural-solver")]
        return owned::run(out, request);
        #[cfg(not(feature = "owned-structural-solver"))]
        return Err(Diagnostic {
            kind: model_workbench::DiagnosticKind::Unsupported,
            message: "this build does not include the owned solver".into(),
            span: None,
        });
    }
    let document = files::source(&request.model)?;
    let after = request
        .after
        .as_ref()
        .map(|path| files::instance(path))
        .transpose()?;
    let report = enumerate_instances(
        &document,
        &request.scenario,
        &request.property,
        after.as_deref(),
        request.limit,
        request.work_limit,
    )?;
    if let Some(directory) = &request.out_dir {
        std::fs::create_dir(directory).map_err(output_error)?;
    }
    let mut artifacts = Vec::with_capacity(report.artifacts.len());
    for (index, bytes) in report.artifacts.iter().enumerate() {
        let artifact = serde_json::from_slice(bytes).map_err(|error| output_error(error.into()))?;
        let file = publish_configuration(request.out_dir.as_deref(), index, bytes)?;
        artifacts.push(Configuration { artifact, file });
    }
    let cutoff = report.status == EnumerationStatus::Cutoff;
    let document = Report {
        schema: Schema::V1,
        coverage: Coverage::Labeled,
        scenario: request.scenario,
        property: request.property,
        status: report.status,
        work: WorkUnits(report.work),
        candidates_started: WorkUnits(report.candidates_started),
        admissible_instances: WorkUnits(report.admissible_instances),
        configurations: artifacts,
    };
    let value = serde_json::to_value(document).map_err(|error| output_error(error.into()))?;
    serde_json::to_writer(&mut out, &value).map_err(|error| output_error(error.into()))?;
    writeln!(out).map_err(output_error)?;
    Ok(if cutoff { 3 } else { 0 })
}

fn publish_configuration(
    directory: Option<&Path>,
    index: usize,
    bytes: &[u8],
) -> Result<Option<String>, Diagnostic> {
    directory
        .map(|directory| {
            let name = format!("instance-{:03}.json", index + 1);
            files::publish(&directory.join(&name), bytes)?;
            Ok(name)
        })
        .transpose()
}
