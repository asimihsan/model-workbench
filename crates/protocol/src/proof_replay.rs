//! Reports from an independent replay of a structural contradiction proof.

use std::borrow::Cow;

use serde::{Deserialize, Serialize, de};

use crate::{
    WorkUnits,
    check::v2::{DiagnosticReport, Engine, StructuralProofPhase},
    strict_json::Strict,
};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/structural-proof-replay/v1")]
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Verified,
    Unverified,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(extend(
    "required" = ["schema", "engine", "source_sha256", "proof_sha256", "scenario",
        "property", "phase", "work_limit", "work", "status", "diagnostic"],
    "if" = serde_json::json!({"properties": {"status": {"const": "verified"}}}),
    "then" = serde_json::json!({"properties": {
        "source_sha256": {"type": "string"},
        "proof_sha256": {"type": "string"},
        "work": {"type": "string", "not": {"const": "0"}},
        "diagnostic": {"type": "null"}
    }}),
    "else" = serde_json::json!({"properties": {
        "work": {"type": "null"},
        "diagnostic": {"type": "object"}
    }})
)))]
pub struct Report<'a> {
    pub schema: Schema,
    pub engine: Engine<'a>,
    #[cfg_attr(feature = "report-schema", schemars(regex(pattern = "^[a-f0-9]{64}$")))]
    pub source_sha256: Option<Cow<'a, str>>,
    #[cfg_attr(feature = "report-schema", schemars(regex(pattern = "^[a-f0-9]{64}$")))]
    pub proof_sha256: Option<Cow<'a, str>>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub phase: StructuralProofPhase,
    pub work_limit: WorkUnits,
    pub work: Option<WorkUnits>,
    pub status: Status,
    pub diagnostic: Option<DiagnosticReport<'a>>,
}

impl Report<'static> {
    /// Decode a receipt and check its claims for consistency. To verify the
    /// contradiction, replay the proof against the original model and query.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let Strict(value) = serde_json::from_slice(bytes)?;
        if ["source_sha256", "proof_sha256", "work", "diagnostic"]
            .iter()
            .any(|field| value.get(*field).is_none())
            || !value["engine"].is_object()
            || value["engine"].get("revision").is_none()
            || (!value["diagnostic"].is_null()
                && !value["diagnostic"]
                    .get("span")
                    .is_some_and(|span| span.is_object() || span.is_null()))
        {
            return Err(invalid());
        }
        let report: Self = serde_json::from_value(value)?;
        if report
            .source_sha256
            .as_deref()
            .is_some_and(|value| !digest(value))
            || report
                .proof_sha256
                .as_deref()
                .is_some_and(|value| !digest(value))
            || (report.proof_sha256.is_some() && report.source_sha256.is_none())
        {
            return Err(invalid());
        }
        let coherent = match report.status {
            Status::Verified => {
                report.source_sha256.is_some()
                    && report.proof_sha256.is_some()
                    && report
                        .work
                        .is_some_and(|work| work.0 > 0 && work.0 <= report.work_limit.0)
                    && report.diagnostic.is_none()
            }
            Status::Unverified => report.work.is_none() && report.diagnostic.is_some(),
        };
        if !coherent {
            return Err(invalid());
        }
        Ok(report)
    }
}

fn digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn invalid() -> serde_json::Error {
    de::Error::custom("inconsistent structural proof replay receipt")
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Report<'static>>()
}
