//! Transport between the browser coordinator and its dedicated engine Worker.

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct WorkerRequest {
    pub id: String,
    pub revision: String,
    /// The exact JSON request string supplied to the engine.
    pub request: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkerResponse {
    Ready {},
    Started {
        id: String,
        revision: String,
    },
    Result {
        id: String,
        revision: String,
        /// The exact engine output, retained for presentation verification.
        response: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        presentation_sha256: Option<String>,
    },
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<String>,
        message: String,
    },
}
