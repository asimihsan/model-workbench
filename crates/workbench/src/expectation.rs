//! Outcomes a query declares it expects, written `expect WORD` after the query.
//!
//! A model that records each query's expected result can be rerun as a regression
//! suite: a check whose verdict differs from its declaration fails, and the reader of
//! the model sees the expected result beside the question instead of in a comment.

use serde::{Deserialize, Serialize};

use crate::{Outcome, QueryKind};

/// The verdict a query declares. Each kind of query has two, and a cutoff is never
/// expected: it leaves the question open rather than answering it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Expectation {
    /// `check I in S expect holds`, for an invariant or temporal property.
    Holds,
    /// `check I in S expect violation`.
    Violation,
    /// `find reachable P in S expect found`.
    Found,
    /// `find reachable P in S expect unreachable`.
    Unreachable,
    /// `find instance P in S expect found`.
    InstanceFound,
    /// `find instance P in S expect not_found`.
    InstanceNotFound,
}

/// How a check's verdict compares with what its query declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Judgement {
    Met,
    Unmet,
    /// The search was cut off, so it has no verdict to compare.
    Unresolved,
}

impl Expectation {
    /// The verdict this expectation names.
    pub fn outcome(self) -> Outcome {
        match self {
            Self::Holds => Outcome::Holds,
            Self::Violation => Outcome::Violation,
            Self::Found => Outcome::Found,
            Self::Unreachable => Outcome::Unreachable,
            Self::InstanceFound => Outcome::InstanceFound,
            Self::InstanceNotFound => Outcome::InstanceNotFound,
        }
    }

    /// How it is written after `expect`.
    pub fn word(self) -> &'static str {
        match self {
            Self::Holds => "holds",
            Self::Violation => "violation",
            Self::Found | Self::InstanceFound => "found",
            Self::Unreachable => "unreachable",
            Self::InstanceNotFound => "not_found",
        }
    }

    /// The words that start the query this expectation follows.
    pub fn query_keyword(self) -> &'static str {
        match self {
            Self::Holds | Self::Violation => QueryKind::Invariant.keyword(),
            Self::Found | Self::Unreachable => QueryKind::Reachable.keyword(),
            Self::InstanceFound | Self::InstanceNotFound => QueryKind::Structural.keyword(),
        }
    }

    pub fn judge(self, outcome: Outcome) -> Judgement {
        if outcome == Outcome::Cutoff {
            Judgement::Unresolved
        } else if outcome == self.outcome() {
            Judgement::Met
        } else {
            Judgement::Unmet
        }
    }

    /// The two expectations a query of `kind` may declare, in the order its words are
    /// listed in a diagnostic.
    pub fn for_kind(kind: QueryKind) -> [Self; 2] {
        match kind {
            QueryKind::Structural => [Self::InstanceFound, Self::InstanceNotFound],
            QueryKind::Reachable => [Self::Found, Self::Unreachable],
            QueryKind::StructuralInvariant
            | QueryKind::Invariant
            | QueryKind::TransitionInvariant
            | QueryKind::Temporal => [Self::Holds, Self::Violation],
        }
    }

    /// Read `word` as an expectation for a query of `kind`.
    pub(crate) fn read(kind: QueryKind, word: &str) -> Option<Self> {
        Self::for_kind(kind)
            .into_iter()
            .find(|expectation| expectation.word() == word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [QueryKind; 6] = [
        QueryKind::Structural,
        QueryKind::StructuralInvariant,
        QueryKind::Reachable,
        QueryKind::Invariant,
        QueryKind::TransitionInvariant,
        QueryKind::Temporal,
    ];

    #[test]
    fn each_word_reads_back_as_itself_for_its_kind() {
        for kind in KINDS {
            for expectation in Expectation::for_kind(kind) {
                assert_eq!(
                    Expectation::read(kind, expectation.word()),
                    Some(expectation)
                );
            }
        }
    }

    #[test]
    fn words_of_another_kind_are_rejected() {
        assert_eq!(Expectation::read(QueryKind::Invariant, "found"), None);
        assert_eq!(Expectation::read(QueryKind::Reachable, "holds"), None);
        assert_eq!(Expectation::read(QueryKind::Reachable, "not_found"), None);
        assert_eq!(
            Expectation::read(QueryKind::Structural, "unreachable"),
            None
        );
        assert_eq!(Expectation::read(QueryKind::Temporal, "violated"), None);
    }

    #[test]
    fn a_cutoff_is_never_met_or_unmet() {
        for kind in KINDS {
            for expectation in Expectation::for_kind(kind) {
                assert_eq!(expectation.judge(Outcome::Cutoff), Judgement::Unresolved);
                assert_eq!(expectation.judge(expectation.outcome()), Judgement::Met);
                for other in Expectation::for_kind(kind) {
                    if other != expectation {
                        assert_eq!(expectation.judge(other.outcome()), Judgement::Unmet);
                    }
                }
            }
        }
    }
}
