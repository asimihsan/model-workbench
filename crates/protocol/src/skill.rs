//! Versioned inventory for a packaged modeling skill.

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/skill/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Manifest<'a> {
    pub schema: Schema,
    pub name: String,
    pub engine: crate::check::v2::Engine<'a>,
    pub files: Vec<Member>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Member {
    pub path: String,
    pub sha256: String,
}
