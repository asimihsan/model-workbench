//! Shared executable boundary predicate for filling a private contiguous row.
macro_rules! cursor_has_room {
    ($cursor:expr, $end:expr) => {
        $cursor < $end
    };
}
pub(crate) use cursor_has_room;
