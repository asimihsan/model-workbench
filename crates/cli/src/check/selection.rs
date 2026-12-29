//! Render a prepared batch selection summary.

use std::io::{self, Write};

use model_workbench::BatchQuerySelection;

pub(crate) fn write_summary(queries: &BatchQuerySelection, out: &mut impl Write) -> io::Result<()> {
    if let Some(selection) = &queries.selection {
        writeln!(
            out,
            "selected={} declared={} missing_combinations={}",
            queries.indices.len(),
            selection.declared.len(),
            selection.missing_combinations.0,
        )?;
        for example in &queries.missing_examples {
            writeln!(out, "undeclared combination: {example}")?;
        }
    }
    Ok(())
}
