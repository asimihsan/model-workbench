//! Portable query policy. Defaults preserve labeled coverage.
use serde::{Deserialize, Serialize};

/// Automatic unique-candidate plans or the original valuation enumerator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    #[default]
    Auto,
    Enumerate,
}

/// Describes actual certified fast paths, independently of structural coverage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ExecutionInfo {
    pub mode: ExecutionMode,
    pub direct_initialization: bool,
    pub direct_actions: u32,
}

impl From<model_workbench_core::ExecutionInfo> for ExecutionInfo {
    fn from(info: model_workbench_core::ExecutionInfo) -> Self {
        Self {
            mode: match info.mode {
                model_workbench_core::ExecutionMode::Auto => ExecutionMode::Auto,
                model_workbench_core::ExecutionMode::Enumerate => ExecutionMode::Enumerate,
            },
            direct_initialization: info.direct_initialization,
            direct_actions: info.direct_actions,
        }
    }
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckOptions {
    pub storage: StorageMode,
    pub work_limit: Option<u64>,
    pub generation: GenerationMode,
    pub symmetry: Option<CanonicalRows>,
    pub execution: ExecutionMode,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum GenerationEngine {
    #[default]
    Generic,
    Structured,
    Pinned,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    #[default]
    Labeled,
    Representatives,
    /// Enumerated assignments are representatives for unread axes.
    Projected,
}

pub use model_workbench_core::StorageMode;

#[derive(Clone, Debug, Default)]
pub struct ReplayOptions {
    pub work_limit: Option<u64>,
    pub storage: StorageMode,
}
