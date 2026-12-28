use std::io::Write;

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, EnumerationStatus,
    satisfiability::enumerate_owned_page,
};
use model_workbench_protocol::{
    WorkUnits,
    owned_enumeration::{
        CURSOR_BYTE_LIMIT, Completion, Configuration, Cursor, Report, Schema, Work,
    },
};

use crate::{args::input, files, output_error};

use super::{Request, publish_configuration};

pub(super) fn run(mut out: impl Write, request: Request) -> Result<u8, Diagnostic> {
    let document = files::source(&request.model)?;
    let after = request
        .after
        .as_deref()
        .map(|path| {
            let bytes = files::read(path, CURSOR_BYTE_LIMIT, DiagnosticKind::Input)?;
            Cursor::decode(&bytes)
                .map_err(|error| input(format!("invalid SAT-order cursor: {error}")))
        })
        .transpose()?;
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let page = enumerate_owned_page(
        &document,
        &request.scenario,
        &request.property,
        after.as_ref(),
        request.limit,
        limit,
    )?;
    let completion = match page.report.status {
        EnumerationStatus::More => Completion::More,
        EnumerationStatus::Exhausted => Completion::Exhausted,
        EnumerationStatus::NoInstance => Completion::NoInstance,
        EnumerationStatus::Cutoff => Completion::Cutoff {
            reason: page.report.cutoff.ok_or_else(|| Diagnostic {
                kind: DiagnosticKind::Evaluation,
                message: "SAT enumeration cutoff has no cause".into(),
                span: None,
            })?,
        },
    };
    let next_cursor = page
        .next_cursor
        .as_ref()
        .map(serde_json::to_vec)
        .transpose()
        .map_err(|error| output_error(error.into()))?;
    if next_cursor
        .as_ref()
        .is_some_and(|bytes| bytes.len() > CURSOR_BYTE_LIMIT)
    {
        return Err(Diagnostic {
            kind: DiagnosticKind::Cutoff,
            message: "SAT-order cursor exceeds its byte limit".into(),
            span: None,
        });
    }
    let directory = request.out_dir.as_deref();
    if let Some(directory) = directory {
        std::fs::create_dir(directory).map_err(output_error)?;
    }
    let mut configurations = Vec::with_capacity(page.report.artifacts.len());
    for (index, bytes) in page.report.artifacts.iter().enumerate() {
        let artifact = serde_json::from_slice(bytes).map_err(|error| output_error(error.into()))?;
        let file = publish_configuration(directory, index, bytes)?;
        configurations.push(Configuration { artifact, file });
    }
    let cursor_file = if let (Some(directory), Some(bytes)) = (directory, next_cursor.as_deref()) {
        let name = "cursor.json";
        files::publish(&directory.join(name), bytes)?;
        Some(name.to_owned())
    } else {
        None
    };
    let status = if matches!(completion, Completion::Cutoff { .. }) {
        3
    } else {
        0
    };
    let report = Report {
        schema: Schema::V1,
        revision: option_env!("MODEL_WORKBENCH_REVISION").map(str::to_owned),
        source_sha256: document.source_sha256().to_owned(),
        scenario: request.scenario,
        property: request.property,
        limit: request.limit.get(),
        start_position: after.map_or(0, |cursor| cursor.position),
        completion,
        work: Work {
            limit: WorkUnits(limit),
            search: WorkUnits(page.report.search_work),
            typed_verification: WorkUnits(page.report.verification_work),
            proof_verification: WorkUnits(page.report.proof_work),
            used: WorkUnits(page.report.work_used()),
            prefix: WorkUnits(page.prefix_work),
        },
        configurations,
        next_cursor: page.next_cursor,
        cursor_file,
    };
    serde_json::to_writer(&mut out, &report).map_err(|error| output_error(error.into()))?;
    writeln!(out).map_err(output_error)?;
    Ok(status)
}
