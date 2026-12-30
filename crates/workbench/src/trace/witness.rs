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
