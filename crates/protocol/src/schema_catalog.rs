//! Draft 2020-12 schema exports and their published encoding conventions.

use crate::{
    contrast, fairness, owned_enumeration,
    quality::{
        manifest::Manifest,
        v3::{ActionActivity, QualityReport},
    },
    recording::{ExternalRecording, ObservationMapping, RecordingCheck},
    review::{
        comparison::ComparisonInventory, scoped::ScopedInventory, verification::Verification,
    },
};
use schemars::{JsonSchema, Schema, generate::SchemaSettings};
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

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Entry {
    pub name: &'static str,
    pub direction: Direction,
    pub encoding: Encoding,
    pub retained: bool,
    pub reference: bool,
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

fn reference_schema<T: JsonSchema>() -> Schema {
    SchemaSettings::draft2020_12()
        .for_deserialize()
        .into_generator()
        .into_root_schema_for::<T>()
}

macro_rules! root {
    (@reference) => { false };
    (@reference $reference:literal) => { $reference };
    ($name:literal, $schema:expr, $direction:ident, $encoding:ident, $retained:literal $(, $reference:literal)?) => {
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
        "check-v2",
        crate::check::v2::single_schema,
        Serialize,
        SortedWithNewline,
        true,
        true
    ),
    root!(
        "check-all-v2",
        crate::check::v2::batch_schema,
        Serialize,
        SortedWithNewline,
        true,
        true
    ),
    root!(
        "recording",
        reference_schema::<ExternalRecording>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "recording-mapping",
        reference_schema::<ObservationMapping>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "recording-report",
        reference_schema::<RecordingCheck>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "operation-mapping-v1",
        reference_schema::<crate::recording::operations::OperationMapping>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "operation-recording-check-v1",
        reference_schema::<crate::recording::operations::OperationRecordingCheck>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "quality-manifest",
        reference_schema::<Manifest>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "quality-action-activity",
        reference_schema::<ActionActivity>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "quality-report",
        reference_schema::<QualityReport>,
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
        reference_schema::<fairness::relaxation::SelectedEvidence>,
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
        reference_schema::<crate::replay_fairness::Explanation>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "loop-shortening-v1",
        reference_schema::<crate::shortening::Report>,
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
        reference_schema::<crate::replay_fairness::Disabling>,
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
        reference_schema::<crate::property_observations::Report>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "property-influence-v1",
        reference_schema::<crate::property_influence::Report>,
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
        reference_schema::<crate::reduced_safety::portable::Run<'static>>,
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
        reference_schema::<contrast::distinguish::Report<'static>>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "distinguishing-lasso-v1",
        reference_schema::<contrast::distinguish_temporal::Report<'static>>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "skill-manifest-v1",
        reference_schema::<crate::skill::Manifest<'static>>,
        Deserialize,
        Native,
        false
    ),
    root!(
        "review-inventory-v1",
        reference_schema::<crate::review::Inventory<'static>>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "review-inventory-v2",
        reference_schema::<crate::review::conformance::ConformanceInventory<'static>>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "review-inventory-v3",
        reference_schema::<ComparisonInventory<'static>>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "review-inventory-v4",
        reference_schema::<ScopedInventory<'static>>,
        Deserialize,
        Native,
        true
    ),
    root!(
        "review-verification-v1",
        reference_schema::<Verification>,
        Deserialize,
        Native,
        true
    ),
];
