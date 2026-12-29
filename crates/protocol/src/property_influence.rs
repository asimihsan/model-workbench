//! Potential typed dependencies, without a reachability or causality claim.

use serde::{Deserialize, Serialize};

use crate::{WorkUnits, property_observations, quality::v3::DiagnosticKind};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub schema: Schema,
    pub observations: property_observations::Report,
    pub influence: Influence,
    pub analysis_work: WorkUnits,
    pub analysis_work_limit: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/property-influence/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Influence {
    Known {
        upstream_state: Vec<String>,
        initializer: Reads,
        facts: Vec<Reads>,
        actions: Vec<Action>,
    },
    Unknown {
        diagnostic: DiagnosticKind,
        message: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Reads {
    pub constants: Vec<String>,
    pub current: Vec<String>,
    pub next: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Update {
        name: String,
        guard: Reads,
        writes: Vec<Write>,
    },
    Relation {
        name: String,
        predicate: Reads,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Write {
    pub target: String,
    pub reads: Reads,
}
