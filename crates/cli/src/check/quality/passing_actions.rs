//! Summarize named actions across the selected checks without running another search.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Write},
    rc::Rc,
};

use model_workbench::{ActionActivityReport, Outcome, QueryDescription, QueryKind};

const UNDECLARED_EXAMPLES: usize = 8;

#[derive(Default)]
pub(in crate::check) struct PassingActions<'a> {
    properties: BTreeMap<&'a str, Property<'a>>,
    selected_scenarios: BTreeSet<&'a str>,
    actions: BTreeSet<Rc<str>>,
}

#[derive(Default)]
struct Property<'a> {
    scenarios: Vec<&'a str>,
    passing: usize,
    unresolved: usize,
    missing: usize,
    actions: BTreeMap<Rc<str>, Activity<'a>>,
}

#[derive(Default)]
struct Activity<'a> {
    first_passing_observation: Option<&'a str>,
    first_failing_observation: Option<&'a str>,
    complete_passing_scans: usize,
}

impl PassingActions<'_> {
    pub(in crate::check) fn render(&self, out: &mut impl Write) -> io::Result<()> {
        for (name, property) in &self.properties {
            writeln!(
                out,
                "quality    {name} across selected scenarios passing={} unresolved={} undeclared={} scenarios={}",
                property.passing,
                property.unresolved + property.missing,
                property.missing,
                property.scenarios.join(","),
            )?;
            if property.missing != 0 {
                let checked: BTreeSet<_> = property.scenarios.iter().copied().collect();
                let examples: Vec<_> = self
                    .selected_scenarios
                    .difference(&checked)
                    .take(UNDECLARED_EXAMPLES)
                    .copied()
                    .collect();
                write!(out, "  undeclared checks in {}", examples.join(", "))?;
                if property.missing > examples.len() {
                    write!(out, " (+{} more)", property.missing - examples.len())?;
                }
                writeln!(out)?;
            }
            for (name, activity) in &property.actions {
                let finding = if activity.first_passing_observation.is_some() {
                    "observed_passing"
                } else if property.passing == 0
                    || property.unresolved != 0
                    || property.missing != 0
                    || activity.complete_passing_scans != property.passing
                {
                    "unknown"
                } else if activity.first_failing_observation.is_some() {
                    "only_failing"
                } else {
                    "absent_from_passing"
                };
                write!(out, "  action {name} coverage={finding}")?;
                if let Some(scenario) = activity.first_passing_observation {
                    write!(out, " observed_passing_in={scenario}")?;
                }
                if let Some(scenario) = activity.first_failing_observation {
                    write!(out, " observed_failing_in={scenario}")?;
                }
                writeln!(out)?;
            }
        }
        Ok(())
    }
}

impl<'a> PassingActions<'a> {
    pub(in crate::check) fn new(queries: impl Iterator<Item = &'a QueryDescription>) -> Self {
        let mut summary = Self::default();
        for query in queries {
            summary.selected_scenarios.insert(query.scenario.as_str());
            if matches!(
                query.kind,
                QueryKind::Invariant | QueryKind::TransitionInvariant | QueryKind::Temporal
            ) {
                summary
                    .properties
                    .entry(&query.property)
                    .or_default()
                    .scenarios
                    .push(&query.scenario);
            }
        }
        let scenario_count = summary.selected_scenarios.len();
        summary.properties.retain(|_, property| {
            property.missing = scenario_count - property.scenarios.len();
            scenario_count >= 2
        });
        summary
    }

