//! Per-guarantee evidence in an event sensitivity v1 report.
//! Decoding a claim does not verify the referenced model or trace.

#[cfg(feature = "report-schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::rule_subsets::FailureLocation;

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

/// Draft 2020-12 schema for the `events` field of an event sensitivity v1 report.
#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<EventSummary>()
}
