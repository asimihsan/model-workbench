//! Stable choices from an ordered, nonempty menu of enabled commands.

use std::num::NonZeroUsize;

/// Choose an index from an enabled menu without changing its order.
pub fn position(state: &mut u64, count: NonZeroUsize) -> usize {
    (word(state) % count.get() as u64) as usize
}

/// Advance the deterministic generator and return its next word.
pub fn word(state: &mut u64) -> u64 {
    // SplitMix64 with explicit wrapping and a fixed input order.
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut word = *state;
    word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    word ^ (word >> 31)
}