    pub(in crate::check) fn observe(
        &mut self,
        query: &'a QueryDescription,
        outcome: Option<Outcome>,
        activity: Option<&ActionActivityReport>,
    ) {
        let Some(property) = self.properties.get_mut(query.property.as_str()) else {
            return;
        };
        match outcome {
            Some(Outcome::Holds) => property.passing += 1,
            Some(Outcome::Violation) => {}
            _ => property.unresolved += 1,
        }
        let Some(activity) = activity else { return };
        for row in &activity.rows {
            let name = if let Some(name) = self.actions.get(row.action.as_str()) {
                Rc::clone(name)
            } else {
                let name: Rc<str> = Rc::from(row.action.as_str());
                self.actions.insert(Rc::clone(&name));
                name
            };
            let action = property.actions.entry(name).or_default();
            if outcome == Some(Outcome::Holds) {
                action.complete_passing_scans += usize::from(activity.exhaustive);
                if row.named != 0 {
                    action
                        .first_passing_observation
                        .get_or_insert(&query.scenario);
                }
            } else if outcome == Some(Outcome::Violation) && row.named != 0 {
                action
                    .first_failing_observation
                    .get_or_insert(&query.scenario);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model_workbench::{ActionActivityFinding, ActionActivityRow};
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn classification_matches_quantified_reference(
            inputs in prop::collection::vec((0u8..4, any::<bool>(), any::<bool>(), any::<bool>()), 2..=6),
            unchecked_scenarios in 0usize..13,
        ) {
            let observations: Vec<_> = inputs
                .into_iter()
                .map(|(outcome, seen, exhaustive, listed)| {
                    let outcome = [Some(Outcome::Holds), Some(Outcome::Violation), Some(Outcome::Cutoff), None][outcome as usize];
                    (outcome, seen, exhaustive, listed)
                })
                .collect();
            let queries: Vec<_> = (0..observations.len() + unchecked_scenarios).map(|index| QueryDescription {
                scenario: format!("S{index}"),
                property: if index < observations.len() { "Safe" } else { "Other" }.into(),
                kind: QueryKind::Invariant,
                expectation: None,
            }).collect();
            let mut actual = PassingActions::new(queries.iter());
            for (query, &(outcome, seen, exhaustive, listed)) in queries.iter().zip(&observations) {
                let action = ActionActivityReport {
                    exhaustive,
                    initialized_instances: 1,
                    rows: if listed {
                        vec![ActionActivityRow {
                            action: "deliver".into(),
                            named: u64::from(seen),
                            changing: u64::from(seen),
                            finding: ActionActivityFinding::from_counts(exhaustive, u64::from(seen), u64::from(seen)),
                        }]
                    } else {
                        Vec::new()
                    },
                };
                actual.observe(query, outcome, Some(&action));
            }
            let mut text = Vec::new();
            actual.render(&mut text).unwrap();
            let text = String::from_utf8(text).unwrap();
            let property_report = text
                .split_once("quality    Safe across selected scenarios ")
                .expect("the selected scenarios include Safe")
                .1;
            let actual_gap = property_report
                .lines()
                .find_map(|line| line.strip_prefix("  undeclared checks in "));
            let expected_gap = if unchecked_scenarios == 0 {
                None
            } else {
                let mut missing: Vec<_> = queries[observations.len()..]
                    .iter()
                    .map(|query| query.scenario.as_str())
                    .collect();
                missing.sort_unstable();
                let mut shown = missing[..missing.len().min(8)].join(", ");
                if missing.len() > 8 {
                    shown.push_str(&format!(" (+{} more)", missing.len() - 8));
                }
                Some(shown)
            };
            prop_assert_eq!(actual_gap, expected_gap.as_deref());
            let any_passing = observations.iter().any(|(outcome, _, _, _)| *outcome == Some(Outcome::Holds));
            let all_resolved = observations.iter().all(|(outcome, _, _, _)| matches!(outcome, Some(Outcome::Holds | Outcome::Violation)));
            let all_passes_cover = observations.iter().all(|(outcome, _, exhaustive, listed)| *outcome != Some(Outcome::Holds) || (*exhaustive && *listed));
            let observed_in = |expected| observations.iter()
                .position(|(outcome, seen, _, listed)| *outcome == Some(expected) && *seen && *listed)
                .map(|index| queries[index].scenario.as_str());
            let passing_example = observed_in(Outcome::Holds);
            let failing_example = observed_in(Outcome::Violation);
            let expected = if passing_example.is_some() {
                "observed_passing"
            } else if unchecked_scenarios == 0 && all_resolved && any_passing && all_passes_cover {
                if failing_example.is_some() { "only_failing" } else { "absent_from_passing" }
            } else {
                "unknown"
            };
            let expected = [
                Some(expected.to_owned()),
                passing_example.map(|scenario| format!("observed_passing_in={scenario}")),
                failing_example.map(|scenario| format!("observed_failing_in={scenario}")),
            ].into_iter().flatten().collect::<Vec<_>>().join(" ");
            let finding = property_report.lines().find_map(|line| line.strip_prefix("  action deliver coverage="));
            prop_assert_eq!(finding, observations.iter().any(|(_, _, _, listed)| *listed).then_some(expected.as_str()));
        }
    }
}
