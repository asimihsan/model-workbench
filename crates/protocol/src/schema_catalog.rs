//! Draft 2020-12 schema exports and their published encoding conventions.

use crate::{
    contrast, fairness, owned_enumeration,
    quality::{
        manifest::Manifest,
        v3::{ActionActivity, QualityReport},
    },
    recording::{ExternalRecording, ObservationMapping, RecordingCheck},
    report_schema::for_deserialize,
    review::{
        comparison::ComparisonInventory, scoped::ScopedInventory, verification::Verification,
    },
};
use schemars::Schema;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Serialize,
    Deserialize,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    Native,
    SortedWithNewline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceGroup {
    Check,
    Review,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Entry {
    pub name: &'static str,
    pub direction: Direction,
    pub encoding: Encoding,
    pub retained: bool,
    pub reference: Option<ReferenceGroup>,
    pub feature: &'static str,
    #[serde(skip)]
    schema: fn() -> Schema,
}

impl Entry {
    pub fn bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        let schema = (self.schema)();
        match self.encoding {
            Encoding::Native => serde_json::to_vec_pretty(&schema),
            Encoding::SortedWithNewline => {
                let mut bytes = serde_json::to_vec_pretty(&serde_json::to_value(&schema)?)?;
                bytes.push(b'\n');
                Ok(bytes)
            }
        }
    }
}

macro_rules! root {
    (@reference) => { None };
    (@reference $reference:ident) => { Some(ReferenceGroup::$reference) };
    ($name:literal, $schema:expr, $direction:ident, $encoding:ident, $retained:literal $(, $reference:ident)?) => {
        Entry {
            name: $name,
            schema: $schema,
            direction: Direction::$direction,
            encoding: Encoding::$encoding,
            retained: $retained,
            reference: root!(@reference $($reference)?),
            feature: "report-schema",
        }
    };
}

