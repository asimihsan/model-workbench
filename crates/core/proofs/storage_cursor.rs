//! Proves the production CSR cursor boundary; not a proof of graph semantics.
#[path = "../src/storage/cursor.rs"]
mod cursor;
use vstd::prelude::*;
verus! {
    fn has_room(cursor: usize, end: usize) -> (room: bool)
        ensures
            room == (cursor < end),
            room ==> cursor < usize::MAX,
            room ==> cursor as int + 1 <= end as int,
    {
        cursor::cursor_has_room!(cursor, end)
    }
}
