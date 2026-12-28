//! Static property observations. These describe possible typed reads.

use serde::{Deserialize, Serialize};

use crate::{WorkUnits, check::v2::QueryKind, quality::v3::DiagnosticKind};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub schema: Schema,
    pub source_sha256: String,
    pub model: String,
    pub scenario: String,
    pub property: String,
    pub query_kind: QueryKind,
    pub types: TypeInventory,
    pub sections: Vec<Section>,
    pub influence: Influence,
    pub expression_work: WorkUnits,
    pub expression_work_limit: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/property-observations/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum TypeInventory {
    Known {
        constants: Vec<Field>,
        state: Vec<Field>,
    },
    Unknown {
        reason: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    pub ty: Type,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Type {
    Bool,
    Nat,
    Atom { name: String },
    Record { name: String, fields: Vec<Field> },
    Tuple { items: Vec<Type> },
    Set { item: Box<Type> },
    Sequence { item: Box<Type>, capacity: usize },
    TotalMap { key: Box<Type>, value: Box<Type> },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub role: ExpressionRole,
    pub observation: Observation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ExpressionRole {
    Property,
    Trigger,
    Response,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Observation {
    Known {
        reads: Vec<Read>,
    },
    Unknown {
        diagnostic: DiagnosticKind,
        message: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub name: String,
    pub access: Access,
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Constant,
    Current,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Direct,
    Helper,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Influence {
    NotAnalyzed,
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bool => f.write_str("Bool"),
            Self::Nat => f.write_str("Nat"),
            Self::Atom { name } => f.write_str(name),
            Self::Record { name, fields } => {
                write!(f, "{name} {{")?;
                for (index, field) in fields.iter().enumerate() {
                    if index != 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{}: {}", field.name, field.ty)?;
                }
                f.write_str("}")
            }
            Self::Tuple { items } => {
                f.write_str("(")?;
                for (index, item) in items.iter().enumerate() {
                    if index != 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str(")")
            }
            Self::Set { item } => write!(f, "Set<{item}>"),
            Self::Sequence { item, capacity } => write!(f, "Seq<{item}, {capacity}>"),
            Self::TotalMap { key, value } => write!(f, "TotalMap<{key}, {value}>"),
        }
    }
}
