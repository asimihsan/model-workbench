//! Version 1 check payload embedded in legacy single, batch and comparison reports.
//! Decoding a payload does not establish that its verdict is true.
use super::v2::{CheckStatistics, Coverage, ExecutionMode, GenerationEngine, Judgement};
use crate::{Instance, SelectionInfo, WorkUnits};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ExecutionInfo {
    pub mode: ExecutionMode,
    pub direct_initialization: bool,
    pub direct_actions: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Holds,
    Found,
    Violation,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    Cutoff,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Progress {
    InvariantCutoff {
        completed_instances: WorkUnits,
        #[serde(deserialize_with = "Deserialize::deserialize")]
        active: Option<ActiveProgress>,
    },
    TemporalCutoff {
        phase: String,
        graph_complete: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ActiveProgress {
    pub initial_states_complete: bool,
    pub discovered: WorkUnits,
    pub predicate_checked: WorkUnits,
    pub fully_expanded: WorkUnits,
    pub waiting: WorkUnits,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub partial_source: Option<PartialSource>,
    pub recent_checked_layers: Vec<Layer>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct PartialSource {
    pub ordinal: WorkUnits,
    pub depth: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Layer {
    pub depth: WorkUnits,
    pub states: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct CheckResult<'a> {
    pub selection: Cow<'a, SelectionInfo>,
    pub verdict: Verdict,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub expectation: Option<Verdict>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub judgement: Option<Judgement>,
    pub generation: GenerationEngine,
    pub coverage: Coverage,
    pub execution: ExecutionInfo,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub instance: Option<Cow<'a, Instance>>,
    pub has_witness: bool,
    pub stats: CheckStatistics,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub progress: Option<Progress>,
}
