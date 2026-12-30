//! A review of explicitly selected declared checks and their attachments.

use serde::{Deserialize, Serialize, de::Error as _};
use serde_json::Error;

use super::{
    Entry, Header,
    comparison::{TemporalEvidence, validate_comparisons},
    conformance::{RecordingEvidence, validate_recordings},
    decode_inventory, validate_entries,
};
use crate::check::v2::BatchSelection;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum ScopedSchema {
    #[serde(rename = "model-workbench/review-inventory/v4")]
    V4,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ScopedInventory<'a> {
    pub header: Header<'a, ScopedSchema>,
    /// The requested filters and full declaration inventory explain the scope.
    pub selection: BatchSelection<'a>,
    pub entries: Vec<Entry<'a>>,
    pub recordings: Vec<RecordingEvidence>,
    pub temporal_comparisons: Vec<TemporalEvidence>,
}

impl ScopedInventory<'static> {
    /// Decode a bounded inventory with a consistent selection.
    /// Use Workbench to reproduce the original model and verify the evidence.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let inventory: Self = decode_inventory(bytes)?;
        validate_entries(&inventory.header, &inventory.entries)?;
        let selection = &inventory.selection;
        let selected = selection
            .filters
            .select(&selection.declared)
            .map_err(Error::custom)?;
        if selection.filters.is_empty()
            || selected.missing_combinations != selection.missing_combinations
            || selected.indices.len() != inventory.entries.len()
            || selected
                .indices
                .iter()
                .zip(&inventory.entries)
                .any(|(&index, entry)| selection.declared[index] != entry.query)
        {
            return Err(Error::custom(
                "review entries differ from the declared selection",
            ));
        }
        validate_recordings(
            &inventory.header,
            inventory.entries.len(),
            &inventory.recordings,
        )?;
        validate_comparisons(
            &inventory.header,
            inventory.entries.len() + inventory.recordings.len(),
            &inventory.temporal_comparisons,
        )?;
        Ok(inventory)
    }
}
