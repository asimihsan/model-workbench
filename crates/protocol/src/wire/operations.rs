//! Request and reply associations shared by schema tooling and the gateway.

use serde::Serialize;

/// One wire route and its schema roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Operation {
    pub variant: &'static str,
    pub name: &'static str,
    pub request_root: &'static str,
    pub reply_root: &'static str,
}

/// Invoke an internal consumer with the portable operations and availability.
/// Feature attributes are resolved in the engine crate that expands them.
#[doc(hidden)]
#[macro_export]
macro_rules! wire_operations {
    ($define:ident) => {
        $define! {
            ResolveBundle => "resolve_bundle" ($crate::wire::bundle::BundleArguments<'static>),
                "wire-bundle-request", "wire-bundle-reply";
            CompareFairness => "compare_fairness" ($crate::wire::fairness::CompareFairnessArguments<'static>),
                "wire-fairness-request", "wire-fairness-comparison-reply";
            RelaxFairness => "relax_fairness" ($crate::wire::fairness::RelaxFairnessArguments<'static>),
                "wire-fairness-request", "wire-fairness-relaxation-reply";
            InspectFairness => "inspect_fairness" ($crate::wire::fairness::InspectFairnessArguments<'static>),
                "wire-fairness-request", "wire-fairness-inspection-reply";
            #[cfg(feature = "behavioral-reduction-study")]
            CheckReducedSafety => "check_reduced_safety" ($crate::wire::reduction::ReductionArguments<'static>),
                "wire-reduction-request", "wire-reduced-check-reply";
            #[cfg(feature = "behavioral-reduction-study")]
            InspectReduction => "inspect_reduction" ($crate::wire::reduction::ReductionArguments<'static>),
                "wire-reduction-request", "wire-reduction-plan-reply";
            InspectProperty => "inspect_property" ($crate::wire::observation::ObservationArguments<'static>),
                "wire-observation-request", "wire-property-influence-reply";
            Describe => "describe" ($crate::wire::describe::DescribeArguments<'static>),
                "wire-describe-request", "wire-describe-reply";
            #[cfg(feature = "branch-observation-study")]
            InvariantCoverage => "invariant_coverage" ($crate::wire::observation::ObservationArguments<'static>),
                "wire-observation-request", "wire-invariant-coverage-reply";
            #[cfg(feature = "branch-observation-study")]
            PendingCoverage => "pending_coverage" ($crate::wire::observation::ObservationArguments<'static>),
                "wire-observation-request", "wire-pending-coverage-reply";
            Check => "check" ($crate::wire::check::OrdinaryCheckArguments<'static>),
                "wire-check-request", "wire-ordinary-check-reply";
            #[cfg(feature = "shared-safety-study")]
            StudySafetyBatch => "study_safety_batch" ($crate::check::v2::StudyBatchArguments),
                "wire-study-safety-batch-request", "wire-study-safety-batch-v1";
            CheckPinned => "check_pinned" ($crate::wire::check::PinnedCheckArguments<'static>),
                "wire-check-request", "wire-ordinary-check-reply";
            CheckVerified => "check_verified" ($crate::wire::check::VerifiedCheckArguments<'static>),
                "wire-check-request", "wire-verified-check-reply";
            Contrast => "contrast" ($crate::wire::contrast::ContrastArguments<'static>),
                "wire-contrast-request", "wire-contrast-reply";
            Continuation => "continuation" ($crate::wire::continuation::ContinuationArguments<'static>),
                "wire-continuation-request", "wire-continuation-reply";
            #[cfg(feature = "model-session-study")]
            CheckRecording => "check_recording" ($crate::wire::recording::CheckRecordingArguments<'static>),
                "wire-recording-request", "wire-recording-check-reply";
            #[cfg(feature = "model-session-study")]
            RecordingResponse => "recording_response" ($crate::wire::recording::RecordingResponseArguments<'static>),
                "wire-recording-request", "wire-recording-response-reply";
            #[cfg(feature = "model-session-study")]
            RecordingContinuation => "recording_continuation" ($crate::wire::recording::RecordingContinuationArguments<'static>),
                "wire-recording-request", "wire-recording-continuation-reply";
            ShortenLoop => "shorten_loop" ($crate::wire::replay::ShortenLoopArguments<'static>),
                "wire-replay-request", "wire-shorten-loop-reply";
            ReplayDiagram => "replay_diagram" ($crate::wire::replay::ReplayDiagramArguments<'static>),
                "wire-replay-request", "wire-replay-diagram-reply";
            Replay => "replay" ($crate::wire::replay::ReplayArguments<'static>),
                "wire-replay-request", "wire-replay-reply";
        }
    };
}

macro_rules! schema_roots {
    ($(
        $(#[cfg($condition:meta)])?
        $variant:ident => $name:literal ($payload:ty), $request:literal, $reply:literal;
    )*) => {
        /// All portable contracts, including operations disabled in some engine builds.
        pub const WIRE_OPERATION_ROOTS: &[Operation] = &[
            $(Operation {
                variant: stringify!($variant),
                name: $name,
                request_root: $request,
                reply_root: $reply,
            },)*
        ];
    };
}

wire_operations!(schema_roots);
