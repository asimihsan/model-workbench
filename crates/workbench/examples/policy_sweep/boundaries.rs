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
}
