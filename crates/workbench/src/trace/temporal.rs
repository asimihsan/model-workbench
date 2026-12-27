mod continuation;

pub use continuation::{
    ContinuationOutcome, TemporalContinuationReport, TemporalContinuationRequest,
    TemporalContinuationSession, continue_temporal,
};

use super::*;
use crate::{Lasso, STUTTER_ACTION};
use serde_json::Value as Json;

#[derive(Serialize)]
pub(super) struct TemporalPayload<'a> {
    #[serde(flatten)]
    pub(super) base: Payload<'a>,
    pub(super) lasso: &'a Lasso,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemporalTrace {
    source_sha256: String,
    model: String,
    scenario: String,
    property: String,
    bindings: Vec<Binding>,
    witness: Witness,
    lasso: Lasso,
}

impl TemporalTrace {
    pub(super) fn payload(&self) -> TemporalPayload<'_> {
        TemporalPayload {
            base: Payload {
                source_sha256: &self.source_sha256,
                model: &self.model,
                scenario: &self.scenario,
                property: &self.property,
                bindings: &self.bindings,
                witness: &self.witness,
            },
            lasso: &self.lasso,
        }
    }
}

fn read_payload(document: &Document, bytes: &[u8]) -> Result<TemporalTrace, Diagnostic> {
    if bytes.len() > TRACE_BYTE_LIMIT {
        return Err(bad_trace(format!("trace exceeds {TRACE_BYTE_LIMIT} bytes")));
    }
    check_record_shapes(bytes)?;
    let Envelope {
        version,
        sha256,
        payload,
    } = serde_json::from_slice::<Envelope<TemporalTrace>>(bytes)
        .map_err(|error| bad_trace(format!("invalid temporal trace JSON: {error}")))?;
    if version != TEMPORAL_VERSION {
        return Err(bad_trace("invalid temporal trace version"));
    }
    if digest(&payload.payload()).map_err(|error| bad_trace(error.to_string()))? != sha256 {
        return Err(bad_trace("trace payload digest mismatch"));
    }
    if payload.source_sha256 != document.source_sha256 {
        return Err(bad_trace("trace source digest does not match this model"));
    }
    Ok(payload)
}

fn validate_lasso_indices(payload: &TemporalTrace) -> Result<(), Diagnostic> {
    let trigger = payload.lasso.trigger as usize;
    let loop_start = payload.lasso.loop_start as usize;
    if trigger > loop_start || loop_start >= payload.witness.steps.len() {
        return Err(bad_trace(
            "lasso requires a trigger in the prefix and a nonempty loop",
        ));
    }
    Ok(())
}

pub(crate) fn validate_temporal_trace_identity(
    document: &Document,
    bytes: &[u8],
    selection: &crate::SelectionInfo,
    instance: Option<&Instance>,
) -> Result<(), Diagnostic> {
    let payload = read_payload(document, bytes)?;
    let bindings = instance.map_or(selection.bindings.as_slice(), |pin| pin.bindings.as_slice());
    if payload.model != selection.model
        || payload.scenario != selection.scenario
        || payload.property != selection.property
        || payload.bindings != bindings
    {
        return Err(bad_trace(
            "baseline trace does not match the selected query and instance",
        ));
    }
    validate_lasso_indices(&payload)
}

