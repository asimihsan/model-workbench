//! Consistency of one variable's summary across aligned state positions.
use super::{BehaviorDifference, BehaviorObservable};

impl BehaviorObservable {
    fn valid_sample(&self) -> bool {
        self.first_difference
            .as_ref()
            .is_none_or(|sample| sample.name == self.name && sample.baseline != sample.alternative)
    }

    pub(super) fn agrees_with(&self, difference: Option<&BehaviorDifference>) -> bool {
        let Some(path) = difference else {
            return self.first_different_state.is_none();
        };
        let shown = path.changes.iter().find(|change| change.name == self.name);
        if shown.is_some() || path.omitted_names.contains(&self.name) {
            return self.first_different_state == Some(path.state)
                && shown
                    .zip(self.first_difference.as_ref())
                    .is_none_or(|(a, b)| {
                        a.baseline == b.baseline && a.alternative == b.alternative
                    });
        }
        self.first_different_state.is_none_or(|first| {
            first > path.state || (first == path.state && path.omitted > path.omitted_names.len())
        })
    }

    pub(super) fn fits_prefix(&self, states: usize, closed_entry: Option<usize>) -> bool {
        let Some(first) = self.first_different_state else {
            return self.differing_states == 0
                && self.first_difference.is_none()
                && self.last_state_differs == (states > 0).then_some(false);
        };
        // Both runs start at the same concrete initial state. Rejecting
        // that state leaves an empty prefix, with no last observation.
        if first == 0 || first >= states || !self.valid_sample() {
            return false;
        }
        let Some(last_differs) = self.last_state_differs else {
            return false;
        };
        // A closed lasso repeats the entry at the final position.
        // Each constrained position after the first change consumes
        // one slot. Earlier positions necessarily agreed.
        let mut minimum = 1;
        let mut maximum = states - first;
        for index in [Some(states - 1), closed_entry].into_iter().flatten() {
            if index <= first {
                if last_differs != (index == first) {
                    return false;
                }
            } else if last_differs {
                minimum += 1;
            } else {
                maximum -= 1;
            }
        }
        (minimum..=maximum).contains(&self.differing_states)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn exactly_the_summaries_of_small_aligned_histories_are_possible() {
        for states in 0usize..=8 {
            let entries = 0..states.saturating_sub(1);
            for entry in std::iter::once(None).chain(entries.map(Some)) {
                let mut possible = BTreeSet::new();
                for mask in 0..(1usize << states) {
                    let history: Vec<_> = (0..states).map(|i| mask & (1 << i) != 0).collect();
                    if history.first() == Some(&true)
                        || entry.is_some_and(|e| history[e] != history[states - 1])
                    {
                        continue;
                    }
                    possible.insert((
                        history.iter().position(|x| *x),
                        history.iter().filter(|x| **x).count(),
                        history.last().copied(),
                    ));
                }
                for first in std::iter::once(None).chain((0..=states).map(Some)) {
                    for count in 0..=states + 1 {
                        for last in [None, Some(false), Some(true)] {
                            let row = BehaviorObservable {
                                name: "running".into(),
                                differing_states: count,
                                first_different_state: first,
                                last_state_differs: last,
                                first_difference: None,
                            };
                            assert_eq!(
                                row.fits_prefix(states, entry),
                                possible.contains(&(first, count, last)),
                                "{states} positions, loop {entry:?}, {row:?}",
                            );
                        }
                    }
                }
            }
        }
    }
}
