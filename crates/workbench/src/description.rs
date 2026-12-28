//! Declared query choices for callers that have not selected a check yet.
use serde::{Deserialize, Serialize};

use crate::{Diagnostic, Document};

/// The model name and source-ordered, explicitly declared query associations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelDescription {
    pub model: String,
    pub queries: Vec<QueryDescription>,
}

/// One valid scenario/property selection, not a Cartesian product of names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct QueryDescription {
    pub scenario: String,
    pub property: String,
    pub kind: QueryKind,
    /// The outcome the query declares with `expect`, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expectation: Option<crate::Expectation>,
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

/// Describe bounded declarations without running a search or type elaboration.
/// Selected checks still perform full semantic validation.
pub fn describe(document: &Document) -> Result<ModelDescription, Diagnostic> {
    crate::elaborate::describe(document.tree.root())
}
