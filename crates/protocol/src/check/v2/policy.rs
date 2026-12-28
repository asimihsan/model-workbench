use serde::{Deserialize, Serialize};

pub use crate::quality::v3::Judgement;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    #[default]
    Auto,
    Enumerate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ExecutionInfo {
    pub mode: ExecutionMode,
    pub direct_initialization: bool,
    pub direct_actions: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum GenerationEngine {
    #[default]
    Generic,
    Structured,
    Pinned,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    #[default]
    Labeled,
    Representatives,
    /// Enumerated assignments are representatives for unread axes.
    Projected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SolverMode {
    Auto,
    Exhaustive,
    Owned,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SolverEngine {
    Exhaustive,
    Owned,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SolverSelectionReason {
    Default,
    Explicit,
    ExistingCheckOptions,
    PinnedConfiguration,
    BehavioralQuery,
    TemporalQuery,
    SolverUnavailable,
    SmallSearchSpace,
    UnsupportedExpression,
    CompilationBounds,
    SupportedStructuralQuery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct SolverSelection {
    pub requested: Option<SolverMode>,
    pub selected: SolverEngine,
    pub reason: SolverSelectionReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Expectation {
    /// `check I in S expect holds`, for an invariant or temporal property.
    Holds,
    /// `check I in S expect violation`.
    Violation,
    /// `find reachable P in S expect found`.
    Found,
    /// `find reachable P in S expect unreachable`.
    Unreachable,
    /// `find instance P in S expect found`.
    InstanceFound,
    /// `find instance P in S expect not_found`.
    InstanceNotFound,
}
