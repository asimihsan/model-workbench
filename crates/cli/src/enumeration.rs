use std::{
    ffi::OsString,
    io::Write,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use model_workbench::{Diagnostic, EnumerationStatus, enumerate_instances};
use serde_json::{Value, json};

use crate::{
    args::{input, required, text},
    files, output_error,
};

#[cfg(feature = "owned-structural-solver")]
mod owned;

enum Solver {
    Exhaustive,
    Owned,
}

pub(crate) struct Request {
    model: PathBuf,
    scenario: String,
    property: String,
    limit: NonZeroUsize,
    after: Option<PathBuf>,
    out_dir: Option<PathBuf>,
    work_limit: Option<u64>,
    solver: Solver,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = required(&mut args, "MODEL")?.into();
    let mut scenario = None;
    let mut property = None;
    let mut limit = None;
    let mut after = None;
    let mut out_dir = None;
    let mut work_limit = None;
    let mut solver = None;
    while let Some(argument) = args.next() {
        match argument.to_str() {
            Some("--scenario") if scenario.is_none() => {
                scenario = Some(text(&mut args, "--scenario")?)
            }
            Some("--property") if property.is_none() => {
                property = Some(text(&mut args, "--property")?)
            }
            Some("--limit") if limit.is_none() => {
                limit = Some(
                    text(&mut args, "--limit")?
                        .parse()
                        .map_err(|_| input("invalid --limit"))?,
                );
            }
            Some("--after") if after.is_none() => {
                after = Some(required(&mut args, "--after")?.into())
            }
            Some("--out-dir") if out_dir.is_none() => {
                out_dir = Some(required(&mut args, "--out-dir")?.into())
            }
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(
                    text(&mut args, "--work-limit")?
                        .parse()
                        .map_err(|_| input("invalid --work-limit"))?,
                );
            }
            Some("--solver") if solver.is_none() => {
                solver = Some(match text(&mut args, "--solver")?.as_str() {
                    "exhaustive" => Solver::Exhaustive,
                    "owned" => Solver::Owned,
                    _ => return Err(input("enumeration solver must be exhaustive or owned")),
                });
            }
            _ => {
                return Err(input(format!(
                    "unknown or repeated enumerate option {argument:?}"
                )));
            }
        }
    }
    Ok(Request {
        model,
        scenario: scenario.ok_or_else(|| input("missing --scenario"))?,
        property: property.ok_or_else(|| input("missing --property"))?,
        limit: limit.unwrap_or(NonZeroUsize::MIN),
        after,
        out_dir,
        work_limit,
        solver: solver.unwrap_or(Solver::Exhaustive),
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
        let artifact: Value =
            serde_json::from_slice(bytes).map_err(|error| output_error(error.into()))?;
        let file = publish_configuration(request.out_dir.as_deref(), index, bytes)?;
        artifacts.push(json!({"artifact": artifact, "file": file}));
    }
    let document = json!({
        "schema": "model-workbench/enumeration/v1",
        "coverage": "labeled",
        "scenario": request.scenario,
        "property": request.property,
        "status": report.status,
        "work": report.work.to_string(),
        "candidates_started": report.candidates_started.to_string(),
        "admissible_instances": report.admissible_instances.to_string(),
        "configurations": artifacts,
    });
    serde_json::to_writer(&mut out, &document).map_err(|error| output_error(error.into()))?;
    writeln!(out).map_err(output_error)?;
    Ok(if report.status == EnumerationStatus::Cutoff {
        3
    } else {
        0
    })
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
