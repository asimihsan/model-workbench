//! Contract for the production aggregate verdict on traversal termination.

#[path = "../src/search/exhaustion.rs"]
mod exhaustion;

use exhaustion::AggregateOutcome;
use vstd::prelude::*;

verus! {
    #[verifier::external_type_specification]
    struct ExAggregateOutcome(AggregateOutcome);

    fn aggregate(exhausted: bool, admissible: bool, initialized: bool, invariant: bool)
        -> (result: AggregateOutcome)
        ensures
            (result is Cutoff) <==> !exhausted,
            (result is NoInstance) <==> (exhausted && !admissible),
            (result is NoInitialState) <==> (exhausted && admissible && !initialized),
            (result is Holds) <==> (exhausted && admissible && initialized && invariant),
            (result is Unreachable) <==> (exhausted && admissible && initialized && !invariant),
    {
        exhaustion::aggregate_exhaustion!(exhausted, admissible, initialized, invariant, AggregateOutcome)
    }
}