pub const ENTRIES: &[Entry] = &[
    root!(
        "worker-request",
        for_deserialize::<crate::worker::WorkerRequest>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "worker-response",
        for_deserialize::<crate::worker::WorkerResponse>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "check-v2",
        crate::check::v2::single_schema,
        Serialize,
        SortedWithNewline,
        true,
        Check
    ),
    root!(
        "check-all-v2",
        crate::check::v2::batch_schema,
        Serialize,
        SortedWithNewline,
        true,
        Check
    ),
    root!(
        "recording",
        for_deserialize::<ExternalRecording>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "recording-mapping",
        for_deserialize::<ObservationMapping>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "recording-report",
        for_deserialize::<RecordingCheck>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "operation-mapping-v1",
        for_deserialize::<crate::recording::operations::OperationMapping>,
        Deserialize,
        Native,
        true,
        Review
    ),
    root!(
        "operation-recording-check-v1",
        for_deserialize::<crate::recording::operations::OperationRecordingCheck>,
        Deserialize,
        Native,
        true,
        Review
    ),
    root!(
        "quality-manifest",
        for_deserialize::<Manifest>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "quality-action-activity",
        for_deserialize::<ActionActivity>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "quality-report",
        for_deserialize::<QualityReport>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "owned-enumeration-v1",
        owned_enumeration::schema,
        Serialize,
        Native,
        true
    ),
    root!(
        "fairness-evidence-v1",
        for_deserialize::<fairness::relaxation::SelectedEvidence>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "fairness-relaxation-v1",
        fairness::relaxation::schema,
        Serialize,
        Native,
        true
    ),
    root!("fairness-v1", fairness::v1::schema, Serialize, Native, true),
    root!(
        "fairness-assumptions-v1",
        fairness::v1::inspection_schema,
        Serialize,
        Native,
        true
    ),
    root!(
        "replay-fairness-v1",
        for_deserialize::<crate::replay_fairness::Explanation>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "loop-shortening-v1",
        for_deserialize::<crate::shortening::Report>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "replay-guards-v1",
        crate::replay_guards::schema,
        Serialize,
        Native,
        true
    ),
    root!(
        "replay-disabling-v1",
        for_deserialize::<crate::replay_fairness::Disabling>,
        Deserialize,
        Native,
        true
    ),
    root!("contrast-v1", contrast::v1::schema, Serialize, Native, true),
    root!(
        "contrast-batch-v1",
        contrast::v1::batch_schema,
        Serialize,
        Native,
        true
    ),
    root!(
        "enumeration-v1",
        crate::enumeration::schema,
        Serialize,
        Native,
        true
    ),
    root!(
        "proof-replay-v1",
        crate::proof_replay::schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "refinement-v1",
        crate::refinement::schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "refinement-mapping-v1",
        crate::refinement::mapping_schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "property-observations-v1",
        for_deserialize::<crate::property_observations::Report>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "property-influence-v1",
        for_deserialize::<crate::property_influence::Report>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "reduced-safety-check-v1",
        crate::reduced_safety::schema,
        Serialize,
        Native,
        false
    ),
    root!(
        "reduction-plan-v1",
        crate::reduction_plan::schema,
        Serialize,
        Native,
        false
    ),
    root!(
        "portable-reduced-safety-v1",
        for_deserialize::<crate::reduced_safety::portable::Run<'static>>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "reduced-safety-batch-v1",
        crate::reduced_safety_batch::schema,
        Serialize,
        Native,
        false
    ),
    root!(
        "rule-subsets-v3",
        crate::rule_subsets::schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "rule-removals-v4",
        crate::sensitivity::rule_removals_schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "event-subsets-v1",
        crate::event_subsets::schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "event-comparisons-v2",
        crate::event_subsets::comparisons_schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "event-parameter-v2",
        crate::event_subsets::parameter_schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "effect-suppression-v1",
        crate::sensitivity::effect_suppression_schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "distinguishing-schedule-v1",
        for_deserialize::<contrast::distinguish::Report<'static>>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "distinguishing-lasso-v1",
        for_deserialize::<contrast::distinguish_temporal::Report<'static>>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "skill-manifest-v1",
        for_deserialize::<crate::skill::Manifest<'static>>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "review-inventory-v1",
        for_deserialize::<crate::review::Inventory<'static>>,
        Deserialize,
        Native,
        true,
        Review
    ),
    root!(
        "review-inventory-v2",
        for_deserialize::<crate::review::conformance::ConformanceInventory<'static>>,
        Deserialize,
        Native,
        true,
        Review
    ),
    root!(
        "review-inventory-v3",
        for_deserialize::<ComparisonInventory<'static>>,
        Deserialize,
        Native,
        true,
        Review
    ),
    root!(
        "review-inventory-v4",
        for_deserialize::<ScopedInventory<'static>>,
        Deserialize,
        Native,
        true,
        Review
    ),
    root!(
        "review-verification-v1",
        for_deserialize::<Verification>,
        Deserialize,
        Native,
        true,
        Review
    ),
    root!(
        "tool-describe-arguments",
        for_deserialize::<crate::tools::describe::DescribeToolArguments>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "tool-ordinary-check-arguments",
        for_deserialize::<crate::tools::ordinary_check::OrdinaryCheckToolArguments>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "tool-verified-check-arguments",
        for_deserialize::<crate::tools::verified_check::VerifiedCheckToolArguments>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "wire-check-request",
        crate::wire::check::request_schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "wire-describe-reply",
        crate::report_schema::for_serialize::<
            crate::wire::WireReply<crate::wire::describe::DescribeReport<'static>>,
        >,
        Serialize,
        Native,
        false
    ),
    root!(
        "wire-describe-request",
        crate::wire::describe::request_schema,
        Deserialize,
        Native,
        false
    ),
    root!(
        "wire-ordinary-check-reply",
        crate::report_schema::for_serialize::<
            crate::wire::WireReply<crate::wire::check::OrdinaryCheckReport<'static>>,
        >,
        Serialize,
        Native,
        false
    ),
    root!(
        "wire-reply",
        crate::report_schema::for_serialize::<crate::wire::WireReply<serde_json::Value>>,
        Serialize,
        Native,
        false
    ),
    root!(
        "wire-verified-check-reply",
        crate::report_schema::for_serialize::<
            crate::wire::WireReply<crate::wire::check::VerifiedCheckReport<'static>>,
        >,
        Serialize,
        Native,
        false
    ),
    root!(
        "wire-study-safety-batch-v1",
        crate::report_schema::for_serialize::<
            crate::wire::WireReply<crate::check::v2::StudyBatchReport<'static>>,
        >,
        Serialize,
        Native,
        false
    ),
    root!(
        "wire-study-safety-batch-request",
        for_deserialize::<crate::check::v2::StudyBatchRequest>,
        Deserialize,
        Native,
        false
    ),
];
