//! Canonical bytes for a concrete finite or temporal check witness.
use super::{FINITE_VERSION, Payload, TEMPORAL_VERSION, encode, temporal};
use crate::{Diagnostic, Instance, Lasso, SelectionInfo, Witness};

pub(crate) fn encode_witness(
    source_sha256: &str,
    selection: &SelectionInfo,
    instance: &Instance,
    witness: &Witness,
    lasso: Option<&Lasso>,
) -> Result<Vec<u8>, Diagnostic> {
    let payload = Payload {
        source_sha256,
        model: &selection.model,
        scenario: &selection.scenario,
        property: &selection.property,
        bindings: &instance.bindings,
        witness,
    };
    if let Some(lasso) = lasso {
        encode(
            TEMPORAL_VERSION,
            temporal::TemporalPayload {
                base: payload,
                lasso,
            },
        )
    } else {
        encode(FINITE_VERSION, payload)
    }
}

// Use the trace decoders for legacy positional records too. This checks the
// transport after replay. It resolves the declared selection without rerunning the search.
pub(crate) fn matches_replay_payload(
    document: &crate::Document,
    trace: &[u8],
    report: &serde_json::Value,
    storage: crate::StorageMode,
) -> bool {
    let matches = |payload: Payload<'_>, lasso: Option<&Lasso>| {
        let Ok(selected) = super::elaborate_with_storage(
            document.tree.root(),
            payload.scenario,
            payload.property,
            storage,
        ) else {
            return false;
        };
        let selection = super::selection(&selected, payload.scenario, payload.property);
        report["kind"] == "replay"
            && selection.model == payload.model
            && report["selection"] == serde_json::json!(selection)
            && report["selection"]["scope"] == report["instance"]["scope"]
            && report["instance"]["bindings"] == serde_json::json!(payload.bindings)
            && report["witness"] == serde_json::json!(payload.witness)
            && report.get("lasso") == Some(&serde_json::json!(lasso))
    };
    match report.get("lasso") {
        Some(serde_json::Value::Null) => super::read_finite_payload(document, trace)
            .is_ok_and(|payload| matches(payload.payload(), None)),
        Some(serde_json::Value::Object(_)) => {
            temporal::read_payload(document, trace).is_ok_and(|trace| {
                let payload = trace.payload();
                matches(payload.base, Some(payload.lasso))
            })
        }
        _ => false,
    }
}
