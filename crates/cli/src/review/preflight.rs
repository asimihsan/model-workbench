use model_workbench::{BatchCheckPlan, Diagnostic};
use model_workbench_protocol::{
    check::v2::QueryDescription,
    review::{
        Entry, Header, Inventory,
        comparison::{ComparisonInventory, TemporalEvidence},
        conformance::{ConformanceInventory, RecordingEvidence},
        scoped::ScopedInventory,
    },
};

use crate::args;

use super::{comparisons, recordings};

pub(super) fn preflight_inventory(
    bytes: &[u8],
    expected: &Header<'_>,
    plan: &BatchCheckPlan,
    captures: &[recordings::Capture],
    comparisons: &[comparisons::Capture],
) -> Result<(), Diagnostic> {
    let invalid = |error| args::input(format!("invalid saved review inventory: {error}"));
    if let Some(selection) = &plan.selection().selection {
        let saved = ScopedInventory::decode(bytes).map_err(invalid)?;
        preflight_checks(&saved.header, &saved.entries, expected, plan)?;
        if &saved.selection != selection {
            return Err(args::input(
                "saved review inventory requires the same declared selection",
            ));
        }
        match_recordings(captures, &saved.recordings)?;
        match_comparisons(comparisons, &saved.temporal_comparisons)
    } else if !comparisons.is_empty() {
        let saved = ComparisonInventory::decode(bytes).map_err(invalid)?;
        preflight_checks(&saved.header, &saved.entries, expected, plan)?;
        match_recordings(captures, &saved.recordings)?;
        match_comparisons(comparisons, &saved.temporal_comparisons)
    } else if captures.is_empty() {
        let saved = Inventory::decode(bytes).map_err(invalid)?;
        preflight_checks(&saved.header, &saved.entries, expected, plan)
    } else {
        let saved = ConformanceInventory::decode(bytes).map_err(invalid)?;
        preflight_checks(&saved.header, &saved.entries, expected, plan)?;
        match_recordings(captures, &saved.recordings)
    }
}

fn match_comparisons(
    captures: &[comparisons::Capture],
    saved: &[TemporalEvidence],
) -> Result<(), Diagnostic> {
    if captures.len() != saved.len()
        || captures
            .iter()
            .zip(saved)
            .any(|(capture, evidence)| !capture.matches(evidence))
    {
        return Err(args::input(
            "saved review inventory requires the same temporal comparisons in order",
        ));
    }
    Ok(())
}

fn match_recordings(
    captures: &[recordings::Capture],
    saved: &[RecordingEvidence],
) -> Result<(), Diagnostic> {
    if captures.len() != saved.len()
        || captures
            .iter()
            .zip(saved)
            .any(|(capture, receipt)| !capture.matches(receipt))
    {
        return Err(args::input(
            "saved review inventory requires the same recordings and mappings in order",
        ));
    }
    Ok(())
}

fn preflight_checks<Version>(
    saved: &Header<'_, Version>,
    entries: &[Entry<'_>],
    expected: &Header<'_>,
    plan: &BatchCheckPlan,
) -> Result<(), Diagnostic> {
    if saved.source_sha256 != expected.source_sha256 || saved.model != expected.model {
        return Err(args::input(
            "saved review inventory belongs to a different model source",
        ));
    }
    if saved.executable_sha256 != expected.executable_sha256
        || saved.engine.revision != expected.engine.revision
        || saved.engine.version != expected.engine.version
    {
        return Err(args::input(
            "saved review inventory belongs to a different executable",
        ));
    }
    if saved.work_limit_per_phase != expected.work_limit_per_phase {
        return Err(args::input(format!(
            "saved review inventory requires --work-limit {}",
            saved.work_limit_per_phase.0
        )));
    }
    if entries.len() != plan.selection().indices.len()
        || entries.iter().enumerate().any(|(position, entry)| {
            plan.query(position).map(wire_query).as_ref() != Some(&entry.query)
        })
    {
        return Err(args::input(
            "saved review inventory differs from the declared check inventory",
        ));
    }
    Ok(())
}

pub(super) fn wire_query(declared: &model_workbench::QueryDescription) -> QueryDescription<'_> {
    QueryDescription {
        scenario: declared.scenario.as_str().into(),
        property: declared.property.as_str().into(),
        kind: declared.kind,
        expectation: declared.expectation.map(Into::into),
    }
}
