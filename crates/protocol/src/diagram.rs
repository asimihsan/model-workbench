//! A presentation of one replay. Reading this record does not verify the execution.
use crate::{Lasso, SelectionInfo, WorkUnits};
use serde::{Deserialize, Serialize};

/// How much state a diagram shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DiagramDetail {
    /// Per step, the changes to the variables the style names (every change when it
    /// names none), and no bindings or initial-state dump.
    #[default]
    Explained,
    /// The bindings, the whole initial state, and every change at every step.
    Full,
}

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
