use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::{DiagnosticReport, StructuralProofPhase};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
#[cfg_attr(feature = "report-schema", schemars(rename = "Publication"))]
pub enum ProofPublication<'a> {
    Saved {
        phase: StructuralProofPhase,
        sha256: Cow<'a, str>,
    },
    Failed {
        phase: StructuralProofPhase,
        diagnostic: DiagnosticReport<'a>,
    },
    Unavailable,
}
