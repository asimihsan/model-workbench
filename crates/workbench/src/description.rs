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

pub use model_workbench_protocol::check::v2::QueryKind;

/// Describe bounded declarations without running a search or type elaboration.
/// Selected checks still perform full semantic validation.
pub fn describe(document: &Document) -> Result<ModelDescription, Diagnostic> {
    crate::elaborate::describe(document.tree.root())
}

/// Describe the selected query with the same declaration checks as a single check.
pub fn describe_query(
    document: &Document,
    scenario: &str,
    property: &str,
) -> Result<QueryDescription, Diagnostic> {
    crate::elaborate::describe_query(document.tree.root(), scenario, property)
}
