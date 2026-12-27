use std::rc::Rc;

use model_workbench_core as core;

use super::{
    DecodedLasso, Payload, TemporalPayload, TemporalTrace, bad_trace, decode_temporal_step, encode,
    read_payload, replay_error, replay_input, temporal_steps, validate_lasso_indices,
};
use crate::elaborate::{SelectedQuery, Selection, elaborate_with_storage};
use crate::report::{selection, temporal_witness};
use crate::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Instance, ReplayOptions, Step,
    StorageMode,
};

/// One alternative transition after a fixed prefix of an original temporal trace.
pub struct TemporalContinuationRequest<'a> {
    pub trace: &'a [u8],
    pub scenario: &'a str,
    pub property: &'a str,
    pub instance: &'a Instance,
    /// Number of original steps to retain before taking the selected step.
    pub through: usize,
    /// Grounded action and its exact destination, or an implicit stutter.
    pub selected: &'a Step,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ContinuationOutcome {
    Disabled,
    NotYetTriggered,
    Discharged,
    NoFairFailure,
    FairFailure { trace: Vec<u8> },
    Cutoff,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TemporalContinuationReport {
    pub outcome: ContinuationOutcome,
    pub work: u64,
}

/// Check one alternative for the selected, already witnessed response obligation.
pub fn continue_temporal(
    document: &Document,
    request: &TemporalContinuationRequest<'_>,
    options: &ReplayOptions,
) -> Result<TemporalContinuationReport, Diagnostic> {
    continuation_report(options.work_limit, |meter| {
        let payload = read_request(document, request)?;
        let selected = elaborate_with_storage(
            document.tree.root(),
            request.scenario,
            request.property,
            options.storage,
        )
        .map_err(replay_input)?;
        continue_with_meter(&selected, payload, request, None, meter)
    })
}

/// Reuse a bounded temporal graph within one immutable document and selection.
pub struct TemporalContinuationSession<'a> {
    document: &'a Document,
    scenario: String,
    property: String,
    selected: Selection,
    graph: core::TemporalGraphSession,
}

impl<'a> TemporalContinuationSession<'a> {
    pub fn new(
        document: &'a Document,
        scenario: &str,
        property: &str,
        storage: StorageMode,
    ) -> Result<Self, Diagnostic> {
        let selected = elaborate_with_storage(document.tree.root(), scenario, property, storage)
            .map_err(replay_input)?;
        let SelectedQuery::Temporal { model, .. } = &selected.plan else {
            return Err(bad_trace("continuation requires a temporal query"));
        };
        let graph = core::TemporalGraphSession::new(Rc::clone(model));
        Ok(Self {
            document,
            scenario: scenario.into(),
            property: property.into(),
            selected,
            graph,
        })
    }

    pub fn graph_stats(&self) -> core::GraphReuseStats {
        self.graph.stats()
    }

    /// Strictly replay this request before consulting the retained graph.
    pub fn check(
        &mut self,
        request: &TemporalContinuationRequest<'_>,
        work_limit: Option<u64>,
    ) -> Result<TemporalContinuationReport, Diagnostic> {
        if request.scenario != self.scenario || request.property != self.property {
            return Err(bad_trace(
                "continuation request does not match this session",
            ));
        }
        continuation_report(work_limit, |meter| {
            let payload = read_request(self.document, request)?;
            continue_with_meter(
                &self.selected,
                payload,
                request,
                Some(&mut self.graph),
                meter,
            )
        })
    }
}

fn read_request(
    document: &Document,
    request: &TemporalContinuationRequest<'_>,
) -> Result<TemporalTrace, Diagnostic> {
    let payload = read_payload(document, request.trace)?;
    if payload.scenario != request.scenario
        || payload.property != request.property
        || payload.bindings != request.instance.bindings
    {
        return Err(bad_trace(
            "continuation trace does not match the selected query and instance",
        ));
    }
    Ok(payload)
}

