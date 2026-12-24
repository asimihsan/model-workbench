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

pub(super) fn replay(
    document: &Document,
    bytes: &[u8],
    limit: u64,
    storage: core::StorageMode,
) -> Result<ReplayReport, Diagnostic> {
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
    let selected = elaborate_with_storage(
        document.tree.root(),
        &payload.scenario,
        &payload.property,
        storage,
    )
    .map_err(replay_input)?;
    let info = selection(&selected, &payload.scenario, &payload.property);
    if payload.model != info.model {
        return Err(bad_trace("trace model does not match"));
    }
    let SelectedQuery::Temporal {
        model,
        query,
        response_binders,
    } = &selected.plan
    else {
        return Err(bad_trace("v2 trace requires a temporal query"));
    };
    let trigger = payload.lasso.trigger as usize;
    let loop_start = payload.lasso.loop_start as usize;
    if trigger > loop_start || loop_start >= payload.witness.steps.len() {
        return Err(bad_trace(
            "lasso requires a trigger in the prefix and a nonempty loop",
        ));
    }
    let meter = core::Meter::new(Some(limit));
    let constants = crate::queries::decode_constants(&selected, &payload.bindings, &meter)
        .map_err(replay_input)?;
    let initial = decode(
        &selected.atoms,
        &selected.variables,
        &payload.witness.initial,
        &meter,
    )
    .map_err(replay_input)?;
    let grounding = decode(
        &selected.atoms,
        response_binders,
        &payload.lasso.grounding,
        &meter,
    )
    .map_err(replay_input)?;
    let steps = payload
        .witness
        .steps
        .iter()
        .map(|step| decode_temporal_step(&selected, step, &meter).map_err(replay_input));
    let start = core::LassoStart {
        initial: &initial,
        trigger,
        loop_start,
        response: 0,
        bindings: &grounding,
    };
    model
        .validate_pinned_lasso(query, &constants, start, steps, &meter)
        .map_err(|error| match error {
            core::ReplayFailure::Decode(error) => error,
            core::ReplayFailure::Validation(error) => replay_error(error, meter.work()),
        })?;
    Ok(ReplayReport {
        selection: info,
        instance: Instance {
            scope: selected.atoms,
            bindings: payload.bindings,
        },
        witness: payload.witness,
        lasso: Some(payload.lasso),
        work: meter.work(),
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
