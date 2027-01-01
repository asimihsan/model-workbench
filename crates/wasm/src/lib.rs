//! JavaScript adapter for the portable Workbench JSON API.
use wasm_bindgen::prelude::*;

#[cfg(feature = "safety-orbit-study")]
mod safety_orbit_study;

#[cfg(feature = "safety-orbit-study")]
pub use safety_orbit_study::check_safety_study;

#[wasm_bindgen]
pub fn execute(request: &str) -> String {
    model_workbench::wire::execute_json(request)
}

/// Return the operations and schema roots compiled into this engine.
#[wasm_bindgen]
pub fn wire_operations() -> String {
    serde_json::to_string(model_workbench::wire::OPERATIONS)
        .expect("wire operation records contain only strings")
}

/// Check original JSON bytes for wire and domain consistency. Replay and source
/// binding still need verification before the report can be used as evidence.
#[wasm_bindgen]
pub fn fairness_relaxation_issue(report: &[u8]) -> Option<String> {
    model_workbench::wire::fairness_relaxation_issue(report).map(|issue| issue.rule_id().to_owned())
}

/// Worker-owned session. Terminating the Worker drops the complete cache.
#[wasm_bindgen]
#[derive(Default)]
pub struct WorkbenchSession(model_workbench::wire::Session);

#[wasm_bindgen]
impl WorkbenchSession {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn execute(&mut self, request: &str) -> String {
        self.0.execute_json(request)
    }
}

#[wasm_bindgen]
impl WorkbenchSession {
    pub fn presentation_sha256(&self) -> Option<String> {
        self.0.presentation_sha256()
    }

    pub fn matches_action_locations(&self, source: &str, inventory: &str) -> bool {
        self.0.matches_action_locations(source, inventory)
    }

    pub fn matches_diagram(&self, source: &str, report: &str) -> bool {
        self.0.matches_diagram(source, report)
    }

    pub fn matches_coverage(&self, source: &str, report: &str) -> bool {
        self.0.matches_coverage(source, report)
    }

    pub fn matches_inspection(
        &self,
        source: &str,
        scenario: &str,
        property: &str,
        limit: u64,
        report: &str,
    ) -> bool {
        self.0
            .matches_inspection(source, scenario, property, limit, report)
    }

    pub fn matches_replay_evidence(&mut self, source: &str, trace: &str, report: &str) -> bool {
        self.0.matches_replay_evidence(source, trace, report)
    }

    /// Check v2 consistency before passing an engine result to a browser agent.
    pub fn matches_verified_evidence(
        &mut self,
        source: &str,
        report: &str,
        pin: Option<String>,
    ) -> bool {
        self.0
            .matches_verified_evidence(source, report, pin.as_deref())
    }
}

#[wasm_bindgen]
impl WorkbenchSession {
    pub fn matches_observations(&self, names: &str, assessment: &str, calls: Option<u32>) -> bool {
        self.0.matches_observations(names, assessment, calls)
    }
}
