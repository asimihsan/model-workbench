//! Bounded contiguous deletions for a conformance schedule.
//!
//! The consumer verifies the original recording and supplies the legal and
//! reproducible same-failure decision for each fresh trial.

/// The adapter's assessment after a fresh attempt of a candidate schedule.
pub enum Trial<Evidence, Stop> {
    Rejected,
    SameFailure(Evidence),
    Unresolved(Stop),
}

#[derive(Debug, PartialEq, Eq)]
/// Why deletion stopped. Exhaustion is relative to contiguous deletion.
pub enum Stop<Reason> {
    NoFurtherDeletion,
    AttemptLimit,
    Unresolved(Reason),
}

/// Best reproduced result and attempt count, including incomplete reductions.
pub struct Reduction<Command, Evidence, Reason> {
    pub stop: Stop<Reason>,
    pub attempts: usize,
    pub reduced: Option<(Vec<Command>, Evidence)>,
}

/// Try contiguous deletions longest first, repeating after each accepted reduction.
///
/// The caller verifies the original failure before calling this function. Each
/// trial must independently check legality and the same failure. Neither a
/// rejected trial nor an unresolved one replaces the best reproduced schedule.
pub fn reduce<Command: Clone, Evidence, Reason, Error>(
    original: &[Command],
    limit: usize,
    mut trial: impl FnMut(&[Command]) -> Result<Trial<Evidence, Reason>, Error>,
) -> Result<Reduction<Command, Evidence, Reason>, Error> {
    let mut result: Reduction<Command, Evidence, Reason> = Reduction {
        stop: Stop::NoFurtherDeletion,
        attempts: 0,
        reduced: None,
    };
    'search: loop {
        let current = result
            .reduced
            .as_ref()
            .map_or(original, |(commands, _)| commands.as_slice());
        for width in (1..=current.len()).rev() {
            for start in 0..=current.len() - width {
                if result.attempts == limit {
                    result.stop = Stop::AttemptLimit;
                    return Ok(result);
                }
                result.attempts += 1;
                let mut candidate = Vec::with_capacity(current.len() - width);
                candidate.extend_from_slice(&current[..start]);
                candidate.extend_from_slice(&current[start + width..]);
                match trial(&candidate)? {
                    Trial::Rejected => {}
                    Trial::SameFailure(evidence) => {
                        result.reduced = Some((candidate, evidence));
                        continue 'search;
                    }
                    Trial::Unresolved(reason) => {
                        result.stop = Stop::Unresolved(reason);
                        return Ok(result);
                    }
                }
            }
        }
        return Ok(result);
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use proptest::prelude::*;

    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        #[test]
        fn deleting_noise_retains_the_same_ordered_failure(noise in prop::collection::vec(0u8..3, 3..12)) {
            let first = noise.len() / 3;
            let second = noise.len() * 2 / 3;
            let original = [
                &noise[..first],
                &[3],
                &noise[first..second],
                &[4],
                &noise[second..],
            ].concat();
            let result = reduce(&original, 2048, |candidate| {
                let position = candidate.iter().position(|command| *command == 3);
                let later = candidate.iter().rposition(|command| *command == 4);
                Ok::<_, Infallible>(
                    if position.zip(later).is_some_and(|(first, last)| first < last) {
                        Trial::<_, ()>::SameFailure(candidate.to_vec())
                    } else {
                        Trial::Rejected
                    },
                )
            }).unwrap();
            prop_assert_eq!(result.stop, Stop::NoFurtherDeletion);
            prop_assert_eq!(result.reduced, Some((vec![3, 4], vec![3, 4])));
        }
    }

    #[test]
    fn a_later_unresolved_trial_keeps_the_last_reproduced_failure() {
        let mut attempts = 0;
        let result = reduce(&[0, 1], 3, |candidate| {
            attempts += 1;
            Ok::<_, Infallible>(match candidate {
                [1] => Trial::SameFailure("recording"),
                [] if attempts == 1 => Trial::Rejected,
                [] => Trial::Unresolved("cutoff"),
                _ => Trial::Rejected,
            })
        })
        .unwrap();
        assert_eq!(result.reduced, Some((vec![1], "recording")));
        assert_eq!(result.stop, Stop::Unresolved("cutoff"));
        assert_eq!(result.attempts, 3);
    }
}
