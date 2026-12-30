use std::io::Write;

use model_workbench::Diagnostic;
use model_workbench_protocol::{
    check::v2::BatchSelection,
    review::verification::{Disposition, Item, ItemKind, Schema, Status, Verification},
};
use sha2::{Digest, Sha256};

use super::hex;
use crate::{args, output_error};

#[derive(Clone, Copy)]
pub(super) struct Counts {
    pub checks: usize,
    pub recordings: usize,
    pub comparisons: usize,
}

pub(super) fn write_json(
    out: &mut impl Write,
    source_sha256: &str,
    inventory: &[u8],
    prose: &[u8],
    counts: Counts,
    coverage: Vec<Disposition>,
    unresolved: bool,
) -> Result<(), Diagnostic> {
    let items = coverage
        .into_iter()
        .enumerate()
        .map(|(index, disposition)| {
            let kind = if index < counts.checks {
                ItemKind::Check
            } else if index < counts.checks + counts.recordings {
                ItemKind::Recording
            } else {
                ItemKind::TemporalComparison
            };
            Item {
                id: index + 1,
                kind,
                disposition,
            }
        })
        .collect();
    let report = Verification {
        schema: Schema::V1,
        status: if unresolved {
            Status::Unresolved
        } else {
            Status::Complete
        },
        source_sha256: source_sha256.into(),
        inventory_sha256: hex(Sha256::digest(inventory)),
        review_sha256: hex(Sha256::digest(prose)),
        items,
    };
    serde_json::to_writer(&mut *out, &report)
        .map_err(|error| args::input(format!("could not write review verification: {error}")))?;
    writeln!(out).map_err(output_error)
}

pub(super) fn write_text(
    out: &mut impl Write,
    selection: Option<&BatchSelection<'_>>,
    counts: Counts,
    coverage: &[Disposition],
    unresolved: bool,
) -> Result<(), Diagnostic> {
    let Counts {
        checks: count,
        recordings,
        comparisons,
    } = counts;
    let covered = coverage
        .iter()
        .filter(|&&mark| mark == Disposition::Cited)
        .count();
    if let Some(selection) = selection {
        write_scope(out, count, selection)?;
    }
    if comparisons != 0 {
        let suffix = if comparisons == 1 { "" } else { "s" };
        let checks = if count == 1 { "check" } else { "checks" };
        write!(out, "Review accounts for {count} declared {checks}").map_err(output_error)?;
        if recordings != 0 {
            let label = if recordings == 1 {
                "recording"
            } else {
                "recordings"
            };
            write!(out, ", {recordings} {label}").map_err(output_error)?;
        }
        writeln!(
            out,
            " and {comparisons} temporal comparison{suffix} ({covered} cited)."
        )
        .map_err(output_error)?;
    } else if recordings == 0 {
        writeln!(
            out,
            "Review accounts for {count} declared checks ({covered} cited)."
        )
        .map_err(output_error)?;
    } else {
        let checks = if count == 1 { "check" } else { "checks" };
        let label = if recordings == 1 {
            "recording"
        } else {
            "recordings"
        };
        writeln!(out, "Review accounts for {count} declared {checks} and {recordings} {label} ({covered} cited).")
            .map_err(output_error)?;
    }
    if unresolved {
        writeln!(out, "Some evidence remains unresolved.").map_err(output_error)?;
    }
    Ok(())
}

pub(super) fn write_scope(
    out: &mut impl Write,
    count: usize,
    selection: &BatchSelection<'_>,
) -> Result<(), Diagnostic> {
    writeln!(
        out,
        "Selected {count} of {} declared checks.",
        selection.declared.len(),
    )
    .map_err(output_error)?;
    if selection.missing_combinations.0 != 0 {
        writeln!(
            out,
            "{} requested scenario/property combinations have no declared check.",
            selection.missing_combinations.0,
        )
        .map_err(output_error)?;
    }
    Ok(())
}
