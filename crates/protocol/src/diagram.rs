//! A presentation of one replay. Reading this record does not verify the execution.
use crate::{Lasso, SelectionInfo, WorkUnits};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Diagram {
    #[serde(rename = "replay_diagram_v1")]
    Replay {
        source_sha256: String,
        trace_sha256: String,
        selection: SelectionInfo,
        steps: usize,
        lasso: Option<Lasso>,
        work: WorkUnits,
        mermaid: String,
    },
}
