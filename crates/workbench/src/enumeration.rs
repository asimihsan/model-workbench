use std::{num::NonZeroUsize, ops::ControlFlow};

use model_workbench_core as core;
use serde::Serialize;

use crate::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Instance,
    configuration::encode_configuration,
    elaborate::{SelectedQuery, elaborate_with_storage},
    queries::{axis_limit, decode_constants, evaluation, invalid},
    report,
};

pub const INSTANCE_PAGE_LIMIT: usize = 128;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EnumerationStatus {
    Exhausted,
    More,
    Cutoff,
    NoInstance,
}

#[derive(Debug)]
pub struct EnumerationReport {
    pub status: EnumerationStatus,
    /// Ordinary source-bound configuration artifacts in labeled enumeration order.
    pub artifacts: Vec<Vec<u8>>,
    pub work: u64,
    pub candidates_started: u64,
    pub admissible_instances: u64,
}

enum Stop {
    More,
    Size,
}

/// Enumerate one bounded page from a declared structural existence query.
/// A cursor must be a matching configuration in the same source. It is
/// located by re-running the ordinary labeled search from its start.
pub fn enumerate_instances(
    document: &Document,
    scenario: &str,
    property: &str,
    after: Option<&Instance>,
    limit: NonZeroUsize,
    work_limit: Option<u64>,
) -> Result<EnumerationReport, Diagnostic> {
    if limit.get() > INSTANCE_PAGE_LIMIT {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("instance page limit exceeds {INSTANCE_PAGE_LIMIT}"),
        ));
    }
    let mut selected =
        elaborate_with_storage(document.tree.root(), scenario, property, Default::default())?;
    let SelectedQuery::Structural { model, .. } = &mut selected.plan else {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "enumeration requires find instance",
        ));
    };
    let meter = core::Meter::new(Some(work_limit.unwrap_or(DEFAULT_WORK_LIMIT)));
    model
        .set_generation(core::GenerationMode::Generic, &meter)
        .map_err(invalid)?;
    let cursor = after
        .map(|after| {
            if after.scope != selected.atoms {
                return Err(Diagnostic::new(
                    DiagnosticKind::Input,
                    "cursor scope does not match scenario",
                ));
            }
            decode_constants(&selected, &after.bindings, &meter)
        })
        .transpose();
    let mut cursor = match cursor {
        Ok(cursor) => cursor,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            return Ok(EnumerationReport {
                status: EnumerationStatus::Cutoff,
                artifacts: Vec::new(),
                work: meter.work(),
                candidates_started: 0,
                admissible_instances: 0,
            });
        }
        Err(error) => return Err(error),
    };
    let SelectedQuery::Structural { model, predicate } = &selected.plan else {
        unreachable!("structural plan was selected above");
    };
    let mut artifacts = Vec::new();
    let mut remaining = crate::INSTANCE_BYTE_LIMIT;
    let result = model.visit_matching(predicate, &meter, |values| {
        if let Some(after) = &cursor {
            if values == after {
                cursor = None;
            }
            return Ok(ControlFlow::Continue(()));
        }
        if artifacts.len() == limit.get() {
            return Ok(ControlFlow::Break(Stop::More));
        }
        let artifact = encode_configuration(
            document.source_sha256(),
            &selected.model_name,
            scenario,
            report::instance(&selected, values.to_vec()),
        );
        let Ok(artifact) = artifact else {
            return Ok(ControlFlow::Break(Stop::Size));
        };
        let Some(next) = remaining.checked_sub(artifact.len()) else {
            return Ok(ControlFlow::Break(Stop::Size));
        };
        remaining = next;
        artifacts.push(artifact);
        Ok(ControlFlow::Continue(()))
    });
    let status = match result.outcome {
        Ok(ControlFlow::Break(Stop::More)) => EnumerationStatus::More,
        Ok(ControlFlow::Break(Stop::Size)) | Err(core::Diagnostic::WorkLimit) => {
            EnumerationStatus::Cutoff
        }
        Ok(ControlFlow::Continue(())) if cursor.is_some() => {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                "cursor does not match this query",
            ));
        }
        Ok(ControlFlow::Continue(())) if result.instances.admissible == 0 => {
            EnumerationStatus::NoInstance
        }
        Ok(ControlFlow::Continue(())) => EnumerationStatus::Exhausted,
        Err(error) => {
            return Err(match result.axis_error {
                Some((index, limit)) => axis_limit(&selected.constants[index].0, limit),
                None if result.instances.candidates == 0 => invalid(error),
                None => evaluation(error, meter.work()),
            });
        }
    };
    Ok(EnumerationReport {
        status,
        artifacts,
        work: meter.work(),
        candidates_started: result.instances.candidates,
        admissible_instances: result.instances.admissible,
    })
}
