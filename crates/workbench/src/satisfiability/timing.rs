//! Native wall-clock measurements for the opt-in structural experiment.

#[derive(Clone, Copy)]
pub(super) enum Phase {
    #[cfg(all(
        feature = "owned-structural-solver",
        feature = "instrumentation",
        not(target_family = "wasm")
    ))]
    ElaborateQuery,
    #[cfg(feature = "owned-structural-solver")]
    Compile,
    #[cfg(feature = "owned-structural-solver")]
    TargetPrepare,
    #[cfg(feature = "owned-structural-solver")]
    TargetSolve,
    #[cfg(feature = "owned-structural-solver")]
    FactsPrepare,
    #[cfg(feature = "owned-structural-solver")]
    FactsSolve,
    DecodeAssignment,
    ElaborateTypedCheck,
    EvaluateTypedCheck,
    MaterializeInstance,
    #[cfg(feature = "owned-structural-solver")]
    ProofCheck,
    #[cfg(feature = "owned-structural-solver")]
    ProofEncode,
}

#[derive(Debug, Default)]
pub(super) struct Timer {
    #[cfg(all(
        feature = "owned-structural-solver",
        feature = "instrumentation",
        not(target_family = "wasm")
    ))]
    nanos: Option<PhaseTimings>,
}

#[cfg(all(
    feature = "owned-structural-solver",
    feature = "instrumentation",
    not(target_family = "wasm")
))]
/// Inclusive wall time at each executed Workbench pipeline boundary, in nanoseconds.
#[derive(Debug, Default, serde::Serialize)]
pub struct PhaseTimings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elaborate_query: Option<u64>,
    pub compile: Option<u64>,
    pub target_prepare: Option<u64>,
    pub target_solve: Option<u64>,
    pub facts_prepare: Option<u64>,
    pub facts_solve: Option<u64>,
    pub decode_assignment: Option<u64>,
    pub elaborate_typed_check: Option<u64>,
    pub evaluate_typed_check: Option<u64>,
    pub materialize_instance: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof_check: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof_encode: Option<u64>,
}

impl Timer {
    #[cfg(all(
        feature = "owned-structural-solver",
        feature = "instrumentation",
        not(target_family = "wasm")
    ))]
    pub(super) fn enabled() -> Self {
        Self {
            nanos: Some(PhaseTimings::default()),
        }
    }

    #[cfg(all(
        feature = "owned-structural-solver",
        feature = "instrumentation",
        not(target_family = "wasm")
    ))]
    pub(super) fn finish(self) -> PhaseTimings {
        self.nanos.expect("only enabled timers return durations")
    }

    pub(super) fn measure<T>(&mut self, phase: Phase, execute: impl FnOnce() -> T) -> T {
        #[cfg(all(
            feature = "owned-structural-solver",
            feature = "instrumentation",
            not(target_family = "wasm")
        ))]
        if let Some(nanos) = &mut self.nanos {
            let started = std::time::Instant::now();
            let result = execute();
            let elapsed = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
            *match phase {
                Phase::ElaborateQuery => &mut nanos.elaborate_query,
                Phase::Compile => &mut nanos.compile,
                Phase::TargetPrepare => &mut nanos.target_prepare,
                Phase::TargetSolve => &mut nanos.target_solve,
                Phase::FactsPrepare => &mut nanos.facts_prepare,
                Phase::FactsSolve => &mut nanos.facts_solve,
                Phase::DecodeAssignment => &mut nanos.decode_assignment,
                Phase::ElaborateTypedCheck => &mut nanos.elaborate_typed_check,
                Phase::EvaluateTypedCheck => &mut nanos.evaluate_typed_check,
                Phase::MaterializeInstance => &mut nanos.materialize_instance,
                Phase::ProofCheck => &mut nanos.proof_check,
                Phase::ProofEncode => &mut nanos.proof_encode,
            } = Some(elapsed);
            return result;
        }
        let _ = phase;
        execute()
    }
}
