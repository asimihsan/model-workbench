//! CLI execution routes and their inventory, declared together.

use std::path::PathBuf;

macro_rules! commands {
    ($($(#[cfg($condition:meta)])? $name:ident $(($payload:ty))? $({$($fields:tt)*})?,)*) => {
        pub(crate) enum Command {
            $($(#[cfg($condition)])? $name $(($payload))? $({$($fields)*})?,)*
        }

        pub(crate) const ROUTES: &[&str] = &[
            $($(#[cfg($condition)])? stringify!($name),)*
        ];
    };
}

commands! {
    Help(Option<crate::help::Topic>),
    Version,
    Skill(crate::skill::Request),
    CompareRuns {
        before: PathBuf,
        after: PathBuf,
    },
    Bundle(crate::bundle::Arguments),
    Check(crate::check::Request),
    VerifiedCheck(crate::check::versioned::Request),
    #[cfg(feature = "behavioral-reduction-study")]
    ReducedCheck(crate::check::reduced::Request),
    #[cfg(feature = "behavioral-reduction-study")]
    ReducedBatch(crate::check::reduced::batch::Request),
    CheckAll(crate::check::BatchRequest),
    VerifiedBatch(crate::check::versioned::batch::Request),
    OwnedCheck(crate::owned_check::Request),
    ReplayProof(crate::proof_replay::Request),
    Fairness(crate::fairness::Request),
    Compare(crate::scenario_compare::Request),
    Contrast(Box<crate::contrast::Request>),
    Quality(crate::quality::Request),
    InspectProperty(crate::inspection::Request),
    Refine(crate::refinement::Request),
    ReplayRefinement(crate::refinement::ReplayRequest),
    Sensitivity(crate::sensitivity::Request),
    CheckRecording(crate::recording::Request),
    Review(crate::review::Request),
    Enumerate(crate::enumeration::Request),
    Replay(crate::replay::Request),
}
