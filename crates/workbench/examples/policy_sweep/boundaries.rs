//! Inclusion boundaries for a bounded Boolean policy sweep.

use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Verdict {
    Holds,
    Violation,
    Unknown,
}

#[derive(Debug, Default, Eq, PartialEq, Serialize)]
pub(super) struct Boundaries {
    pub minimal_holds: Vec<usize>,
    pub maximal_violations: Vec<usize>,
    pub unresolved: Vec<usize>,
    pub uncertain_minimal_holds: Vec<usize>,
    pub uncertain_maximal_violations: Vec<usize>,
}

fn strict_subset(a: usize, b: usize) -> bool {
    a != b && a & b == a
}

// The masks are dense and in canonical numeric order. No inference is made
// from a holding or violating mask about any neighboring mask's verdict.
pub(super) fn summarize(rows: &[Verdict]) -> Boundaries {
    assert!(rows.len().is_power_of_two() && rows.len() <= 256);
    let mut boundaries = Boundaries::default();
    for (mask, &verdict) in rows.iter().enumerate() {
        let (dominates, certain, uncertain) = match verdict {
            Verdict::Unknown => {
                boundaries.unresolved.push(mask);
                continue;
            }
            Verdict::Holds => (
                strict_subset as fn(usize, usize) -> bool,
                &mut boundaries.minimal_holds,
                &mut boundaries.uncertain_minimal_holds,
            ),
            Verdict::Violation => (
                (|a, b| strict_subset(b, a)) as fn(usize, usize) -> bool,
                &mut boundaries.maximal_violations,
                &mut boundaries.uncertain_maximal_violations,
            ),
        };
        let mut incomplete = false;
        let dominated = rows.iter().enumerate().any(|(other, &outcome)| {
            if !dominates(other, mask) {
                return false;
            }
            incomplete |= outcome == Verdict::Unknown;
            outcome == verdict
        });
        if !dominated {
            if incomplete {
                uncertain.push(mask);
            } else {
                certain.push(mask);
            }
        }
    }
    boundaries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoffs_leave_boundaries_uncertain_without_an_observed_dominator() {
        use Verdict::*;
        let rows = [
            Holds, Violation, Unknown, Holds, Holds, Unknown, Violation, Unknown,
        ];
        let summary = summarize(&rows);
        assert_eq!(summary.minimal_holds, [0]);
        assert!(summary.maximal_violations.is_empty());
        assert_eq!(summary.uncertain_maximal_violations, [1, 6]);
        assert_eq!(summary.unresolved, [2, 5, 7]);
    }

    #[test]
    fn every_two_switch_result_matches_a_set_based_oracle() {
        use std::collections::BTreeSet;

        use Verdict::*;
        let masks = [
            BTreeSet::new(),
            BTreeSet::from([0]),
            BTreeSet::from([1]),
            BTreeSet::from([0, 1]),
        ];
        for mut assignment in 0..81 {
            let rows: [Verdict; 4] = std::array::from_fn(|_| {
                let verdict = [Holds, Violation, Unknown][assignment % 3];
                assignment /= 3;
                verdict
            });
            let mut expected = Boundaries::default();
            for (index, current) in masks.iter().enumerate() {
                let verdict = rows[index];
                if verdict == Unknown {
                    expected.unresolved.push(index);
                    continue;
                }
                let mut comparable = Vec::new();
                for (neighbor, other) in masks.iter().enumerate() {
                    if neighbor != index
                        && match verdict {
                            Holds => other.is_subset(current),
                            Violation => other.is_superset(current),
                            Unknown => unreachable!(),
                        }
                    {
                        comparable.push(rows[neighbor]);
                    }
                }
                if comparable.contains(&verdict) {
                    continue;
                }
                match (verdict, comparable.contains(&Unknown)) {
                    (Holds, false) => expected.minimal_holds.push(index),
                    (Holds, true) => expected.uncertain_minimal_holds.push(index),
                    (Violation, false) => expected.maximal_violations.push(index),
                    (Violation, true) => expected.uncertain_maximal_violations.push(index),
                    (Unknown, _) => unreachable!(),
                }
            }
            assert_eq!(summarize(&rows), expected, "{rows:?}");
        }
    }
}
