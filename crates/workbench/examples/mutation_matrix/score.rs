use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Verdict {
    Holds,
    Violates,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Activation {
    Exercised,
    Unreachable,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Score {
    Detected,
    Survived,
    Unexercised,
    BaselineAlreadyFailing,
    Inconclusive,
}

/// Score only completed observations. A reachable fault and a violation
/// count as completed observations only after their witnesses replay.
pub(super) fn classify(reference: Verdict, mutant: Verdict, activation: Activation) -> Score {
    match (reference, mutant, activation) {
        (Verdict::Unknown, _, _) | (_, Verdict::Unknown, _) | (_, _, Activation::Unknown) => {
            Score::Inconclusive
        }
        (Verdict::Violates, _, _) => Score::BaselineAlreadyFailing,
        (Verdict::Holds, _, Activation::Unreachable) => Score::Unexercised,
        (Verdict::Holds, Verdict::Holds, Activation::Exercised) => Score::Survived,
        (Verdict::Holds, Verdict::Violates, Activation::Exercised) => Score::Detected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scored_cell_has_complete_evidence() {
        for reference in [Verdict::Holds, Verdict::Violates, Verdict::Unknown] {
            for mutant in [Verdict::Holds, Verdict::Violates, Verdict::Unknown] {
                for activation in [
                    Activation::Exercised,
                    Activation::Unreachable,
                    Activation::Unknown,
                ] {
                    let score = classify(reference, mutant, activation);
                    assert_eq!(
                        score == Score::Inconclusive,
                        reference == Verdict::Unknown
                            || mutant == Verdict::Unknown
                            || activation == Activation::Unknown
                    );
                    assert_eq!(
                        score == Score::Detected,
                        (reference, mutant, activation)
                            == (Verdict::Holds, Verdict::Violates, Activation::Exercised)
                    );
                    assert_eq!(
                        score == Score::Survived,
                        (reference, mutant, activation)
                            == (Verdict::Holds, Verdict::Holds, Activation::Exercised)
                    );
                    if activation == Activation::Unreachable && reference == Verdict::Holds {
                        assert_eq!(score == Score::Unexercised, mutant != Verdict::Unknown);
                    }
                    if reference == Verdict::Violates {
                        assert_eq!(
                            score == Score::BaselineAlreadyFailing,
                            mutant != Verdict::Unknown && activation != Activation::Unknown
                        );
                    }
                }
            }
        }
    }
}
