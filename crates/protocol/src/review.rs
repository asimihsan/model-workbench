//! Reproducible inventory of checks and scoped evidence for a design review.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

use crate::{
    WorkUnits,
    check::v2::{Check, DiagnosticReport, Engine, QueryDescription},
    contrast::v1::Assumptions,
};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/review-inventory/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Header<'a> {
    pub schema: Schema,
    pub model: Cow<'a, str>,
    pub source_sha256: Cow<'a, str>,
    pub engine: Engine<'a>,
    pub executable_sha256: Cow<'a, str>,
    /// Each declared check, fairness inspection and strict replay has its own allowance.
    pub work_limit_per_phase: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Inventory<'a> {
    pub header: Header<'a>,
    pub entries: Vec<Entry<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Entry<'a> {
    /// A one-based declaration position in this exact inventory.
    pub id: usize,
    pub query: QueryDescription<'a>,
    pub check: Check<'a>,
    pub replay: Replay<'a>,
    pub assumptions: Fairness<'a>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Replay<'a> {
    NotApplicable {},
    Verified {
        sha256: Cow<'a, str>,
        /// The exact trace bytes encoded as UTF-8 JSON text.
        trace: Cow<'a, str>,
        work: WorkUnits,
    },
    Unresolved {
        diagnostic: DiagnosticReport<'a>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Fairness<'a> {
    NotApplicable {},
    Inspected { report: Assumptions<'a> },
    Unresolved { diagnostic: DiagnosticReport<'a> },
}
