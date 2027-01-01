//! Request decoding and the available operations for this feature profile.

use model_workbench_protocol::fairness::relaxation::{EvidenceOrdinal, supplied_evidence_ordinal};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

#[cfg(feature = "model-session-study")]
use super::recording_check;
use super::{Diagnostic, DiagnosticKind, WIRE_BYTE_LIMIT, bad, continuation, contrast};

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
    ResolveBundle => "resolve_bundle" {
        entry: String,
        bundle: Json,
    },
    CompareFairness => "compare_fairness" {
        source: String,
        scenarios: Vec<String>,
        #[serde(default, deserialize_with = "supplied_coordinates")]
        coordinates: Option<Vec<Vec<u8>>>,
        property: String,
        instance: Option<String>,
        work_limit: crate::WorkUnits,
        #[serde(default = "reuse_by_default")]
        reuse_graph: bool,
    },
    RelaxFairness => "relax_fairness" {
        #[serde(default, deserialize_with = "supplied_evidence_ordinal")]
        evidence_row: Option<EvidenceOrdinal>,
        source: String,
        scenario: String,
        property: String,
        instance: Option<String>,
        work_limit: crate::WorkUnits,
    },
    InspectFairness => "inspect_fairness" {
        source: String,
        scenario: String,
        property: String,
        instance: Option<String>,
        work_limit: crate::WorkUnits,
    },
    #[cfg(feature = "behavioral-reduction-study")]
    CheckReducedSafety => "check_reduced_safety" {
        source: String,
        request: model_workbench_protocol::reduction_plan::Request<'static>,
    },
    #[cfg(feature = "behavioral-reduction-study")]
    InspectReduction => "inspect_reduction" {
        source: String,
        request: model_workbench_protocol::reduction_plan::Request<'static>,
    },
    InspectProperty => "inspect_property" {
        source: String,
        scenario: String,
        property: String,
        work_limit: crate::WorkUnits,
    },
    Describe => "describe" (model_workbench_protocol::wire::describe::DescribeArguments<'static>),
    #[cfg(feature = "branch-observation-study")]
    InvariantCoverage => "invariant_coverage" {
        source: String,
        scenario: String,
        property: String,
        work_limit: crate::WorkUnits,
    },
    #[cfg(feature = "branch-observation-study")]
    PendingCoverage => "pending_coverage" {
        source: String,
        scenario: String,
        property: String,
        work_limit: crate::WorkUnits,
    },
    Check => "check" (model_workbench_protocol::wire::check::OrdinaryCheckArguments<'static>),
    #[cfg(feature = "shared-safety-study")]
    StudySafetyBatch => "study_safety_batch" (model_workbench_protocol::check::v2::StudyBatchArguments),
    CheckPinned => "check_pinned" (model_workbench_protocol::wire::check::PinnedCheckArguments<'static>),
    CheckVerified => "check_verified" (model_workbench_protocol::wire::check::VerifiedCheckArguments<'static>),
    Contrast => "contrast" {
        source: String,
        mode: contrast::Mode,
        baseline: String,
        alternative: String,
        property: String,
        instance: Option<String>,
        baseline_trace: Option<String>,
        #[serde(default)]
        observables: Vec<String>,
        state: Option<u32>,
        work_limit: Option<String>,
    },
    Continuation => "continuation" {
        source: String,
        scenario: String,
        property: String,
        instance: String,
        trace: String,
        through: u32,
        command: continuation::Command,
        work_limit: Option<String>,
    },
    #[cfg(feature = "model-session-study")]
    CheckRecording => "check_recording" {
        source: String,
        scenario: String,
        mapping_kind: recording_check::MappingKind,
        mapping: String,
        recording: String,
        work_limit: Option<String>,
    },
    #[cfg(feature = "model-session-study")]
    RecordingResponse => "recording_response" {
        source: String,
        recording_report: String,
        property: String,
        grounding: Json,
        work_limit: Option<String>,
    },
    #[cfg(feature = "model-session-study")]
    RecordingContinuation => "recording_continuation" {
        source: String,
        recording_report: String,
        property: String,
        grounding: Json,
        trigger: u32,
        work_limit: Option<String>,
    },
    ShortenLoop => "shorten_loop" {
        source: String,
        trace: String,
        work_limit: crate::WorkUnits,
    },
    ReplayDiagram => "replay_diagram" {
        #[serde(default)]
        detail: crate::DiagramDetail,
        source: String,
        trace: String,
        work_limit: Option<String>,
    },
    Replay => "replay" {
        #[serde(default)]
        explain_fairness: bool,
        guard_work_limit: Option<crate::WorkUnits>,
        source: String,
        trace: String,
        work_limit: Option<String>,
    },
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
    if json["operation"] == "replay_diagram" && json.get("detail").is_some_and(|v| !v.is_string()) {
        return Err(bad("diagram detail must be the string explained or full"));
    }
    if json["operation"] == "continuation" && !continuation::command_shape(&json["command"]) {
        return Err(bad(
            "continuation command and selected step must use JSON records",
        ));
    }
    if matches!(
        json["operation"].as_str(),
        Some("inspect_fairness" | "compare_fairness" | "relax_fairness")
    ) && json.get("instance").is_some_and(|v| !v.is_string())
    {
        return Err(bad(
            "a supplied fairness instance must be an artifact string",
        ));
    }
    #[cfg(feature = "behavioral-reduction-study")]
    if matches!(
        json["operation"].as_str(),
        Some("inspect_reduction" | "check_reduced_safety")
    ) && (!json["request"].is_object()
        || json["request"]["classes"]
            .as_array()
            .is_none_or(|items| items.iter().any(|item| !item.is_object()))
        || json["request"]
            .get("analysis_work_limit")
            .is_some_and(|limit| !limit.is_string()))
    {
        return Err(bad(
            "expected a reduction request with class records and decimal limits",
        ));
    }
    serde_json::from_value(json).map_err(|e| bad(format!("invalid request: {e}")))
}

pub(super) fn limit(value: Option<String>) -> Result<Option<u64>, Diagnostic> {
    value
        .map(|value| {
            let parsed = value
                .parse::<u64>()
                .map_err(|_| bad("work_limit requires a decimal u64 string"))?;
            if parsed.to_string() != value {
                return Err(bad("work_limit requires a canonical decimal u64 string"));
            }
            Ok(parsed)
        })
        .transpose()
}

fn reuse_by_default() -> bool {
    true
}

fn supplied_coordinates<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<Vec<u8>>>, D::Error> {
    Vec::<Vec<u8>>::deserialize(d).map(Some)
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
