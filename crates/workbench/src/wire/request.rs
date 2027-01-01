//! Request decoding and the available operations for this feature profile.

use model_workbench_protocol::wire::bundle::BundleArguments;
use model_workbench_protocol::wire::continuation::ContinuationArguments;
use model_workbench_protocol::wire::fairness::{
    CompareFairnessArguments, InspectFairnessArguments, RelaxFairnessArguments,
};
use model_workbench_protocol::wire::observation::ObservationArguments;
#[cfg(feature = "model-session-study")]
use model_workbench_protocol::wire::recording::{
    CheckRecordingArguments, RecordingContinuationArguments, RecordingResponseArguments,
};
#[cfg(feature = "behavioral-reduction-study")]
use model_workbench_protocol::wire::reduction::ReductionArguments;
use serde::{Deserialize, Serialize};

use super::{Diagnostic, DiagnosticKind, WIRE_BYTE_LIMIT, bad};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Operation {
    pub variant: &'static str,
    pub name: &'static str,
}

macro_rules! requests {
    ($($(#[cfg($condition:meta)])? $variant:ident => $name:literal $(($payload:ty))? $({$($fields:tt)*})?,)*) => {
        #[derive(Deserialize)]
        #[serde(tag = "operation", deny_unknown_fields)]
        pub(super) enum Request {
            $($(#[cfg($condition)])? #[serde(rename = $name)] $variant $(($payload))? $({$($fields)*})?,)*
        }

        pub const OPERATIONS: &[Operation] = &[
            $($(#[cfg($condition)])? Operation { variant: stringify!($variant), name: $name },)*
        ];
    };
}

requests! {
    ResolveBundle => "resolve_bundle" (BundleArguments<'static>),
    CompareFairness => "compare_fairness" (CompareFairnessArguments<'static>),
    RelaxFairness => "relax_fairness" (RelaxFairnessArguments<'static>),
    InspectFairness => "inspect_fairness" (InspectFairnessArguments<'static>),
    #[cfg(feature = "behavioral-reduction-study")]
    CheckReducedSafety => "check_reduced_safety" (ReductionArguments<'static>),
    #[cfg(feature = "behavioral-reduction-study")]
    InspectReduction => "inspect_reduction" (ReductionArguments<'static>),
    InspectProperty => "inspect_property" (ObservationArguments<'static>),
    Describe => "describe" (model_workbench_protocol::wire::describe::DescribeArguments<'static>),
    #[cfg(feature = "branch-observation-study")]
    InvariantCoverage => "invariant_coverage" (ObservationArguments<'static>),
    #[cfg(feature = "branch-observation-study")]
    PendingCoverage => "pending_coverage" (ObservationArguments<'static>),
    Check => "check" (model_workbench_protocol::wire::check::OrdinaryCheckArguments<'static>),
    #[cfg(feature = "shared-safety-study")]
    StudySafetyBatch => "study_safety_batch" (model_workbench_protocol::check::v2::StudyBatchArguments),
    CheckPinned => "check_pinned" (model_workbench_protocol::wire::check::PinnedCheckArguments<'static>),
    CheckVerified => "check_verified" (model_workbench_protocol::wire::check::VerifiedCheckArguments<'static>),
    Contrast => "contrast" (model_workbench_protocol::wire::contrast::ContrastArguments<'static>),
    Continuation => "continuation" (ContinuationArguments<'static>),
    #[cfg(feature = "model-session-study")]
    CheckRecording => "check_recording" (CheckRecordingArguments<'static>),
    #[cfg(feature = "model-session-study")]
    RecordingResponse => "recording_response" (RecordingResponseArguments<'static>),
    #[cfg(feature = "model-session-study")]
    RecordingContinuation => "recording_continuation" (RecordingContinuationArguments<'static>),
    ShortenLoop => "shorten_loop" (model_workbench_protocol::wire::replay::ShortenLoopArguments<'static>),
    ReplayDiagram => "replay_diagram" (model_workbench_protocol::wire::replay::ReplayDiagramArguments<'static>),
    Replay => "replay" (model_workbench_protocol::wire::replay::ReplayArguments<'static>),
}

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
