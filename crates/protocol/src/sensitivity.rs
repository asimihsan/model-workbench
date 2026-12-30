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
