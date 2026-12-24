//! Contracts for production queue admission and delivery bounds.

#[path = "../src/expression/queue.rs"]
mod queue;

use vstd::prelude::*;

verus! {
    fn admits(len: usize, cap: usize) -> (admitted: bool)
        ensures
            admitted == (len < cap),
            admitted ==> len as int + 1 <= cap as int,
    {
        queue::queue_has_room!(len, cap)
    }

    fn scan_bound(len: usize, fifo: bool) -> (bound: usize)
        ensures
            bound <= len,
            bound == (if fifo && len != 0 { 1 } else { len }),
    {
        queue::queue_scan_bound!(len, fifo)
    }

    // Characterize exactly which original queue indices a bounded scan visits.
    fn eligible(len: usize, fifo: bool, index: usize) -> (result: bool)
        ensures
            result == (index < len && (!fifo || index == 0)),
    {
        index < scan_bound(len, fifo)
    }
}
