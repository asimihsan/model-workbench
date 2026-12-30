//! Source navigation for a successfully described model. Locations are hints,
//! never executable edits or certificates of a successful check.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Locations {
    pub schema: Schema,
    pub source_sha256: String,
    /// SHA-256 of the compact Serde JSON declaration array in field order.
    /// Detects accidental changes during transport. The engine remains trusted.
    pub declarations_sha256: String,
    pub declarations: Vec<Declaration>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/editor-locations/v1")]
    V1,
    #[serde(rename = "model-workbench/editor-locations/v2")]
    V2,
}

/// Half-open UTF-8 byte offsets in the original source, before newline normalization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn text(self, source: &str) -> Option<&str> {
        source
            .get(self.start as usize..self.end as usize)
            .filter(|s| !s.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    pub span: Span,
    pub name: Span,
    pub target: Target,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Binding {
        owner: String,
        value: Span,
        choices: Vec<String>,
        inherited_by: Vec<String>,
    },
    /// V2 only. Relational actions have neither a guard nor assignments.
    Action {
        guard: Option<Span>,
        assignments: Vec<Assignment>,
    },
    Variable {},
    Invariant {},
    Query {
        scenario: Span,
    },
}

/// Declared write, independent of whether the value changed on a step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub variable: Span,
    pub expression: Span,
}
