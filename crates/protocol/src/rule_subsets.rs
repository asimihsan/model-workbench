//! The bounded policy comparison attached to a rule sensitivity v3 report.

#[cfg(feature = "report-schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SubsetSummary {
    /// The only safeguards eligible to vary.
    pub rules: Vec<String>,
    pub scenarios: Vec<String>,
    pub properties: Vec<String>,
    pub policies: Vec<Policy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub enabled: Vec<String>,
    pub removed: Vec<String>,
    /// Positions of this setting in the enclosing report, one per scenario.
    pub rows: Vec<usize>,
    pub outcome: PolicyOutcome,
    pub completed_cells: usize,
    pub expected_cells: usize,
    pub absent_trigger_cells: usize,
    pub minimal_sufficient: bool,
    pub maximal_failing: bool,
    pub verified_failure: Option<FailureLocation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PolicyOutcome {
    Sufficient,
    Failing,
    Unresolved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct FailureLocation {
    /// Zero-based row and cell offsets in the enclosing report.
    pub row: usize,
    pub cell: usize,
}

/// Draft 2020-12 schema for the `subsets` field of a sensitivity v3 report.
#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<SubsetSummary>()
}
