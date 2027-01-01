//! Produce model declarations without starting a search.

use model_workbench_protocol::{
    Scope,
    check::v2::{QueryDescription, SelectedQueries},
    wire::describe::{DescribeArguments, DescribeKind, DescribeReport, ModelDescription},
};

use super::Session;
use crate::Diagnostic;

pub(super) fn execute(
    session: &mut Session,
    request: DescribeArguments<'_>,
) -> Result<DescribeReport<'static>, Diagnostic> {
    let DescribeArguments {
        source,
        include_variables,
        include_fairness_groups,
        include_reduction_choices,
        include_locations,
        include_action_locations,
        filters,
    } = request;
    let document = session.document(&source)?;
    let mut fairness_groups = include_fairness_groups.then(Vec::new);
    let mut reduction_choices = include_reduction_choices.then(Scope::new);
    let (description, variables) =
        if include_variables || include_fairness_groups || include_reduction_choices {
            let (description, variables) = crate::elaborate::describe_with_variables(
                document.tree.root(),
                fairness_groups.as_mut(),
                reduction_choices.as_mut(),
            )?;
            (description, include_variables.then_some(variables))
        } else {
            (crate::describe(document)?, None)
        };
    let selection = if filters.is_empty() {
        None
    } else {
        let selected = crate::select_batch_queries(&description.queries, filters)?;
        selected.selection.map(|selection| SelectedQueries {
            indices: selected.indices,
            missing_combinations: selection.missing_combinations,
            missing_examples: selected.missing_examples,
        })
    };
    let locations = if include_locations || include_action_locations {
        Some(crate::elaborate::locations(
            document.tree.root(),
            document.source_sha256(),
            &source,
            include_action_locations,
        )?)
    } else {
        None
    };
    Ok(DescribeReport {
        kind: DescribeKind::Description,
        description: ModelDescription {
            model: description.model.into(),
            queries: description
                .queries
                .into_iter()
                .map(|query| QueryDescription {
                    scenario: query.scenario.into(),
                    property: query.property.into(),
                    kind: query.kind,
                    expectation: query.expectation.map(Into::into),
                })
                .collect(),
        },
        fairness_groups,
        reduction_choices,
        variables,
        selection,
        locations,
    })
}
