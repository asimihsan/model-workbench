//! Bounded shortest-subsequence search for reproducible failures.

use crate::Trial;

/// The result of examining subsequences in increasing length.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<Command, Evidence, Reason> {
    /// The first reproduced failure of minimum length in the given schedule.
    Shortest {
        commands: Vec<Command>,
        /// Zero-based positions in the original schedule.
        positions: Vec<usize>,
        evidence: Evidence,
    },
    /// Every proper subsequence was rejected.
    OriginalIsShortest,
    /// The attempt allowance ended before a conclusion.
    AttemptLimit,
    /// A required trial could not establish legality or reproducibility.
    Unresolved(Reason),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Search<Command, Evidence, Reason> {
    pub attempts: usize,
    pub outcome: Outcome<Command, Evidence, Reason>,
}

/// Search proper subsequences by length, then by lexicographic position.
///
/// Verify the original failure before calling this function. The adapter must
/// reset the implementation and verify legality and the selected failure on
/// each trial. This search preserves order and may require exponentially many
/// trials. Even identical command lists from different positions use separate
/// attempts. A cutoff or unresolved trial leaves the original available and
/// establishes no minimum.
///
/// ```
/// use model_workbench_conformance::{Trial, subsequences::{Outcome, shortest}};
/// use std::convert::Infallible;
///
/// let result = shortest(&['A', 'B', 'C', 'D'], 3, |commands| {
///     Ok::<_, Infallible>(match commands {
///         ['A', 'B', 'C', 'D'] | ['B'] => Trial::<_, ()>::SameFailure("reproduced"),
///         _ => Trial::Rejected,
///     })
/// }).unwrap();
/// assert_eq!(result.attempts, 3);
/// assert_eq!(result.outcome, Outcome::Shortest {
///     commands: vec!['B'],
///     positions: vec![1],
///     evidence: "reproduced",
/// });
/// ```
pub fn shortest<Command: Clone, Evidence, Reason, Error>(
    original: &[Command],
    limit: usize,
    mut trial: impl FnMut(&[Command]) -> Result<Trial<Evidence, Reason>, Error>,
) -> Result<Search<Command, Evidence, Reason>, Error> {
    let mut attempts = 0;
    for length in 0..original.len() {
        let mut positions: Vec<_> = (0..length).collect();
        let mut commands = Vec::with_capacity(length);
        loop {
            if attempts == limit {
                return Ok(Search {
                    attempts,
                    outcome: Outcome::AttemptLimit,
                });
            }
            commands.clear();
            commands.extend(positions.iter().map(|&index| original[index].clone()));
            attempts += 1;
            match trial(&commands)? {
                Trial::Rejected => {}
                Trial::SameFailure(evidence) => {
                    return Ok(Search {
                        attempts,
                        outcome: Outcome::Shortest {
                            commands,
                            positions,
                            evidence,
                        },
                    });
                }
                Trial::Unresolved(reason) => {
                    return Ok(Search {
                        attempts,
                        outcome: Outcome::Unresolved(reason),
                    });
                }
            }
            if !advance(&mut positions, original.len()) {
                break;
            }
        }
    }
    Ok(Search {
        attempts,
        outcome: Outcome::OriginalIsShortest,
    })
}

fn advance(positions: &mut [usize], width: usize) -> bool {
    let length = positions.len();
    let Some(pivot) = (0..length)
        .rev()
        .find(|&index| positions[index] < width - (length - index))
    else {
        return false;
    };
    let next = positions[pivot] + 1;
    for (offset, position) in positions[pivot..].iter_mut().enumerate() {
        *position = next + offset;
    }
    true
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use proptest::prelude::*;

    use super::*;
    use crate::deletions;

    #[test]
    fn a_noncontiguous_shortest_schedule_can_beat_the_greedy_reduction() {
        let original = ['A', 'B', 'C', 'D'];
        let trial = |candidate: &[char]| -> Result<Trial<Vec<char>, ()>, Infallible> {
            Ok(match candidate {
                ['A', 'B', 'C', 'D'] | ['A', 'D'] | ['B'] => Trial::SameFailure(candidate.to_vec()),
                _ => Trial::Rejected,
            })
        };
        let greedy = deletions::reduce(&original, 64, trial).unwrap();
        assert_eq!(greedy.reduced.unwrap().0, ['A', 'D']);
        assert_eq!(
            shortest(&original, 3, trial).unwrap(),
            Search {
                attempts: 3,
                outcome: Outcome::Shortest {
                    commands: vec!['B'],
                    positions: vec![1],
                    evidence: vec!['B'],
                },
            }
        );
        assert_eq!(
            shortest(&original, 2, trial).unwrap(),
            Search {
                attempts: 2,
                outcome: Outcome::AttemptLimit,
            }
        );
    }

    #[test]
    fn unresolved_trial_cannot_be_skipped_to_claim_a_shortest_failure() {
        let result = shortest(&[0, 1], 6, |candidate| {
            Ok::<_, Infallible>(match candidate {
                [0] => Trial::Unresolved("cutoff"),
                [1] => Trial::SameFailure(()),
                _ => Trial::Rejected,
            })
        })
        .unwrap();
        assert_eq!(result.attempts, 2);
        assert_eq!(result.outcome, Outcome::Unresolved("cutoff"));
    }

    #[test]
    fn the_last_allowed_rejection_can_finish_the_search() {
        let trial = |candidate: &[u8]| {
            Ok::<_, Infallible>(if candidate == [1, 2] {
                Trial::<_, ()>::SameFailure(())
            } else {
                Trial::Rejected
            })
        };
        assert_eq!(
            shortest(&[1, 2], 3, trial).unwrap(),
            Search {
                attempts: 3,
                outcome: Outcome::OriginalIsShortest,
            }
        );
        assert_eq!(
            shortest::<u8, (), (), Infallible>(&[], 0, |_| {
                panic!("empty verified input requires no trial")
            })
            .unwrap(),
            Search {
                attempts: 0,
                outcome: Outcome::OriginalIsShortest,
            }
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        #[test]
        fn agrees_with_an_independent_bitmask_oracle(
            commands in prop::collection::vec(0u8..5, 0..8),
            modulus in 1u8..5,
        ) {
            let selected = commands.iter().copied().sum::<u8>() % modulus;
            let reproduces = |candidate: &[u8]| candidate.iter().copied().sum::<u8>() % modulus == selected;
            let oracle = (0..1usize << commands.len())
                .map(|mask| {
                    let indices = (0..commands.len()).filter(|index| mask & (1 << index) != 0).collect::<Vec<_>>();
                    let candidate = indices.iter().map(|&index| commands[index]).collect::<Vec<_>>();
                    (indices, candidate)
                })
                .filter(|(_, candidate)| reproduces(candidate))
                .min_by(|(a, _), (b, _)| (a.len(), a).cmp(&(b.len(), b)))
                .expect("the original reproduces by construction");
            let found = shortest(&commands, 128, |candidate| {
                Ok::<_, Infallible>(if reproduces(candidate) {
                    Trial::<_, ()>::SameFailure(candidate.to_vec())
                } else {
                    Trial::Rejected
                })
            }).unwrap();
            if oracle.0.len() == commands.len() {
                prop_assert_eq!(found.outcome, Outcome::OriginalIsShortest);
                prop_assert_eq!(found.attempts, (1 << commands.len()) - 1);
            } else {
                prop_assert_eq!(found.outcome, Outcome::Shortest {
                    commands: oracle.1.clone(),
                    positions: oracle.0,
                    evidence: oracle.1,
                });
            }
        }
    }
}
