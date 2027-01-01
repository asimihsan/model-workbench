//! Request decoding and the available operations for this feature profile.

use model_workbench_protocol::fairness::relaxation::{EvidenceOrdinal, supplied_evidence_ordinal};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::{CanonicalRows, CheckOptions, Diagnostic, GenerationMode};

#[cfg(feature = "model-session-study")]
use super::recording_check;
use super::{continuation, contrast, limit};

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
    Describe => "describe" {
        source: String,
        #[serde(default)]
        include_variables: bool,
        #[serde(default)]
        include_fairness_groups: bool,
        #[serde(default)]
        include_reduction_choices: bool,
        #[serde(default)]
        include_locations: bool,
        #[serde(default)]
        include_action_locations: bool,
        #[serde(default)]
        filters: model_workbench_protocol::check::v2::BatchFilters,
    },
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
    Check => "check" {
        #[serde(default)]
        include_trace: bool,
        #[serde(default)]
        include_instance: bool,
        source: String,
        scenario: String,
        property: String,
        #[serde(default)]
        options: Options,
    },
    #[cfg(feature = "shared-safety-study")]
    StudySafetyBatch => "study_safety_batch" (model_workbench_protocol::check::v2::StudyBatchArguments),
    CheckPinned => "check_pinned" {
        source: String,
        scenario: String,
        property: String,
        instance: String,
        #[serde(default)]
        options: Options,
    },
    CheckVerified => "check_verified" {
        source: String,
        scenario: String,
        property: String,
        solver: model_workbench_protocol::check::v2::SolverMode,
        instance: Option<String>,
        #[serde(default)]
        options: Options,
    },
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

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Options {
    work_limit: Option<String>,
    #[serde(default)]
    generation: GenerationMode,
    symmetry: Option<CanonicalRows>,
    #[serde(default)]
    execution: crate::ExecutionMode,
}
impl Options {
    pub(super) fn decode(self, storage: crate::StorageMode) -> Result<CheckOptions, Diagnostic> {
        Ok(CheckOptions {
            storage,
            work_limit: limit(self.work_limit)?,
            generation: self.generation,
            symmetry: self.symmetry,
            execution: self.execution,
        })
    }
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
