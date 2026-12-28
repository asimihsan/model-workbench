use serde::{Deserialize, Serialize, de};
use serde_json::Value;

use crate::strict_json::Strict;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RefinementMapping {
    pub fields: Vec<RefinementField>,
    pub actions: Vec<RefinementAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RefinementField {
    pub concrete: String,
    pub abstract_field: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RefinementAction {
    pub concrete: String,
    pub target: RefinementTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RefinementTarget {
    Stutter {},
    Named {
        action: String,
        arguments: Vec<RefinementArgument>,
        allow_stutter: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(
    tag = "kind",
    content = "name",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum RefinementArgument {
    SourceField(String),
    TargetField(String),
    ActionArgument(String),
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum MappingSchema {
    #[serde(rename = "model-workbench/refinement-mapping/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct MappingDocument {
    pub schema: MappingSchema,
    pub mapping: RefinementMapping,
}

impl MappingDocument {
    /// Decode a mapping document. Field and action resolution requires both models.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let Strict(value) = serde_json::from_slice(bytes)?;
        if !value.is_object() || !value["schema"].is_string() || !mapping_shape(&value["mapping"]) {
            return Err(de::Error::custom("expected a refinement mapping object"));
        }
        serde_json::from_value(value)
    }
}

pub(super) fn mapping_shape(value: &Value) -> bool {
    value.is_object()
        && value["fields"]
            .as_array()
            .is_some_and(|fields| fields.iter().all(Value::is_object))
        && value["actions"].as_array().is_some_and(|actions| {
            actions.iter().all(|row| {
                row.is_object()
                    && row["target"].is_object()
                    && (row["target"]["kind"] != "named"
                        || row["target"]["arguments"]
                            .as_array()
                            .is_some_and(|args| args.iter().all(Value::is_object)))
            })
        })
}
