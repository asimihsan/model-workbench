// Shared executable test for relation fairness on a repeating closed walk.
macro_rules! fair_on_loop {
    ($strong:expr, $enabled_somewhere:expr, $enabled_everywhere:expr, $occurs:expr) => {{
        $occurs
            || if $strong {
                !$enabled_somewhere
            } else {
                !$enabled_everywhere
            }
    }};
}
pub(crate) use fair_on_loop;

impl super::TemporalQuery {
    /// Certify that the selected constants cannot change grounded action arguments.
    /// Action enabledness can still change when a selected constant changes.
    pub fn fairness_ignores_constants(&self, selected: &[bool]) -> bool {
        crate::expression::dependencies::excludes_axes(
            self.fairness.iter().flat_map(|rule| &rule.arguments),
            selected,
        )
    }
}
