// Shared executable decision, also used by the aggregate Verus proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AggregateOutcome {
    Cutoff,
    NoInstance,
    NoInitialState,
    Holds,
    Unreachable,
}

macro_rules! aggregate_exhaustion {
    ($exhausted:expr, $admissible:expr, $initialized:expr, $invariant:expr, $kind:ident) => {{
        if !$exhausted {
            $kind::Cutoff
        } else if !$admissible {
            $kind::NoInstance
        } else if !$initialized {
            $kind::NoInitialState
        } else if $invariant {
            $kind::Holds
        } else {
            $kind::Unreachable
        }
    }};
}
pub(crate) use aggregate_exhaustion;
