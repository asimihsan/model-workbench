//! Classify an event lattice separately for every environment and guarantee.

mod matched;

pub use model_workbench_protocol::event_subsets::EventSwitch;
use model_workbench_protocol::{
    event_subsets::{EventComparison, EventGroup, EventSummary, MinimalFailure},
    rule_subsets::FailureLocation,
};

use super::{
    Binding, Changes, Diagnostic, Document, RuleInputs, RuleSensitivityCell,
    RuleSensitivityEvidence, RuleSensitivityExecution, RuleSensitivityReport, Value,
    derive_setting, invalid,
    matrix::{MAX_CELLS, outcome, validate_activations},
    subsets::ordered_subsets,
    workers::run_rows,
};
use crate::{Outcome, QualityFinding};

#[derive(Debug)]
pub struct EventSubsetReport {
    pub checked: RuleSensitivityReport,
    pub summary: EventSummary,
    pub comparisons: Vec<EventComparison>,
}

/// Vary only the selected Boolean bindings in each fully bound scenario.
/// Evaluate the empty event set first, then increasing cardinality and name.
/// A minimum certifies a failing enabled set, not actual occurrence of every
/// event on the trace. Activation probes establish separate reachability, not occurrence on this trace.
pub fn compare_event_subsets(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    switches: &[EventSwitch],
    execution: RuleSensitivityExecution,
) -> Result<EventSubsetReport, Diagnostic> {
    execution.validate()?;
    if execution.limits.pairs {
        return Err(invalid("event comparison cannot use pair mode"));
    }
    if switches.len() > super::MAX_REMOVALS {
        return Err(invalid("too many event switches"));
    }
    let names: Vec<_> = switches.iter().map(|s| s.name.as_str()).collect();
    let RuleInputs {
        scenarios,
        properties,
        rules,
    } = RuleInputs::select(scenarios, properties, activations, &names)?;
    let size = 1usize << rules.len();
    if size * scenarios.len() * properties.len() > MAX_CELLS {
        return Err(invalid(format!(
            "sensitivity supports at most {MAX_CELLS} cells"
        )));
    }
    let mut switches = switches.to_vec();
    switches.sort_by(|a, b| a.name.cmp(&b.name));
    let masks = ordered_subsets(&rules);
    let derive = |scenario: &str, mask: usize| {
        let values: Vec<_> = switches
            .iter()
            .enumerate()
            .map(|(bit, switch)| Binding {
                name: switch.name.clone(),
                value: Value::Bool((mask & (1 << bit) != 0) == switch.enabled_when),
            })
            .collect();
        derive_setting(document, scenario, &properties, Changes::Events(&values))
    };
    for scenario in &scenarios {
        preflight(size, |mask| derive(scenario, mask), activations)?;
    }
    let settings =
        (0..size * scenarios.len()).map(|i| derive(scenarios[i / size], masks[i % size].0));
    let checked = run_rows(settings, properties.len(), activations, execution)?;
    let mut groups = Vec::new();
    for (environment, rows) in checked.rows.chunks_exact(size).enumerate() {
        for (cell, &property) in properties.iter().enumerate() {
            if activations.contains(&property) {
                continue;
            }
            let results: Vec<_> = rows.iter().map(|row| result(&row.cells[cell])).collect();
            let mut minimal_failing = Vec::new();
            for (index, absent_trigger_subsets) in minima(&masks, &results) {
                minimal_failing.push(MinimalFailure {
                    enabled: masks[index].1.iter().map(|&s| s.to_owned()).collect(),
                    evidence: FailureLocation {
                        row: environment * size + index,
                        cell,
                    },
                    absent_trigger_subsets,
                });
            }
            groups.push(EventGroup {
                scenario: scenarios[environment].to_owned(),
                property: property.to_owned(),
                complete: !results.contains(&Assessment::Unknown),
                minimal_failing,
            });
        }
    }
    let comparisons = matched::compare(&checked.rows, size, &scenarios, &properties, activations)?;
    Ok(EventSubsetReport {
        checked,
        summary: EventSummary { switches, groups },
        comparisons,
    })
}

