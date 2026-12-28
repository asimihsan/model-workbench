//! Prepare a batch selection before checks or evidence writes.

use std::io::{self, Write};

use model_workbench::{Diagnostic, QueryDescription};
use model_workbench_protocol::check::v2::{
    BatchFilters, BatchSelection, QueryDescription as WireQuery, SelectedQueries,
};

use crate::args;

pub(crate) struct BatchQueries {
    pub(crate) indices: Vec<usize>,
    pub(crate) selection: Option<BatchSelection<'static>>,
    missing_examples: Vec<String>,
}

pub(crate) fn select(
    declared: &[QueryDescription],
    filters: BatchFilters,
) -> Result<BatchQueries, Diagnostic> {
    if filters.is_empty() {
        return Ok(BatchQueries {
            indices: (0..declared.len()).collect(),
            selection: None,
            missing_examples: Vec::new(),
        });
    }
    let declared = declared
        .iter()
        .map(|query| WireQuery {
            scenario: query.scenario.clone().into(),
            property: query.property.clone().into(),
            kind: query.kind,
            expectation: query.expectation.map(Into::into),
        })
        .collect::<Vec<_>>();
    let SelectedQueries {
        indices,
        missing_combinations,
        missing_examples,
    } = filters.select(&declared).map_err(args::input)?;
    Ok(BatchQueries {
        indices,
        selection: Some(BatchSelection {
            filters,
            declared,
            missing_combinations,
        }),
        missing_examples,
    })
}

impl BatchQueries {
    pub(crate) fn write_summary(&self, out: &mut impl Write) -> io::Result<()> {
        if let Some(selection) = &self.selection {
            writeln!(
                out,
                "selected={} declared={} missing_combinations={}",
                self.indices.len(),
                selection.declared.len(),
                selection.missing_combinations.0,
            )?;
            for example in &self.missing_examples {
                writeln!(out, "undeclared combination: {example}")?;
            }
        }
        Ok(())
    }
}
