//! Portable evidence for the version 3 quality report.

use std::{collections::BTreeSet, fmt};

use serde::{Deserialize, Deserializer, Serialize, de};

pub use super::report::*;
pub use super::writer::QualityWriter;
use crate::{WorkUnits, strict_json::Strict};

/// The strength of an action observation within the explored scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ActionActivityFinding {
    Changing,
    EnabledNoChange,
    Disabled,
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ActionActivityRow {
    pub action: String,
    pub named: WorkUnits,
    pub changing: WorkUnits,
    pub finding: ActionActivityFinding,
}

/// Named edges counted during a check. Constructing or decoding this value
/// checks consistency, while Workbench verifies the underlying model evidence.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ActionActivity {
    exhaustive: bool,
    initialized_instances: WorkUnits,
    rows: Vec<ActionActivityRow>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ActionActivityError {
    ExhaustiveWithoutInitialization,
    EdgesWithoutInitialization,
    EmptyOrRepeatedAction,
    ChangesExceedNamed { action: String },
    InconsistentFinding { action: String },
}

impl fmt::Display for ActionActivityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExhaustiveWithoutInitialization => {
                f.write_str("exhaustive action activity requires an initialized instance")
            }
            Self::EdgesWithoutInitialization => {
                f.write_str("named action observations require an initialized instance")
            }
            Self::EmptyOrRepeatedAction => {
                f.write_str("action activity requires unique nonempty names")
            }
            Self::ChangesExceedNamed { action } => {
                write!(
                    f,
                    "action {action} changed state more often than it executed"
                )
            }
            Self::InconsistentFinding { action } => {
                write!(
                    f,
                    "action {action} has a finding that disagrees with its evidence"
                )
            }
        }
    }
}

impl std::error::Error for ActionActivityError {}

impl ActionActivity {
    /// Decode a standalone action-activity object using the quality report limit.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.len() > 16 * 1024 * 1024 {
            return Err(de::Error::custom(
                "action activity exceeds the quality report byte limit",
            ));
        }
        serde_json::from_slice(bytes)
    }

    pub fn new(
        exhaustive: bool,
        initialized_instances: WorkUnits,
        rows: Vec<ActionActivityRow>,
    ) -> Result<Self, ActionActivityError> {
        if exhaustive && initialized_instances.0 == 0 {
            return Err(ActionActivityError::ExhaustiveWithoutInitialization);
        }
        if initialized_instances.0 == 0 && rows.iter().any(|row| row.named.0 != 0) {
            return Err(ActionActivityError::EdgesWithoutInitialization);
        }
        let mut names = BTreeSet::new();
        for row in &rows {
            if row.action.is_empty() || !names.insert(row.action.as_str()) {
                return Err(ActionActivityError::EmptyOrRepeatedAction);
            }
            if row.changing.0 > row.named.0 {
                return Err(ActionActivityError::ChangesExceedNamed {
                    action: row.action.clone(),
                });
            }
            if row.finding
                != ActionActivityFinding::from_counts(exhaustive, row.named.0, row.changing.0)
            {
                return Err(ActionActivityError::InconsistentFinding {
                    action: row.action.clone(),
                });
            }
        }
        Ok(Self {
            exhaustive,
            initialized_instances,
            rows,
        })
    }

    pub fn exhaustive(&self) -> bool {
        self.exhaustive
    }

    pub fn initialized_instances(&self) -> WorkUnits {
        self.initialized_instances
    }

    pub fn rows(&self) -> &[ActionActivityRow] {
        &self.rows
    }
}

impl ActionActivityFinding {
    pub fn from_counts(exhaustive: bool, named: u64, changing: u64) -> Self {
        if changing != 0 {
            Self::Changing
        } else if !exhaustive {
            Self::Unknown
        } else if named != 0 {
            Self::EnabledNoChange
        } else {
            Self::Disabled
        }
    }
}

impl<'de> Deserialize<'de> for ActionActivity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            exhaustive: bool,
            initialized_instances: WorkUnits,
            rows: Vec<ActionActivityRow>,
        }

        let Strict(value) = Strict::deserialize(deserializer)?;
        if !value.is_object()
            || !value["rows"]
                .as_array()
                .is_some_and(|rows| rows.iter().all(serde_json::Value::is_object))
        {
            return Err(de::Error::custom(
                "expected an action activity object and an array of row objects",
            ));
        }
        let Fields {
            exhaustive,
            initialized_instances,
            rows,
        } = serde_json::from_value(value).map_err(de::Error::custom)?;
        Self::new(exhaustive, initialized_instances, rows).map_err(de::Error::custom)
    }
}