pub(super) fn replay<const EXPLAIN: bool>(
    document: &Document,
    bytes: &[u8],
    limit: u64,
    storage: core::StorageMode,
    details: Option<&mut ReplayDetails>,
) -> Result<ObservedReplay, Diagnostic> {
    let payload = read_payload(document, bytes)?;
    let guard_elaboration = details
        .as_ref()
        .filter(|details| details.guards.is_some())
        .map(|_| crate::elaborate::Elaboration::read(document.tree.root()))
        .transpose()
        .map_err(replay_input)?;
    let selected = if let Some(elaboration) = &guard_elaboration {
        elaboration.select(&payload.scenario, &payload.property, storage)
    } else {
        elaborate_with_storage(
            document.tree.root(),
            &payload.scenario,
            &payload.property,
            storage,
        )
    }
    .map_err(replay_input)?;
    let info = selection(&selected, &payload.scenario, &payload.property);
    if payload.model != info.model {
        return Err(bad_trace("trace model does not match"));
    }
    let SelectedQuery::Temporal { model, query, .. } = &selected.plan else {
        return Err(bad_trace("v2 trace requires a temporal query"));
    };
    validate_lasso_indices(&payload)?;
    let meter = core::Meter::new(Some(limit));
    let decoded = DecodedLasso::read(
        &selected,
        &payload.bindings,
        &payload.witness,
        &payload.lasso,
        &meter,
    )?;
    let steps = temporal_steps(&selected, &payload.witness, &meter);
    let start = decoded.start(&payload.lasso);
    let verified = if let Some(details) = details {
        model
            .observe_pinned_lasso_transitions(query, &decoded.constants, start, steps, &meter)
            .map(|(observed, disabling_edges)| {
                if let Some((limit, report)) = &mut details.guards {
                    *report = super::guard::diagnose(
                        super::guard::GuardReplay {
                            elaboration: guard_elaboration
                                .as_ref()
                                .expect("requested guard diagnostics"),
                            selected: &selected,
                            model,
                            constants: &decoded.constants,
                            witness: &payload.witness,
                        },
                        &observed,
                        &disabling_edges,
                        *limit,
                    );
                }
                details.disabling_edges = disabling_edges;
                Some(observed)
            })
    } else if EXPLAIN {
        model
            .observe_pinned_lasso(query, &decoded.constants, start, steps, &meter)
            .map(Some)
    } else {
        model
            .validate_pinned_lasso(query, &decoded.constants, start, steps, &meter)
            .map(|()| None)
    };
    let fairness = verified
        .map_err(|error| match error {
            core::ReplayFailure::Decode(error) => error,
            core::ReplayFailure::Validation(error) => replay_error(error, meter.work()),
        })?
        .map(|observed| explain(&selected, observed));
    Ok(ObservedReplay {
        report: ReplayReport {
            selection: info,
            instance: Instance {
                scope: selected.atoms,
                bindings: payload.bindings,
            },
            witness: payload.witness,
            lasso: Some(payload.lasso),
            work: meter.work(),
        },
        fairness,
    })
}

fn explain(selected: &Selection, observed: core::ReplayFairness) -> ReplayFairness {
    ReplayFairness {
        loop_start: observed.loop_start,
        loop_positions: observed.loop_positions,
        shown_positions: observed.shown_positions(),
        grounded_rules: observed.grounded_rules,
        rules: observed
            .rules
            .into_iter()
            .enumerate()
            .map(|(rule, data)| {
                let action = &selected.actions[data.action];
                let reason = if data.satisfied_count > 0 {
                    ReplayFairnessReason::SatisfyingStatePair
                } else {
                    match data.kind {
                        FairnessKind::Weak => ReplayFairnessReason::WeakNotContinuouslyEnabled,
                        FairnessKind::Strong => ReplayFairnessReason::StrongNeverEnabledInLoop,
                    }
                };
                ReplayFairnessRule {
                    rule,
                    action: action.name.clone(),
                    arguments: crate::report::bindings(
                        &selected.atoms,
                        &action.parameters,
                        data.arguments,
                    ),
                    kind: data.kind,
                    enabled_count: data.enabled_count,
                    satisfied_count: data.satisfied_count,
                    reason,
                    positions: data.positions,
                }
            })
            .collect(),
    }
}

struct DecodedLasso {
    constants: Vec<core::Value>,
    initial: core::State,
    grounding: Vec<core::Value>,
}

impl DecodedLasso {
    fn read(
        selected: &Selection,
        bindings: &[Binding],
        witness: &Witness,
        lasso: &Lasso,
        meter: &core::Meter,
    ) -> Result<Self, Diagnostic> {
        let SelectedQuery::Temporal {
            response_binders, ..
        } = &selected.plan
        else {
            return Err(bad_trace("v2 trace requires a temporal query"));
        };
        let constants =
            crate::queries::decode_constants(selected, bindings, meter).map_err(replay_input)?;
        let initial = decode(
            &selected.atoms,
            &selected.variables,
            &witness.initial,
            meter,
        )
        .map_err(replay_input)?;
        let grounding = decode(&selected.atoms, response_binders, &lasso.grounding, meter)
            .map_err(replay_input)?;
        Ok(Self {
            constants,
            initial,
            grounding,
        })
    }