fn continuation_report(
    work_limit: Option<u64>,
    run: impl FnOnce(&core::Meter) -> Result<ContinuationOutcome, Diagnostic>,
) -> Result<TemporalContinuationReport, Diagnostic> {
    let meter = core::Meter::new(Some(work_limit.unwrap_or(DEFAULT_WORK_LIMIT)));
    let outcome = match run(&meter) {
        Ok(outcome) => outcome,
        Err(error) if error.kind == DiagnosticKind::Cutoff => ContinuationOutcome::Cutoff,
        Err(error) => return Err(error),
    };
    Ok(TemporalContinuationReport {
        outcome,
        work: meter.work(),
    })
}

fn continue_with_meter(
    selected: &Selection,
    payload: TemporalTrace,
    request: &TemporalContinuationRequest<'_>,
    session: Option<&mut core::TemporalGraphSession>,
    meter: &core::Meter,
) -> Result<ContinuationOutcome, Diagnostic> {
    let info = selection(selected, request.scenario, request.property);
    if payload.model != info.model || selected.atoms != request.instance.scope {
        return Err(bad_trace(
            "continuation trace model or scope does not match",
        ));
    }
    let SelectedQuery::Temporal {
        model,
        query,
        response_binders,
        ..
    } = &selected.plan
    else {
        return Err(bad_trace("continuation requires a temporal query"));
    };
    validate_lasso_indices(&payload)?;
    let prefix = payload
        .witness
        .steps
        .get(..request.through)
        .ok_or_else(|| bad_trace("continuation prefix position is outside the trace"))?;
    let decoded = DecodedLasso::read(
        selected,
        &payload.bindings,
        &payload.witness,
        &payload.lasso,
        meter,
    )?;
    let steps = temporal_steps(selected, &payload.witness, meter).collect::<Result<_, _>>()?;
    let original = core::Lasso {
        initial: decoded.initial,
        steps,
        loop_start: payload.lasso.loop_start as usize,
        trigger: payload.lasso.trigger as usize,
        response: 0,
        bindings: decoded.grounding,
    };
    let branch = decode_temporal_step(selected, request.selected, meter).map_err(replay_input)?;
    let outcome = match session {
        Some(session) => session.continue_pinned_lasso(
            query,
            &decoded.constants,
            &original,
            request.through,
            &branch,
            meter,
        ),
        None => model.continue_pinned_lasso(
            query,
            &decoded.constants,
            &original,
            request.through,
            &branch,
            meter,
        ),
    }
    .map_err(|error| replay_error(error, meter.work()))?;
    match outcome {
        core::TemporalContinuation::Disabled => Ok(ContinuationOutcome::Disabled),
        core::TemporalContinuation::NotYetTriggered => Ok(ContinuationOutcome::NotYetTriggered),
        core::TemporalContinuation::Discharged => Ok(ContinuationOutcome::Discharged),
        core::TemporalContinuation::NoFairFailure => Ok(ContinuationOutcome::NoFairFailure),
        core::TemporalContinuation::Failure(extended) => {
            let (mut witness, lasso) = temporal_witness(selected, response_binders, extended)?;
            // Preserve the original portable prefix and the selected edge. The
            // core already checked the complete witness after typed decoding.
            witness.initial = payload.witness.initial;
            witness.steps[..request.through].clone_from_slice(prefix);
            witness.steps[request.through].clone_from(request.selected);
            let trace = encode(
                super::TEMPORAL_VERSION,
                TemporalPayload {
                    base: Payload {
                        source_sha256: &payload.source_sha256,
                        model: &payload.model,
                        scenario: &payload.scenario,
                        property: &payload.property,
                        bindings: &payload.bindings,
                        witness: &witness,
                    },
                    lasso: &lasso,
                },
            )?;
            Ok(ContinuationOutcome::FairFailure { trace })
        }
    }
}
