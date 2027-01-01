//! Request decoding and the available operations for this feature profile.

pub use model_workbench_protocol::wire::Operation;
use model_workbench_protocol::wire_operations;
use serde::Deserialize;

use super::{Diagnostic, DiagnosticKind, WIRE_BYTE_LIMIT, bad};

macro_rules! requests {
    ($(
        $(#[cfg($condition:meta)])?
        $variant:ident => $name:literal ($payload:ty), $request:literal, $reply:literal;
    )*) => {
        #[derive(Deserialize)]
        #[serde(tag = "operation", deny_unknown_fields)]
        pub(super) enum Request {
            $($(#[cfg($condition)])? #[serde(rename = $name)] $variant($payload),)*
        }

        pub const OPERATIONS: &[Operation] = &[
            $($(#[cfg($condition)])? Operation {
                variant: stringify!($variant),
                name: $name,
                request_root: $request,
                reply_root: $reply,
            },)*
        ];
    };
}

wire_operations!(requests);

pub(super) fn decode_request(request: &str) -> Result<Request, Diagnostic> {
    if request.len() > WIRE_BYTE_LIMIT {
        return Err(Diagnostic::new(
            DiagnosticKind::Cutoff,
            "wire request exceeds size limit",
        ));
    }
    let crate::strict_json::Strict(json) =
        serde_json::from_str(request).map_err(|e| bad(format!("invalid request JSON: {e}")))?;
    if !json.is_object()
        || json
            .get("filters")
            .is_some_and(|filters| !filters.is_object())
    {
        return Err(bad("request records must be JSON objects"));
    }
    serde_json::from_value(json).map_err(|e| bad(format!("invalid request: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inventory_matches_feature_gated_request_decoding() {
        let contains = |name| OPERATIONS.iter().any(|operation| operation.name == name);
        assert!(contains("describe"));
        assert_eq!(
            contains("inspect_reduction"),
            cfg!(feature = "behavioral-reduction-study")
        );
        assert_eq!(
            contains("pending_coverage"),
            cfg!(feature = "branch-observation-study")
        );
        assert_eq!(
            contains("check_recording"),
            cfg!(feature = "model-session-study")
        );
        assert_eq!(
            contains("study_safety_batch"),
            cfg!(feature = "shared-safety-study")
        );

        let request = r#"{"operation":"study_safety_batch","source":"m","filters":{"scenarios":[],"properties":[]},"share_safety":true}"#;
        assert_eq!(
            serde_json::from_str::<Request>(request).is_ok(),
            contains("study_safety_batch")
        );
    }
}
