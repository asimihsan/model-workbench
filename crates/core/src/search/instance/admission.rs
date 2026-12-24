// Shared with the isolated Verus fact memo proof.
macro_rules! can_insert {
    ($accepting:expr, $entries:expr, $used_cells:expr, $key_len:expr, $max_entries:expr, $max_cells:expr) => {
        $accepting
            && $entries < $max_entries
            && $used_cells <= $max_cells
            && $key_len <= $max_cells - $used_cells
    };
}

pub(super) use can_insert;
