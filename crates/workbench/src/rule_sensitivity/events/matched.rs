use model_workbench_protocol::{
    Binding,
    event_subsets::{EventComparison, MatchedAssignment, MatchedOutcome},
};

use super::{Assessment, Diagnostic, invalid, result};
use crate::RuleSensitivityRow;

pub(super) fn compare(
    rows: &[RuleSensitivityRow],
    settings: usize,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    offset: usize,
    parameter: Option<&Binding>,
) -> Result<Vec<EventComparison>, Diagnostic> {
    let mut comparisons = Vec::new();
    for (left, &first) in scenarios.iter().enumerate() {
        for (right, &second) in scenarios.iter().enumerate().skip(left + 1) {
            for (cell, &property) in properties.iter().enumerate() {
                if activations.contains(&property) {
                    continue;
                }
                let mut assignments = Vec::with_capacity(settings);
                for index in 0..settings {
                    let first_row = offset + left * settings + index;
                    let second_row = offset + right * settings + index;
                    let a = &rows[first_row];
                    let b = &rows[second_row];
                    if a.identity.event_bindings != b.identity.event_bindings
                        || a.identity.parameter.as_ref() != parameter
                        || b.identity.parameter.as_ref() != parameter
                    {
                        return Err(invalid("event comparison settings do not match"));
                    }
                    assignments.push(MatchedAssignment {
                        first_row,
                        second_row,
                        outcome: classify(result(&a.cells[cell]), result(&b.cells[cell])),
                    });
                }
                comparisons.push(EventComparison {
                    first: first.to_owned(),
                    second: second.to_owned(),
                    property: property.to_owned(),
                    cell,
                    parameter: parameter.cloned(),
                    assignments,
                });
            }
        }
    }
    Ok(comparisons)
}

fn classify(first: Assessment, second: Assessment) -> MatchedOutcome {
    use Assessment::{Holds, Replayed, Unknown};
    match (first, second) {
        (Holds { .. }, Holds { .. }) => MatchedOutcome::BothHold,
        (Replayed, Replayed) => MatchedOutcome::BothViolate,
        (Replayed, Holds { .. }) => MatchedOutcome::FirstOnlyViolates,
        (Holds { .. }, Replayed) => MatchedOutcome::SecondOnlyViolates,
        (Unknown, _) | (_, Unknown) => MatchedOutcome::Unresolved,
    }
}
