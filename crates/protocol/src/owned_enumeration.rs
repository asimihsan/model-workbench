//! Versioned native SAT-order enumeration evidence.

use serde::{Deserialize, Serialize};

pub use crate::configuration::Configuration;
use crate::{
    WorkUnits,
    configuration::{configuration_page_shapes, valid_configuration_page, valid_digest},
    enumeration::INSTANCE_PAGE_LIMIT,
};

/// The two names come from a source capped at 256 KiB. Allow room for
/// the names and the fixed-size metadata in the cursor object.
pub const CURSOR_BYTE_LIMIT: usize = 512 * 1024;
pub const REPORT_BYTE_LIMIT: usize = 32 * 1024 * 1024;
pub const POSITION_LIMIT: usize = 4096;
// Change the version when a solver or lowering change alters SAT discovery order.
pub const ORDER_VERSION: u32 = 1;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Cursor {
    pub order_version: u32,
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub formula_sha256: String,
    pub position: usize,
    pub anchor_sha256: String,
}

impl Cursor {
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.len() > CURSOR_BYTE_LIMIT {
            return Err(serde::de::Error::custom(
                "SAT-order cursor exceeds its byte limit",
            ));
        }
        let crate::strict_json::Strict(value) = serde_json::from_slice(bytes)?;
        if !value.is_object() {
            return Err(serde::de::Error::custom(
                "SAT-order cursor must be a JSON object",
            ));
        }
        let cursor: Self = serde_json::from_value(value)?;
        if !cursor.has_valid_structure() {
            return Err(serde::de::Error::custom(
                "invalid SAT-order cursor metadata",
            ));
        }
        Ok(cursor)
    }

    /// Check the wire version, reconstruction bound, and digest spellings.
    pub fn has_valid_structure(&self) -> bool {
        self.order_version == ORDER_VERSION
            && (1..=POSITION_LIMIT).contains(&self.position)
            && valid_digest(&self.source_sha256)
            && valid_digest(&self.formula_sha256)
            && valid_digest(&self.anchor_sha256)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/owned-enumeration/v1")]
    V1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status")]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Completion {
    More,
    Exhausted,
    NoInstance,
    Cutoff { reason: Cutoff },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Cutoff {
    Work,
    LearnedStorage,
    ProofRecording,
    ProofChecking,
    ProofCheckingStorage,
    Formula,
    Position,
    Artifact,
    PageBytes,
    Blocking,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Work {
    pub limit: WorkUnits,
    pub search: WorkUnits,
    pub typed_verification: WorkUnits,
    pub proof_verification: WorkUnits,
    pub used: WorkUnits,
    /// Included in used. Work charged while reconstructing the earlier boundary.
    pub prefix: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Report {
    pub schema: Schema,
    pub revision: Option<String>,
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    #[cfg_attr(feature = "report-schema", schemars(range(min = 1, max = INSTANCE_PAGE_LIMIT)))]
    pub limit: usize,
    /// Requested cursor position, even when reconstruction was interrupted.
    pub start_position: usize,
    pub completion: Completion,
    pub work: Work,
    pub configurations: Vec<Configuration>,
    pub next_cursor: Option<Cursor>,
    pub cursor_file: Option<String>,
}

impl Report {
    /// Decode a bounded report and verify its accounting, identities and page structure.
    /// Replay against the original model still establishes the validity of the results.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.len() > REPORT_BYTE_LIMIT {
            return Err(serde::de::Error::custom(
                "SAT enumeration report exceeds its byte limit",
            ));
        }
        let crate::strict_json::Strict(value) = serde_json::from_slice(bytes)?;
        if !value.is_object()
            || !value["schema"].is_string()
            || !value["work"].is_object()
            || !value["completion"].is_object()
            || !configuration_page_shapes(&value["configurations"], INSTANCE_PAGE_LIMIT)
            || !(value["next_cursor"].is_null() || value["next_cursor"].is_object())
        {
            return Err(serde::de::Error::custom(
                "invalid SAT enumeration report records",
            ));
        }
        let report: Self = serde_json::from_value(value)?;
        let work = &report.work;
        let total = work
            .search
            .0
            .checked_add(work.typed_verification.0)
            .and_then(|subtotal| subtotal.checked_add(work.proof_verification.0));
        if total != Some(work.used.0) || work.prefix.0 > work.used.0 || work.used.0 > work.limit.0 {
            return Err(serde::de::Error::custom(
                "inconsistent SAT enumeration work",
            ));
        }
        let rows = report.configurations.len();
        let position = report
            .start_position
            .checked_add(rows)
            .ok_or_else(|| serde::de::Error::custom("SAT enumeration position overflow"))?;
        let needs_cursor = match report.completion {
            Completion::More
                if position < POSITION_LIMIT
                    && rows == report.limit
                    && work.proof_verification.0 == 0 =>
            {
                true
            }
            Completion::Exhausted if work.proof_verification.0 > 0 => false,
            Completion::NoInstance if position == 0 && work.proof_verification.0 > 0 => false,
            Completion::Cutoff {
                reason: Cutoff::Position,
            } if position != POSITION_LIMIT => {
                return Err(serde::de::Error::custom(
                    "position cutoff does not match the SAT enumeration limit",
                ));
            }
            Completion::Cutoff { reason } => {
                position != 0
                    && matches!(
                        reason,
                        Cutoff::Work | Cutoff::ProofChecking | Cutoff::PageBytes
                    )
            }
            _ => {
                return Err(serde::de::Error::custom(
                    "inconsistent SAT enumeration completion",
                ));
            }
        };
        if !(1..=INSTANCE_PAGE_LIMIT).contains(&report.limit)
            || rows > report.limit
            || position > POSITION_LIMIT
            || report.next_cursor.is_some() != needs_cursor
            || report
                .cursor_file
                .as_ref()
                .is_some_and(|file| file != "cursor.json")
            || (report.cursor_file.is_some() && !needs_cursor)
            || (needs_cursor
                && report
                    .configurations
                    .first()
                    .is_some_and(|row| row.file.is_some() != report.cursor_file.is_some()))
            || report.next_cursor.as_ref().is_some_and(|cursor| {
                cursor.position != position
                    || cursor.source_sha256 != report.source_sha256
                    || cursor.scenario != report.scenario
                    || cursor.property != report.property
                    || !cursor.has_valid_structure()
            })
        {
            return Err(serde::de::Error::custom(
                "inconsistent SAT enumeration cursor",
            ));
        }
        if !valid_digest(&report.source_sha256)
            || !valid_configuration_page(&report.configurations, &report.scenario)
            || report
                .configurations
                .first()
                .is_some_and(|row| row.artifact.payload.source_sha256 != report.source_sha256)
        {
            return Err(serde::de::Error::custom(
                "inconsistent SAT enumeration configurations",
            ));
        }
        Ok(report)
    }
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Report>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_cursor_records_are_rejected() {
        assert!(Cursor::decode(br#"[1,"source","S","P","formula",1,"anchor"]"#).is_err());
        assert!(Cursor::decode(br#"{"order_version":1,"source_sha256":"source","scenario":"S","property":"P","formula_sha256":"formula","position":1,"position":2,"anchor_sha256":"anchor"}"#).is_err());
        assert!(Cursor::decode(&vec![b' '; CURSOR_BYTE_LIMIT + 1]).is_err());
    }
}
