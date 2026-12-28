use std::borrow::Cow;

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initialization_fallback: Option<InitializationFallback>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum InitializationFallback {
    RequestedEnumeration,
    UnprovenTotality,
    UncertifiedDefinitions,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum GenerationMode {
    #[default]
    Auto,
    Generic,
    Structured,
    /// Search structural queries using one value for each unread constant.
    Projected,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CanonicalRows {
    pub keys: Vec<String>,
}

/// The operation declared by this particular scenario/property association.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum QueryKind {
    Structural,
    StructuralInvariant,
    Reachable,
    Invariant,
    TransitionInvariant,
    Temporal,
}

impl QueryKind {
    /// The words that start a query of this kind in source.
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Structural => "find instance",
            Self::Reachable => "find reachable",
            Self::StructuralInvariant
            | Self::Invariant
            | Self::TransitionInvariant
            | Self::Temporal => "check",
        }
    }
}

/// One valid scenario/property selection, not a Cartesian product of names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct QueryDescription<'a> {
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub kind: QueryKind,
    /// The outcome the query declares with `expect`, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expectation: Option<Expectation>,
}
