//! Match reported exhaustive evidence to the controls used for this run.
//! Both wire formats describe actual coverage, not requested generation.
use super::{Inputs, Value};

impl Inputs {
    pub(crate) fn matches_canonical_keys(&self, report: &Value) -> bool {
        match report.get("canonical_keys") {
            None => self.canonical_keys.trim().is_empty(),
            Some(Value::Array(keys)) => {
                !self.canonical_keys.trim().is_empty()
                    && keys
                        .iter()
                        .map(Value::as_str)
                        .eq(self.canonical_keys.split(',').map(|s| Some(s.trim())))
            }
            _ => false,
        }
    }

    pub(crate) fn accepts_search_policy(&self, evidence: &Value, cutoff: bool) -> bool {
        let execution = &evidence["execution"];
        if execution["mode"] != self.execution
            || (self.execution == "enumerate"
                && (execution["direct_actions"] != 0
                    || execution["direct_initialization"] != false))
        {
            return false;
        }
        let planning_cutoff = cutoff
            && [
                "candidates_started",
                "admissible_instances",
                "states",
                "named_edges",
                "transition_work",
            ]
            .iter()
            .all(|key| evidence["stats"][*key] == "0");
        let canonical = !self.canonical_keys.trim().is_empty();
        if canonical && self.generation == "projected" {
            return false;
        }
        let engine = evidence[if self.solver.is_some() {
            "generation"
        } else {
            "engine"
        }]
        .as_str();
        match evidence["coverage"].as_str() {
            Some("projected") if self.generation == "projected" && !canonical => {}
            Some("representatives") if canonical => {}
            // Projection can be a no-op when all constants matter.
            Some("labeled") if !canonical => {}
            Some("labeled") if canonical => return planning_cutoff && engine == Some("generic"),
            _ => return false,
        }
        if self.pin.is_some() {
            return engine == Some("pinned");
        }
        match engine {
            Some("generic") => self.generation != "structured" || (!canonical && planning_cutoff),
            Some("structured") => self.generation != "generic",
            _ => false,
        }
    }
}
