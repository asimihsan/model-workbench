//! Reproducible inventory of checks and scoped evidence for a design review.
pub mod comparison;
pub mod conformance;
pub mod scoped;
pub mod verification;

use std::{borrow::Cow, collections::BTreeSet};

use serde::{Deserialize, Serialize, de::Error as _};
use serde_json::Error;

use crate::{
    WorkUnits,
    check::v2::{
        Check, DiagnosticReport, Engine, Evidence, QueryDescription, QueryKind, query_matches,
        unique_bindings, valid_digest, validate_diagnostic,
    },
    contrast::v1::Assumptions,
    strict_json::Strict,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/review-inventory/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Header<'a, Version = Schema> {
    pub schema: Version,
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

/// Maximum input or producer size for the review inventory format.
pub const MAX_INVENTORY_BYTES: usize = 16 * 1024 * 1024;
/// Inventories contain one entry per declared check, in declaration order.
pub const MAX_ENTRIES: usize = 256;

impl Inventory<'static> {
    /// Parse a bounded, structurally consistent inventory.
    /// Use Workbench to reproduce the checks, replay execution and verify the evidence.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let inventory: Self = decode_inventory(bytes)?;
        validate_entries(&inventory.header, &inventory.entries)?;
        Ok(inventory)
    }
}

fn decode_inventory<T: serde::de::DeserializeOwned + Serialize>(bytes: &[u8]) -> Result<T, Error> {
    if bytes.len() > MAX_INVENTORY_BYTES {
        return Err(Error::custom("review inventory exceeds 16 MiB"));
    }
    let Strict(value) = serde_json::from_slice(bytes)?;
    let inventory = T::deserialize(&value)?;
    if serde_json::to_value(&inventory)? != value {
        return Err(Error::custom("invalid review inventory shape"));
    }
    Ok(inventory)
}

fn validate_entries<Version>(
    header: &Header<'_, Version>,
    entries: &[Entry<'_>],
) -> Result<(), Error> {
    if header.model.is_empty()
        || !valid_digest(&header.source_sha256)
        || !valid_digest(&header.executable_sha256)
        || entries.is_empty()
        || entries.len() > MAX_ENTRIES
    {
        return Err(Error::custom("invalid review inventory header or size"));
    }
    let mut seen = BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let scenario = entry.query.scenario.as_ref();
        let property = entry.query.property.as_ref();
        if entry.id != index + 1
            || scenario.is_empty()
            || property.is_empty()
            || !seen.insert((scenario, property))
        {
            return Err(Error::custom("invalid review check identity or order"));
        }
        entry.validate(header)?;
    }
    Ok(())
}

impl Entry<'_> {
    fn validate<Version>(&self, header: &Header<'_, Version>) -> Result<(), Error> {
        let mut checked = None;
        let mut has_witness = false;
        match &self.check {
            Check::Checked { result } => {
                result.validate()?;
                if result.source_sha256 != header.source_sha256
                    || result.work_limit != header.work_limit_per_phase
                    || result.selection.model != header.model
                    || result.selection.scenario != self.query.scenario
                    || result.selection.property != self.query.property
                    || result.expectation != self.query.expectation
                    || !query_matches(self.query.kind, result)
                {
                    return Err(Error::custom(
                        "review result disagrees with its query or scope",
                    ));
                }
                checked = Some(result.as_ref());
                has_witness = matches!(
                    result.evidence,
                    Evidence::Exhaustive {
                        witness: Some(_),
                        ..
                    }
                );
            }
            Check::Error { diagnostic } => validate_diagnostic(diagnostic)?,
        }
        match &self.replay {
            Replay::NotApplicable {} if !has_witness => {}
            Replay::Unresolved { diagnostic } if has_witness => validate_diagnostic(diagnostic)?,
            Replay::Verified {
                sha256,
                trace,
                work,
            } if has_witness
                && valid_digest(sha256)
                && !trace.is_empty()
                && work.0 <= header.work_limit_per_phase.0 => {}
            _ => return Err(Error::custom("inconsistent review replay receipt")),
        }
        let temporal = self.query.kind == QueryKind::Temporal;
        match &self.assumptions {
            Fairness::NotApplicable {} if !temporal => {}
            Fairness::Unresolved { diagnostic } if temporal => validate_diagnostic(diagnostic)?,
            Fairness::Inspected { report }
                if temporal
                    && report.work.0 <= header.work_limit_per_phase.0
                    && unique_bindings(&report.instance.bindings).is_some()
                    && checked.is_none_or(|result| {
                        result.selection.scope == report.instance.scope
                            && result
                                .selection
                                .bindings
                                .iter()
                                .all(|binding| report.instance.bindings.contains(binding))
                            && result
                                .instance
                                .as_deref()
                                .is_none_or(|instance| instance == report.instance.as_ref())
                    })
                    && report.has_consistent_grounding() => {}
            _ => return Err(Error::custom("inconsistent review fairness receipt")),
        }
        Ok(())
    }
}