    fn start(&self, lasso: &Lasso) -> core::LassoStart<'_> {
        core::LassoStart {
            initial: &self.initial,
            trigger: lasso.trigger as usize,
            loop_start: lasso.loop_start as usize,
            response: 0,
            bindings: &self.grounding,
        }
    }
}

fn temporal_steps<'a>(
    selected: &'a Selection,
    witness: &'a Witness,
    meter: &'a core::Meter,
) -> impl Iterator<Item = Result<core::TemporalStep, Diagnostic>> + 'a {
    witness
        .steps
        .iter()
        .map(move |step| decode_temporal_step(selected, step, meter).map_err(replay_input))
}

pub(crate) fn assess_replayed_lasso(
    selected: &Selection,
    replay: &ReplayReport,
    meter: &core::Meter,
) -> Result<core::LassoAssessment, Diagnostic> {
    let SelectedQuery::Temporal { model, query, .. } = &selected.plan else {
        return Err(bad_trace("assessment requires a temporal query"));
    };
    let lasso = replay
        .lasso
        .as_ref()
        .ok_or_else(|| bad_trace("assessment requires a lasso"))?;
    let decoded = DecodedLasso::read(
        selected,
        &replay.instance.bindings,
        &replay.witness,
        lasso,
        meter,
    )?;
    model
        .assess_pinned_lasso(
            query,
            &decoded.constants,
            decoded.start(lasso),
            temporal_steps(selected, &replay.witness, meter),
            meter,
        )
        .map_err(|error| match error {
            core::ReplayFailure::Decode(error) => error,
            core::ReplayFailure::Validation(error) => replay_error(error, meter.work()),
        })
}

fn decode_temporal_step(
    selected: &Selection,
    step: &crate::Step,
    meter: &core::Meter,
) -> Result<core::TemporalStep, Diagnostic> {
    if step.action == STUTTER_ACTION {
        charge_decode(meter)?;
        if !step.arguments.is_empty() {
            return Err(bad_trace("stutter cannot have arguments"));
        }
        decode(
            &selected.atoms,
            &selected.variables,
            &step.destination,
            meter,
        )
        .map(core::TemporalStep::Stutter)
    } else {
        decode_edge(selected, step, meter).map(core::TemporalStep::Named)
    }
}

// Check the object shape separately and then deserialize the original bytes.
// The typed reader still detects duplicate fields before any normalization.
fn check_record_shapes(bytes: &[u8]) -> Result<(), Diagnostic> {
    let root: Json = serde_json::from_slice(bytes)
        .map_err(|error| bad_trace(format!("invalid temporal trace JSON: {error}")))?;
    let payload = &root["payload"];
    let witness = &payload["witness"];
    let lasso = &payload["lasso"];
    let steps = witness["steps"].as_array();
    if root.is_object()
        && payload.is_object()
        && witness.is_object()
        && lasso.is_object()
        && binding_shapes(&payload["bindings"])
        && binding_shapes(&witness["initial"])
        && binding_shapes(&lasso["grounding"])
        && steps.is_some_and(|steps| {
            steps.iter().all(|step| {
                step.is_object()
                    && binding_shapes(&step["arguments"])
                    && binding_shapes(&step["destination"])
            })
        })
    {
        return Ok(());
    }
    Err(bad_trace("temporal trace records must be JSON objects"))
}

fn binding_shapes(bindings: &Json) -> bool {
    bindings.as_array().is_some_and(|items| {
        items
            .iter()
            .all(|item| item.is_object() && value_shapes(&item["value"]))
    })
}

fn value_shapes(value: &Json) -> bool {
    let data = &value["value"];
    value.is_object() && match value["kind"].as_str() {
        Some("atom") => data.is_object(),
        Some("record" | "set" | "seq") => data.as_array().is_some_and(|items| items.iter().all(value_shapes)),
        Some("map") => data.as_array().is_some_and(|entries| entries.iter().all(|entry| {
            matches!(entry.as_array().map(Vec::as_slice), Some([key, value]) if value_shapes(key) && value_shapes(value))
        })),
        Some("bool" | "nat") => true,
        _ => false,
    }
}
