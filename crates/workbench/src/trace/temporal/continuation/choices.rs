use model_workbench_core as core;
use sha2::{Digest, Sha256};

use super::{decode_original, read_request};
use crate::elaborate::{SelectedQuery, elaborate_with_storage};
use crate::report::temporal_step;
use crate::trace::{bad_trace, replay_error, replay_input};
use crate::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Instance, ReplayOptions, Step,
};

/// Maximum number of exact destinations returned by one request.
pub const CONTINUATION_CHOICE_LIMIT: usize = 64;

/// A position in an original, source-bound temporal failure.
pub struct TemporalBranchPoint<'a> {
    pub trace: &'a [u8],
    pub scenario: &'a str,
    pub property: &'a str,
    pub instance: &'a Instance,
    /// Number of original steps retained before listing alternatives.
    pub through: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceCompleteness {
    Complete,
    Truncated,
    Cutoff,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TemporalChoicesReport {
    pub trace_sha256: String,
    pub through: usize,
    pub choices: Vec<Step>,
    pub completeness: ChoiceCompleteness,
    pub work: u64,
}

/// List bounded alternatives from a strictly replayed prefix without exploring
/// its futures. The result makes no claim about which alternatives are fair.
pub fn continuation_choices(
    document: &Document,
    point: &TemporalBranchPoint<'_>,
    limit: usize,
    options: &ReplayOptions,
) -> Result<TemporalChoicesReport, Diagnostic> {
    if limit > CONTINUATION_CHOICE_LIMIT {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("continuation choice limit exceeds {CONTINUATION_CHOICE_LIMIT}"),
        ));
    }
    let payload = read_request(document, point)?;
    let meter = core::Meter::new(Some(options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT)));
    let list = || -> Result<_, Diagnostic> {
        let selected = elaborate_with_storage(
            document.tree.root(),
            point.scenario,
            point.property,
            options.storage,
        )
        .map_err(replay_input)?;
        let SelectedQuery::Temporal { model, query, .. } = &selected.plan else {
            return Err(bad_trace("continuation requires a temporal query"));
        };
        let (constants, original) = decode_original(&selected, &payload, point, &meter)?;
        let result = model
            .continuation_choices(query, &constants, &original, point.through, limit, &meter)
            .map_err(|error| replay_error(error, meter.work()))?;
        let choices = result
            .steps
            .into_iter()
            .map(|step| temporal_step(&selected, step))
            .collect();
        let completeness = if result.truncated {
            ChoiceCompleteness::Truncated
        } else {
            ChoiceCompleteness::Complete
        };
        Ok((choices, completeness))
    };
    let (choices, completeness) = match list() {
        Ok(result) => result,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            (Vec::new(), ChoiceCompleteness::Cutoff)
        }
        Err(error) => return Err(error),
    };
    Ok(TemporalChoicesReport {
        trace_sha256: crate::lower_hex(&Sha256::digest(point.trace)),
        through: point.through,
        choices,
        completeness,
        work: meter.work(),
    })
}
