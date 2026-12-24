//! Contracts for the executable charge step used by Meter::charge.

#[path = "../src/budget/step.rs"]
mod step;

use vstd::prelude::*;

verus! {
    fn charge(work: u64, limit: Option<u64>) -> (result: (bool, u64))
        ensures
            match limit {
                Some(maximum) => {
                    if work >= maximum {
                        result == (false, work)
                    } else {
                        result.0
                        && result.1 as int == work as int + 1
                        && result.1 <= maximum
                    }
                },
                None => {
                    result.0
                    && result.1 as int
                        == if work == u64::MAX { work as int } else { work as int + 1 }
                },
            },
    {
        step::charge_step!(work, limit)
    }

    // The last available unit is spent once across sequential phases.
    fn last_unit_is_not_reusable(work: u64, limit: u64)
        requires
            work as int + 1 == limit as int,
    {
        let (check_admitted, after_check) = charge(work, Some(limit));
        assert(check_admitted && after_check == limit);
        let (replay_admitted, after_replay) = charge(after_check, Some(limit));
        assert(!replay_admitted && after_replay == after_check);
    }
}
