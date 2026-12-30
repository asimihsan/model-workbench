use serde::{Deserialize, Serialize};

/// The selected effects suppressed in one hypothetical model variant.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EffectSuppression {
    pub action: String,
    pub targets: Vec<String>,
}

/// Draft 2020-12 schema for the `effect_suppression` selector in a derived row.
#[cfg(feature = "report-schema")]
pub fn effect_suppression_schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<EffectSuppression>()
}

/// Scope and per-setting results for a single tested rule removal or pair.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RuleRemovalComparison {
    pub removed: Vec<String>,
    pub outcome: RemovalOutcome,
    pub complete: bool,
    pub scenarios: Vec<RemovalScenario>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RemovalOutcome {
    Changed,
    Unchanged,
    Unresolved,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RemovalScenario {
    /// Zero-based row indices in the enclosing report.
    pub baseline_row: usize,
    pub removal_row: usize,
    /// Entries follow the property order of both referenced rows.
    pub measures: Vec<RemovalMeasures>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RemovalMeasures {
    pub verdict: MeasureChange,
    pub trigger: MeasureChange,
    pub fault_activation: MeasureChange,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MeasureChange {
    Unchanged,
    Changed,
    Unresolved,
    NotApplicable,
}

/// Draft 2020-12 schema for the `rule_removals` field of a v4 report.
#[cfg(feature = "report-schema")]
pub fn rule_removals_schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Vec<RuleRemovalComparison>>()
}
