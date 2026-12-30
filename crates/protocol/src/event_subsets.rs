//! Per-guarantee evidence in an event sensitivity v1 report.
//! Decoding a claim does not verify the referenced model or trace.

#[cfg(feature = "report-schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Binding, rule_subsets::FailureLocation};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EventSwitch {
    pub name: String,
    /// The Boolean setting that permits the event.
    pub enabled_when: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EventSummary {
    pub switches: Vec<EventSwitch>,
    pub groups: Vec<EventGroup>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EventGroup {
    pub scenario: String,
    pub property: String,
    /// Every enabled set has a definitive result and every failure replayed.
    pub complete: bool,
    pub minimal_failing: Vec<MinimalFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct MinimalFailure {
    /// Names of enabled switches. The remaining selected events are disabled.
    pub enabled: Vec<String>,
    pub evidence: FailureLocation,
    /// Proper subsets that held without exercising the property trigger.
    pub absent_trigger_subsets: usize,
}

/// One matched comparison between two scenarios for the same guarantee.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EventComparison {
    pub first: String,
    pub second: String,
    pub property: String,
    /// Zero-based cell index in both referenced rows.
    pub cell: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter: Option<Binding>,
    pub assignments: Vec<MatchedAssignment>,
}

/// One original setting per scenario and the complete Boolean lattice per value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EventParameterSummary {
    pub baseline_rows: Vec<usize>,
    pub settings: Vec<ParameterizedEvents>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ParameterizedEvents {
    pub parameter: Binding,
    pub groups: Vec<EventGroup>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct MatchedAssignment {
    /// The referenced rows have identical typed event bindings.
    pub first_row: usize,
    pub second_row: usize,
    pub outcome: MatchedOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MatchedOutcome {
    BothHold,
    BothViolate,
    FirstOnlyViolates,
    SecondOnlyViolates,
    Unresolved,
}

/// Draft 2020-12 schema for the `events` field of an event sensitivity v1 report.
#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<EventSummary>()
}

/// Draft 2020-12 schema for the `event_comparisons` field of a v2 report.
#[cfg(feature = "report-schema")]
pub fn comparisons_schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Vec<EventComparison>>()
}

/// Draft 2020-12 schema for the `event_parameter` field of a v2 report.
#[cfg(feature = "report-schema")]
pub fn parameter_schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<EventParameterSummary>()
}
