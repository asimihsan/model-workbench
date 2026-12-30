//! Portable accounting for a reproduced review inventory and its cited evidence.
use serde::{Deserialize, Serialize, de::Error as _};
use serde_json::Error;

use super::{MAX_ENTRIES, comparison::MAX_TEMPORAL_COMPARISONS, conformance::MAX_RECORDINGS};
use crate::{configuration::valid_digest, strict_json::Strict};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/review-verification/v1")]
    V1,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Complete,
    Unresolved,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Check,
    Recording,
    TemporalComparison,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Cited,
    Omitted,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Item {
    /// One-based ID in the reproduced inventory.
    #[cfg_attr(feature = "report-schema", schemars(range(min = 1)))]
    pub id: usize,
    pub kind: ItemKind,
    pub disposition: Disposition,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Verification {
    pub schema: Schema,
    pub status: Status,
    #[cfg_attr(feature = "report-schema", schemars(regex(pattern = "^[a-f0-9]{64}$")))]
    pub source_sha256: String,
    #[cfg_attr(feature = "report-schema", schemars(regex(pattern = "^[a-f0-9]{64}$")))]
    pub inventory_sha256: String,
    #[cfg_attr(feature = "report-schema", schemars(regex(pattern = "^[a-f0-9]{64}$")))]
    pub review_sha256: String,
    #[cfg_attr(feature = "report-schema", schemars(length(min = 1)))]
    pub items: Vec<Item>,
}

impl Verification {
    /// Decode the report's bounded wire format. This checks structure and
    /// ordering. Reproduce the original inventory to verify its findings.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > 32 * 1024 {
            return Err(Error::custom("review verification exceeds 32 KiB"));
        }
        let Strict(value) = serde_json::from_slice(bytes)?;
        let report = Self::deserialize(&value)?;
        if serde_json::to_value(&report)? != value
            || [
                &report.source_sha256,
                &report.inventory_sha256,
                &report.review_sha256,
            ]
            .into_iter()
            .any(|digest| !valid_digest(digest))
            || report
                .items
                .first()
                .is_none_or(|item| item.kind != ItemKind::Check)
            || !report
                .items
                .iter()
                .enumerate()
                .all(|(index, item)| item.id == index + 1)
            || !report.items.iter().map(|item| item.kind).is_sorted()
        {
            return Err(Error::custom(
                "invalid review verification identity or order",
            ));
        }
        for (kind, limit) in [
            (ItemKind::Check, MAX_ENTRIES),
            (ItemKind::Recording, MAX_RECORDINGS),
            (ItemKind::TemporalComparison, MAX_TEMPORAL_COMPARISONS),
        ] {
            if report.items.iter().filter(|item| item.kind == kind).count() > limit {
                return Err(Error::custom("invalid review verification item count"));
            }
        }
        Ok(report)
    }
}
