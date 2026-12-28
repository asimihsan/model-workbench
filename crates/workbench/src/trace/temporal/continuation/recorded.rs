//! Check hypothetical fair futures of one replayed finite model path.

use model_workbench_protocol::recording::RECORDING_STEP_LIMIT;

use super::*;
use crate::{
    Binding, CompatiblePath, SessionInstance, bindings::decode, queries::decode_constants,
};

impl SessionInstance<'_> {
    /// Continue one grounded response from the last state of an exact model
    /// path. The obligation is (trigger state index, typed bindings).
    /// A fair failure extends this modeled path and does not extend the
    /// recorded implementation execution.
    pub fn continue_compatible_response(
        &self,
        document: &Document,
        path: &CompatiblePath,
        property: &str,
        (trigger, grounding): (usize, &[Binding]),
        options: &ReplayOptions,
    ) -> Result<TemporalContinuationReport, Diagnostic> {
        if document.source_sha256() != self.model().source_sha256()
            || path.source_sha256 != document.source_sha256()
            || path.scenario != self.model().scenario()
            || path.property != self.model().property()
            || &path.instance != self.configuration()
        {
            return Err(bad_trace("compatible path model selection differs"));
        }
        continuation_report(options.work_limit, |meter| {
            if path.steps.len() > RECORDING_STEP_LIMIT {
                return Err(Diagnostic::new(
                    DiagnosticKind::Cutoff,
                    "compatible path exceeds the step limit",
                ));
            }
            let selected = elaborate_with_storage(
                document.tree.root(),
                &path.scenario,
                property,
                options.storage,
            )?;
            let SelectedQuery::Temporal {
                model,
                query,
                response_binders,
            } = &selected.plan
            else {
                return Err(Diagnostic::new(
                    DiagnosticKind::Unsupported,
                    "expected a temporal response property",
                ));
            };
            if path.instance.scope != selected.atoms {
                return Err(bad_trace("response scope differs from the recorded path"));
            }
            let constants = decode_constants(&selected, &path.instance.bindings, meter)?;
            let values = decode(&selected.atoms, response_binders, grounding, meter)?;
            let initial = decode(&selected.atoms, &selected.variables, &path.initial, meter)
                .map_err(replay_input)?;
            let steps = path
                .steps
                .iter()
                .map(|step| decode_temporal_step(&selected, step, meter))
                .collect::<Result<Vec<_>, _>>()?;
            let result = model
                .continue_pinned_response(
                    query,
                    &constants,
                    &initial,
                    &steps,
                    (trigger, &values),
                    meter,
                )
                .map_err(|error| replay_error(error, meter.work()))?;
            match result {
                core::TemporalContinuation::Disabled => Ok(ContinuationOutcome::Disabled),
                core::TemporalContinuation::NotYetTriggered => {
                    Ok(ContinuationOutcome::NotYetTriggered)
                }
                core::TemporalContinuation::Discharged => Ok(ContinuationOutcome::Discharged),
                core::TemporalContinuation::NoFairFailure => Ok(ContinuationOutcome::NoFairFailure),
                core::TemporalContinuation::Failure(extended) => {
                    let (witness, lasso) = temporal_witness(&selected, response_binders, extended)?;
                    let trace = encode(
                        super::super::TEMPORAL_VERSION,
                        TemporalPayload {
                            base: Payload {
                                source_sha256: &path.source_sha256,
                                model: &selected.model_name,
                                scenario: &path.scenario,
                                property,
                                bindings: &path.instance.bindings,
                                witness: &witness,
                            },
                            lasso: &lasso,
                        },
                    )?;
                    Ok(ContinuationOutcome::FairFailure { trace })
                }
            }
        })
    }
}
