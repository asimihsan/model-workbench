//! Contract for the production fairness test over a repeating loop.

#[path = "../src/search/temporal/fairness.rs"]
mod fairness;

use vstd::prelude::*;

verus! {
    fn fair(strong: bool, enabled_somewhere: bool, enabled_everywhere: bool, occurs: bool)
        -> (result: bool)
        ensures
            strong ==> (result <==> (!enabled_somewhere || occurs)),
            !strong ==> (result <==> (!enabled_everywhere || occurs)),
    {
        fairness::fair_on_loop!(strong, enabled_somewhere, enabled_everywhere, occurs)
    }
}
