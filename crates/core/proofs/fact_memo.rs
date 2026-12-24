//! Contracts for the production fact memo's insertion decision.

#[path = "../src/search/instance/admission.rs"]
mod admission;

use vstd::prelude::*;

verus! {
    fn can_insert(
        accepting: bool,
        entries: usize,
        used_cells: usize,
        key_len: usize,
        max_entries: usize,
        max_cells: usize,
    ) -> (admitted: bool)
        ensures
            admitted == (accepting && entries < max_entries
                && used_cells as int + key_len as int <= max_cells as int),
    {
        admission::can_insert!(accepting, entries, used_cells, key_len, max_entries, max_cells)
    }

    // Model how the caller updates its counters and freezes after a refusal.
    fn account(
        accepting: bool,
        entries: usize,
        used_cells: usize,
        key_len: usize,
        max_entries: usize,
        max_cells: usize,
    ) -> (next: (bool, usize, usize))
        ensures
            next.0 ==> accepting && next.1 <= max_entries && next.2 <= max_cells,
            next.0 ==> next.1 as int == entries as int + 1
                && next.2 as int == used_cells as int + key_len as int,
            !next.0 ==> next.1 == entries && next.2 == used_cells,
    {
        if can_insert(accepting, entries, used_cells, key_len, max_entries, max_cells) {
            (true, entries + 1, used_cells + key_len)
        } else {
            (false, entries, used_cells)
        }
    }
}
