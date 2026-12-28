//! Present changes between two parsed run summaries.

use std::{collections::BTreeSet, io::Write};

use super::{Row, Run, Verdict};

pub(super) fn compare(out: &mut impl Write, before: &Run, after: &Run) -> std::io::Result<()> {
    for (name, changed) in [
        ("source_sha256", before.source_sha256 != after.source_sha256),
        (
            "engine_version",
            before.engine.version != after.engine.version,
        ),
        (
            "engine_revision",
            before.engine.revision != after.engine.revision,
        ),
        ("options", before.options != after.options),
        (
            "requested_instance",
            before.requested_instance != after.requested_instance,
        ),
    ] {
        if changed {
            writeln!(out, "changed={name}")?;
        }
    }
    writeln!(
        out,
        "before_inventory={} after_inventory={}",
        inventory(before),
        inventory(after),
    )?;
    for (side, run) in [("before", before), ("after", after)] {
        if let Some(error) = &run.setup_error {
            writeln!(
                out,
                "{side}_setup={:?} detail={:?}",
                error.kind, error.message
            )?;
        }
    }

    let selectors: BTreeSet<_> = before.rows.keys().chain(after.rows.keys()).collect();
    for selector in selectors {
        let left = before.rows.get(selector);
        let right = after.rows.get(selector);
        write!(
            out,
            "scenario={:?} property={:?}",
            selector.scenario, selector.property
        )?;
        match (left, right) {
            (None, Some(row)) => {
                let status = if before.selected_batch && before.inventory_known {
                    "not_checked_before"
                } else if before.inventory_known {
                    "only_after"
                } else {
                    "unknown_before"
                };
                write!(out, " comparison={status}")?;
                describe(out, "after", row)?;
            }
            (Some(row), None) => {
                let status = if after.selected_batch && after.inventory_known {
                    "not_checked_after"
                } else if after.inventory_known {
                    "only_before"
                } else {
                    "unknown_after"
                };
                write!(out, " comparison={status}")?;
                describe(out, "before", row)?;
            }
            (Some(left), Some(right)) => compare_rows(out, left, right)?,
            (None, None) => unreachable!("key came from at least one run"),
        }
        writeln!(out)?;
    }
    Ok(())
}

fn inventory(run: &Run) -> &'static str {
    if run.selected_batch && run.inventory_known {
        "selected"
    } else if run.inventory_known {
        "known"
    } else {
        "unknown"
    }
}

fn compare_rows(out: &mut impl Write, left: &Row, right: &Row) -> std::io::Result<()> {
    use Verdict::Cutoff;

    let relation = match (
        left.result.as_ref().map(|row| row.verdict),
        right.result.as_ref().map(|row| row.verdict),
    ) {
        (Some(Verdict::Unsupported), _) | (_, Some(Verdict::Unsupported)) => "unsupported",
        (Some(Cutoff), Some(Cutoff)) => "matching_cutoff",
        (Some(Cutoff), Some(_)) => "completed_after_cutoff",
        (Some(_), Some(Cutoff)) => "cutoff_after_completion",
        (Some(a), Some(b)) if a == b => "matching_completed",
        (Some(_), Some(_)) => "changed_verdict",
        _ if left.diagnostic.is_some() || right.diagnostic.is_some() => "diagnostic",
        _ => "unstarted",
    };
    write!(out, " comparison={relation}")?;
    describe(out, "before", left)?;
    describe(out, "after", right)?;
    if left
        .expectation
        .zip(right.expectation)
        .is_some_and(|(a, b)| a != b)
    {
        write!(out, " changed=expectation")?;
    }
    if left.kind.zip(right.kind).is_some_and(|(a, b)| a != b) {
        write!(out, " changed=kind")?;
    }
    if let (Some(left), Some(right)) = (&left.result, &right.result) {
        for (field, changed) in [
            ("scope", left.selection.scope != right.selection.scope),
            (
                "bindings",
                left.selection.bindings != right.selection.bindings,
            ),
            ("result_instance", left.instance != right.instance),
            (
                "solver",
                left.solver.zip(right.solver).is_some_and(|(a, b)| a != b),
            ),
        ] {
            if changed {
                write!(out, " changed={field}")?;
            }
        }
    }
    Ok(())
}

fn describe(out: &mut impl Write, side: &str, row: &Row) -> std::io::Result<()> {
    let value = match (&row.result, &row.diagnostic) {
        (Some(result), _) => result.verdict.word(),
        (None, Some(_)) => "diagnostic",
        (None, None) => "unstarted",
    };
    write!(out, " {side}={value}")?;
    if let Some(error) = &row.diagnostic {
        write!(
            out,
            " {side}_diagnostic={:?} {side}_detail={:?}",
            error.kind, error.message
        )?;
    }
    Ok(())
}
