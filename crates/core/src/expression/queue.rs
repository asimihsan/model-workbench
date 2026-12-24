// Shared with the isolated Verus queue proof.
macro_rules! queue_has_room {
    ($len:expr, $cap:expr) => {
        $len < $cap
    };
}

macro_rules! queue_scan_bound {
    ($len:expr, $fifo:expr) => {
        if $fifo && $len != 0 { 1 } else { $len }
    };
}

pub(crate) use {queue_has_room, queue_scan_bound};
