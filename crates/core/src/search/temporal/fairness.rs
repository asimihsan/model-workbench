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