// Mixed authored polarities can make an interior mask the largest source.
// Check every bounded recipe before funding searches. Drop each tree immediately.
fn preflight(
    size: usize,
    derive: impl Fn(usize) -> Result<super::DerivedRuleSetting, Diagnostic>,
    activations: &[&str],
) -> Result<(), Diagnostic> {
    validate_activations(&derive(0)?, activations)?;
    for mask in 1..size {
        derive(mask)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Assessment {
    Holds { absent: bool },
    Replayed,
    Unknown,
}

fn result(cell: &RuleSensitivityCell) -> Assessment {
    match outcome(cell) {
        Some(Outcome::Holds) => Assessment::Holds {
            absent: cell
                .check
                .as_ref()
                .is_some_and(|c| c.trigger_finding() == QualityFinding::TriggerAbsent),
        },
        Some(Outcome::Violation)
            if matches!(cell.evidence, RuleSensitivityEvidence::Verified { .. }) =>
        {
            Assessment::Replayed
        }
        _ => Assessment::Unknown,
    }
}

// No monotonicity assumption. An unresolved incomparable set cannot
// invalidate a local minimum, but it does prevent global completeness.
fn minima(masks: &[(usize, Vec<&str>)], results: &[Assessment]) -> Vec<(usize, usize)> {
    let mut certified = Vec::new();
    for (i, (mask, _)) in masks.iter().enumerate() {
        if results[i] != Assessment::Replayed {
            continue;
        }
        let mut absent = 0;
        let minimal = masks.iter().enumerate().all(|(j, (other, _))| {
            if mask == other || mask & other != *other {
                return true;
            }
            if let Assessment::Holds { absent: missing } = results[j] {
                absent += usize::from(missing);
                true
            } else {
                false
            }
        });
        if minimal {
            certified.push((i, absent));
        }
    }
    certified
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_rejects_oversized_interior_child_before_execution() {
        let source = "model Mixed { const a: Bool const b: Bool var x: Bool init { x } action idle() when x { x := true } invariant Safe = x scenario S { bind a = true bind b = false } }";
        let child = |doc: &Document, mask: usize| {
            derive_setting(
                doc,
                "S",
                &["Safe"],
                Changes::Events(&[
                    Binding {
                        name: "a".into(),
                        value: Value::Bool(mask & 1 != 0),
                    },
                    Binding {
                        name: "b".into(),
                        value: Value::Bool(mask & 2 != 0),
                    },
                ]),
            )
        };
        let doc = crate::prepare(source).unwrap();
        let length = child(&doc, 2).unwrap().source.len();
        let padded = format!(
            "{source}{}",
            " ".repeat(crate::SOURCE_BYTE_LIMIT + 1 - length)
        );
        let doc = crate::prepare(&padded).unwrap();
        for mask in [0, 1, 3] {
            child(&doc, mask).unwrap();
        }
        let error = preflight(4, |mask| child(&doc, mask), &[]).unwrap_err();
        assert!(error.to_string().contains("source exceeds"), "{error}");
    }

    use proptest::prelude::*;
    use std::collections::BTreeSet;

    fn compare(width: usize, table: &[u8]) {
        let rules = ["a", "b", "c", "d", "e", "f"];
        let masks = ordered_subsets(&rules[..width]);
        let results: Vec<_> = masks
            .iter()
            .map(|(mask, _)| match table[*mask] {
                0 => Assessment::Holds { absent: false },
                1 => Assessment::Replayed,
                2 => Assessment::Holds { absent: true },
                _ => Assessment::Unknown,
            })
            .collect();
        let actual = minima(&masks, &results);
        let sets: Vec<BTreeSet<_>> = masks
            .iter()
            .map(|(_, names)| names.iter().copied().collect())
            .collect();
        let mut expected = vec![];
        for (i, set) in sets.iter().enumerate() {
            if table[masks[i].0] != 1 {
                continue;
            }
            let smaller: Vec<_> = sets
                .iter()
                .enumerate()
                .filter(|(_, s)| s.len() < set.len() && s.is_subset(set))
                .map(|(j, _)| table[masks[j].0])
                .collect();
            if smaller.iter().all(|&v| matches!(v, 0 | 2)) {
                expected.push((i, smaller.iter().filter(|&&v| v == 2).count()));
            }
        }
        assert_eq!(actual, expected);
    }

    #[test]
    fn every_boolean_outcome_table_through_three_events() {
        for width in 1..=3 {
            for code in 0usize..1 << (1 << width) {
                let table: Vec<_> = (0..1 << width).map(|i| ((code >> i) & 1) as u8).collect();
                compare(width, &table);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn incomplete_nonmonotone_tables(width in 1usize..=6, table in prop::collection::vec(0u8..4,64)) {
            compare(width,&table);
        }
    }
}
