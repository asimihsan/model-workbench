//! Review inventory with reproducible bounded temporal comparisons.

use serde::{Deserialize, Serialize, de::Error as _};

use super::{
    Entry, Header,
    conformance::{RecordingEvidence, validate_recordings},
    decode_inventory, valid_digest, validate_entries,
};
use crate::{
    WorkUnits,
    check::v2::Verdict,
    contrast::{
        distinguish::Phase,
        v1::{Disposition, ReportStatus},
    },
};

pub const MAX_TEMPORAL_COMPARISONS: usize = 8;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum ComparisonSchema {
    #[serde(rename = "model-workbench/review-inventory/v3")]
    V3,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ComparisonInventory<'a> {
    pub header: Header<'a, ComparisonSchema>,
    pub entries: Vec<Entry<'a>>,
    pub recordings: Vec<RecordingEvidence>,
    pub temporal_comparisons: Vec<TemporalEvidence>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TemporalEvidence {
    pub id: usize,
    pub property: String,
    pub baseline: String,
    pub alternative: String,
    pub report_sha256: String,
    pub work_limit: WorkUnits,
    pub prefix_limit: WorkUnits,
    pub loop_limit: WorkUnits,
    pub value_limit: WorkUnits,
    pub outcome: TemporalOutcome,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum TemporalOutcome {
    BoundsReached {},
    Cutoff {
        phase: Phase,
    },
    Distinguished {
        disposition: Disposition,
        verification: ReportStatus,
        alternative_verdict: Option<Verdict>,
    },
}

impl TemporalOutcome {
    /// Detect an unresolved outcome from inventory fields alone. For
    /// `BoundsReached`, also inspect the attached contrast report's
    /// `progress.open_alternatives`.
    pub fn is_unresolved(&self) -> bool {
        matches!(
            self,
            Self::Cutoff { .. }
                | Self::Distinguished {
                    verification: ReportStatus::Cutoff | ReportStatus::Error,
                    ..
                }
        )
    }
}

impl ComparisonInventory<'static> {
    /// Decode a bounded inventory. Rerun the Workbench checks before trusting evidence.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let inventory: Self = decode_inventory(bytes)?;
        validate_entries(&inventory.header, &inventory.entries)?;
        validate_recordings(
            &inventory.header,
            inventory.entries.len(),
            &inventory.recordings,
        )?;
        if inventory.temporal_comparisons.is_empty() {
            return Err(serde_json::Error::custom(
                "invalid temporal comparison inventory size",
            ));
        }
        validate_comparisons(
            &inventory.header,
            inventory.entries.len() + inventory.recordings.len(),
            &inventory.temporal_comparisons,
        )?;
        Ok(inventory)
    }
}

pub(super) fn validate_comparisons<Version>(
    header: &Header<'_, Version>,
    previous: usize,
    comparisons: &[TemporalEvidence],
) -> Result<(), serde_json::Error> {
    if comparisons.len() > MAX_TEMPORAL_COMPARISONS {
        return Err(serde_json::Error::custom(
            "invalid temporal comparison inventory size",
        ));
    }
    for (index, evidence) in comparisons.iter().enumerate() {
        if evidence.id != previous + index + 1
            || evidence.property.is_empty()
            || evidence.baseline.is_empty()
            || evidence.alternative.is_empty()
            || !valid_digest(&evidence.report_sha256)
            || evidence.work_limit.0 > header.work_limit_per_phase.0
            || evidence.loop_limit.0 == 0
            || evidence
                .prefix_limit
                .0
                .saturating_add(evidence.loop_limit.0)
                > 64
            || !valid_outcome(&evidence.outcome)
        {
            return Err(serde_json::Error::custom(
                "invalid temporal comparison evidence",
            ));
        }
    }
    Ok(())
}

fn valid_outcome(outcome: &TemporalOutcome) -> bool {
    let TemporalOutcome::Distinguished {
        disposition,
        verification,
        alternative_verdict,
    } = outcome
    else {
        return true;
    };
    matches!(
        disposition,
        Disposition::InitialRejected
            | Disposition::Blocked
            | Disposition::TriggerAbsent
            | Disposition::ResponseSeen
            | Disposition::ExcludedByFairness
    ) && match verification {
        ReportStatus::Complete => matches!(
            alternative_verdict,
            Some(Verdict::Holds | Verdict::Violation)
        ),
        ReportStatus::Cutoff | ReportStatus::Error => {
            matches!(
                alternative_verdict,
                None | Some(Verdict::Holds | Verdict::Violation | Verdict::Cutoff)
            )
        }
    }
}
