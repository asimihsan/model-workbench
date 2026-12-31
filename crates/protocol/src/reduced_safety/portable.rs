// SPDX-License-Identifier: MPL-2.0
//! A reduced safety report delivered with its optional trace. Saved means
//! the exact bytes are in this response, without implying disk persistence.
use super::Report;
use crate::check::v2::ArtifactPublication;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Version {
    #[serde(rename = "reduced_safety_v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Run<'a> {
    pub kind: Version,
    pub report: Report<'a>,
    pub trace: Option<String>,
}

impl Run<'static> {
    /// Validate the receipt and trace digest. Replay against the original
    /// document is still necessary to establish that the trace is executable.
    pub fn read(raw: &serde_json::Value, digest: impl Fn(&[u8]) -> String) -> Option<Self> {
        if raw["trace"]
            .as_str()
            .is_some_and(|t| t.len() > 16 * 1024 * 1024)
        {
            return None;
        }
        let run = Self::deserialize(raw).ok()?;
        if serde_json::to_value(&run).ok()? != *raw
            || !run.report.request.trace_requested
            || run.report.source_sha256.is_none()
            || !run.report.is_consistent()
            || serde_json::to_vec(&run.report).ok()?.len() > super::REPORT_BYTE_LIMIT
        {
            return None;
        }
        match (&run.report.trace, &run.trace) {
            (Some(ArtifactPublication::Saved { sha256 }), Some(text))
                if !text.is_empty() && digest(text.as_bytes()) == *sha256 =>
            {
                let crate::strict_json::Strict(value) = serde_json::from_str(text).ok()?;
                let payload = Finite::deserialize(&value["payload"]).ok()?;
                let super::Check::Checked { result } = &run.report.check else {
                    return None;
                };
                let super::Verdict::Violation { replayed_steps } = result.verdict else {
                    return None;
                };
                (value.as_object()?.len() == 3
                    && value["version"] == 1
                    && value["sha256"] == digest(&serde_json::to_vec(&payload).ok()?)
                    && value["payload"] == serde_json::to_value(&payload).ok()?
                    && payload.source_sha256 == run.report.source_sha256.as_deref()?
                    && payload.scenario == run.report.request.scenario
                    && payload.property == run.report.request.property
                    && payload.witness.steps.len() as u64 == replayed_steps.0)
                    .then_some(run)
            }
            (Some(ArtifactPublication::Failed { .. } | ArtifactPublication::Unavailable), None) => {
                Some(run)
            }
            _ => None,
        }
    }
}

// Field order is part of the finite trace payload digest.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Finite {
    source_sha256: String,
    model: String,
    scenario: String,
    property: String,
    bindings: Vec<crate::Binding>,
    witness: crate::Witness,
}
