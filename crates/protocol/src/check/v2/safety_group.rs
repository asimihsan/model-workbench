//! Contiguous queries a shared traversal can address with name filters.

use super::STUDY_BATCH_MAX_ROWS;

/// Borrowed declaration fields used by shared safety grouping.
pub struct SafetyGroupQuery<'a> {
    pub scenario: &'a str,
    pub property: &'a str,
    pub kind: &'a str,
}

/// Count a contiguous group of safety queries in one scenario.
///
/// The complete selected declaration list is required to detect duplicate
/// names beyond the candidate group. Return zero when the caller should
/// check the query independently or the starting position is out of range.
pub fn safety_group_prefix<T>(
    queries: &[T],
    start: usize,
    declaration: impl Fn(&T) -> SafetyGroupQuery<'_>,
) -> usize {
    let Some(tail) = queries.get(start..) else {
        return 0;
    };
    let Some(first) = tail.first() else {
        return 0;
    };
    let scenario = declaration(first).scenario;
    tail.iter()
        .take(STUDY_BATCH_MAX_ROWS)
        .map(&declaration)
        .take_while(|query| {
            query.scenario == scenario
                && matches!(query.kind, "invariant" | "transition_invariant")
                && queries
                    .iter()
                    .map(&declaration)
                    .filter(|other| {
                        other.scenario == query.scenario && other.property == query.property
                    })
                    .take(2)
                    .count()
                    == 1
        })
        .count()
}
