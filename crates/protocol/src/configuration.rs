//! Transport for a saved source-bound configuration.

use serde::{Deserialize, Serialize};

use crate::Instance;

/// Maximum size of a saved configuration artifact.
pub const INSTANCE_BYTE_LIMIT: usize = 16 * 1024 * 1024;

/// A versioned configuration payload with its integrity digest.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ConfigurationArtifact {
    pub version: u32,
    pub sha256: String,
    pub payload: ConfigurationPayload,
}

/// Complete assignment and its provenance. Semantic admission is a separate check.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ConfigurationPayload {
    pub source_sha256: String,
    pub model: String,
    pub origin_scenario: String,
    pub instance: Instance,
}

// A configuration returned by enumeration and its optional published file.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Configuration {
    pub artifact: ConfigurationArtifact,
    pub file: Option<String>,
}
