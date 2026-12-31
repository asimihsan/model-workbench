//! Portable UI protocol and input state; this module never evaluates a model.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use model_workbench_protocol::check::v2::SolverMode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

mod continuation;
mod contrast;
#[cfg(target_arch = "wasm32")]
pub(crate) use contrast::grounded_call;
pub(crate) mod loop_positions;
mod progress;
pub(crate) mod ranking;
mod search_policy;
mod witness;
use continuation::ContinuationState;

pub const SOURCE_LIMIT: usize = include!("../../../source-limit.bytes");
pub const ARTIFACT_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub struct Catalog {
    pub version: u32,
    pub examples: Vec<Example>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Example {
    pub id: String,
    pub title: String,
    pub source: String,
    pub scenario: String,
    pub property: String,
    pub description: String,
    #[serde(default)]
    pub guide: Option<crate::guide::Guide>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Query {
    pub expectation: Option<model_workbench_protocol::check::v2::Expectation>,
    pub scenario: String,
    pub property: String,
    pub kind: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Description {
    #[serde(default)]
    pub variables: Vec<String>,
    #[serde(skip)]
    pub fairness_groups: Vec<Option<usize>>,
    pub model: String,
    pub queries: Vec<Query>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub text: Arc<String>,
    pub source_at_load: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inputs {
    pub source: String,
    pub scenario: String,
    pub property: String,
    pub contrast_mode: String,
    pub observables: Vec<String>,
    pub alternative: String,
    pub work_limit: String,
    pub solver: Option<SolverMode>,
    pub generation: String,
    pub execution: String,
    pub canonical_keys: String,
    pub pin: Option<Artifact>,
    pub trace: Option<Artifact>,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            source: String::new(),
            scenario: String::new(),
            property: String::new(),
            contrast_mode: "behavior".into(),
            observables: Vec::new(),
            alternative: String::new(),
            work_limit: "5000000".into(),
            solver: Some(SolverMode::Auto),
            generation: "auto".into(),
            execution: "auto".into(),
            canonical_keys: String::new(),
            pin: None,
            trace: None,
        }
    }
}

impl Inputs {
    pub fn pin_compatible(&self) -> bool {
        self.pin
            .as_ref()
            .is_none_or(|pin| pin.source_at_load == self.source)
    }

    pub fn request(&self, operation: &str, report_trace: Option<&str>) -> Result<Value, String> {
        if self.source.len() > SOURCE_LIMIT {
            return Err(format!(
                "Model source exceeds the {SOURCE_LIMIT}-byte limit."
            ));
        }
        if operation == "describe" {
            return Ok(
                json!({"operation":"describe", "source":self.source,"include_reduction_choices":true,"include_variables":true,"include_fairness_groups":true,"include_action_locations":true}),
            );
        }
        if self
            .work_limit
            .parse::<u64>()
            .ok()
            .map(|n| n.to_string())
            .as_deref()
            != Some(&self.work_limit)
        {
            return Err("Work limit must be a canonical unsigned 64-bit decimal integer.".into());
        }
        if operation == "replay" {
            let trace = self
                .trace
                .as_ref()
                .map(|a| a.text.as_str())
                .or(report_trace)
                .ok_or("Open a trace or run a check that returns a witness first.")?;
            if self
                .trace
                .as_ref()
                .is_some_and(|a| a.source_at_load != self.source)
            {
                return Err("The loaded trace belongs to an earlier editor source. Reopen it to validate against this source.".into());
            }
            return Ok(
                json!({"operation":"replay", "explain_fairness":true, "source":self.source, "trace":trace, "work_limit":self.work_limit}),
            );
        }
        if self.scenario.is_empty() || self.property.is_empty() {
            return Err("Choose a declared scenario and property first.".into());
        }
        if matches!(operation, "inspect_reduction" | "check_reduced_safety") {
            if operation == "check_reduced_safety"
                && (self.execution != "auto"
                    || self.generation != "auto"
                    || !self.canonical_keys.trim().is_empty()
                    || self.solver != Some(SolverMode::Auto))
            {
                return Err("For reduced checking, clear canonical keys and reset solver, execution and generation to Automatic.".into());
            }
            if self.pin.is_some() {
                return Err(
                    "Clear the configuration pin before planning a scenario reduction.".into(),
                );
            }
            return Ok(
                json!({"operation":operation,"source":self.source,"request":{
                    "scenario":self.scenario,"property":self.property,"work_limit":self.work_limit,"classes":[]
                }}),
            );
        }
        if operation == "inspect_property" {
            return Ok(
                json!({"operation":operation,"source":self.source,"scenario":self.scenario,
                "property":self.property,"work_limit":self.work_limit}),
            );
        }
        if !self.pin_compatible() {
            return Err("The pinned configuration belongs to an earlier editor source. Clear it or reopen a compatible artifact.".into());
        }
        if matches!(operation, "inspect_fairness" | "relax_fairness") {
            let mut request = json!({"operation":operation,"source":self.source,"scenario":self.scenario,
                "property":self.property,"work_limit":self.work_limit});
            if let Some(pin) = &self.pin {
                request["instance"] = json!(pin.text.as_str());
            }
            return Ok(request);
        }
        if matches!(operation, "invariant_coverage" | "pending_coverage") {
            if self.solver == Some(SolverMode::Owned) {
                return Err("Coverage requires exhaustive checking. Select Automatic or Require exhaustive.".into());
            }
            if self.pin.is_some()
                || !self.canonical_keys.trim().is_empty()
                || self.execution != "auto"
                || self.generation != "auto"
            {
                return Err("For labeled coverage, clear the pin and canonical keys and reset generation and execution to Automatic.".into());
            }
            return Ok(
                json!({"operation":operation,"source":self.source,"scenario":self.scenario,
                "property":self.property,"work_limit":self.work_limit}),
            );
        }
        if operation == "contrast" {
            if self.alternative.is_empty() || self.alternative == self.scenario {
                return Err("Choose a different scenario to compare.".into());
            }
            return Ok(json!({
                "operation": "contrast",
                "source": self.source,
                "mode": self.contrast_mode,
                "observables":self.observables,
                "baseline": self.scenario,
                "alternative": self.alternative,
                "property": self.property,
                "work_limit": self.work_limit,
                "instance": self.pin.as_ref().map(|pin| pin.text.as_str()),
            }));
        }
        let mut options = json!({"work_limit": self.work_limit, "generation": self.generation, "execution":self.execution});
        if !self.canonical_keys.trim().is_empty() {
            let keys: Vec<_> = self.canonical_keys.split(',').map(str::trim).collect();
            if keys.contains(&"") {
                return Err("Canonical keys must be comma-separated nonempty names.".into());
            }
            options["symmetry"] = json!({"keys":keys});
        }
        let mut request = json!({"operation":"check", "source":self.source, "scenario":self.scenario, "property":self.property, "options":options});
        if let Some(solver) = self.solver {
            request["operation"] = json!("check_verified");
            request["solver"] = json!(solver);
        }
        if let Some(pin) = &self.pin {
            if self.solver.is_none() {
                request["operation"] = json!("check_pinned");
            }
            request["instance"] = json!(pin.text.as_str());
        }
        Ok(request)
    }
}

#[cfg(target_arch = "wasm32")]
#[derive(Clone, Debug)]
pub(crate) struct GroupRow {
    pub changes: Vec<String>,
    pub query: Query,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct AppState {
    pub inputs: Inputs,
    pub revision: u64,
    pub catalog: Vec<Example>,
    pub example_id: String,
    pub description: Option<Description>,
    #[cfg(target_arch = "wasm32")]
    pub retry_choices: bool,
    #[cfg(target_arch = "wasm32")]
    pub coverage_report: Option<Arc<crate::quality_report::CoverageReport>>,
    #[cfg(target_arch = "wasm32")]
    pub coverage_status: String,
    #[cfg(target_arch = "wasm32")]
    pub reduction_choices: Arc<model_workbench_protocol::Scope>,
    #[cfg(target_arch = "wasm32")]
    pub proposals: model_workbench_protocol::Scope,
    #[cfg(target_arch = "wasm32")]
    pub reduction: Option<Arc<crate::inspection::Reduction>>,
    #[cfg(target_arch = "wasm32")]
    pub inspection: Option<Arc<Result<crate::inspection::Inspection, String>>>,
    #[cfg(target_arch = "wasm32")]
    pub axes: Vec<ranking::Axis>,
    #[cfg(target_arch = "wasm32")]
    pub comparison_lines: Option<Arc<Vec<crate::progress_comparison::Line>>>,
    #[cfg(target_arch = "wasm32")]
    pub relaxations: Option<Arc<crate::relaxation::Results>>,
    #[cfg(target_arch = "wasm32")]
    pub assumptions: Option<Arc<Result<Vec<String>, String>>>,
    #[cfg(target_arch = "wasm32")]
    pub pending_error: Option<String>,
    #[cfg(target_arch = "wasm32")]
    pub pending_coverage: Option<Arc<model_workbench_protocol::quality::live::PendingReport>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) group: Option<Arc<Vec<GroupRow>>>,
    #[cfg(target_arch = "wasm32")]
    pub live_coverage: Option<Arc<model_workbench_protocol::quality::live::Report>>,
    pub response: Option<Arc<Value>>,
    pub(crate) original: Option<witness::OriginalWitness>,
    // Editable source literals at check time, separate from the live draft.
    pub checked_settings: Arc<str>,
    pub(crate) pending_observables: Vec<String>,
    pub response_revision: Option<u64>,
    pub comparison_diagnostic: bool,
    pub status: String,
    pub busy: bool,
    pub selected_step: usize,
    pub contrast_detail: Option<Arc<Value>>,
    pub contrast_replay: Option<Arc<Value>>,
    pub continuation: ContinuationState,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            inputs: Inputs::default(),
            revision: 0,
            catalog: Vec::new(),
            example_id: String::new(),
            description: None,
            #[cfg(target_arch = "wasm32")]
            retry_choices: false,
            #[cfg(target_arch = "wasm32")]
            coverage_report: None,
            #[cfg(target_arch = "wasm32")]
            coverage_status: String::new(),
            #[cfg(target_arch = "wasm32")]
            reduction_choices: Arc::default(),
            #[cfg(target_arch = "wasm32")]
            proposals: Default::default(),
            #[cfg(target_arch = "wasm32")]
            reduction: None,
            #[cfg(target_arch = "wasm32")]
            inspection: None,
            #[cfg(target_arch = "wasm32")]
            axes: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            comparison_lines: None,
            #[cfg(target_arch = "wasm32")]
            relaxations: None,
            #[cfg(target_arch = "wasm32")]
            assumptions: None,
            #[cfg(target_arch = "wasm32")]
            pending_error: None,
            #[cfg(target_arch = "wasm32")]
            pending_coverage: None,
            #[cfg(target_arch = "wasm32")]
            group: None,
            #[cfg(target_arch = "wasm32")]
            live_coverage: None,
            response: None,
            original: None,
            checked_settings: Arc::default(),
            pending_observables: Vec::new(),
            response_revision: None,
            comparison_diagnostic: false,
            status: "Loading examples…".into(),
            busy: false,
            selected_step: 0,
            contrast_detail: None,
            contrast_replay: None,
            continuation: ContinuationState::default(),
        }
    }
}

impl AppState {
    pub fn invalidate(&mut self) {
        self.original = None;
        #[cfg(target_arch = "wasm32")]
        {
            self.retry_choices = false;
            self.live_coverage = None;
            self.group = None;
            self.pending_coverage = None;
            self.pending_error = None;
            self.inspection = None;
            self.reduction = None;
            self.proposals.clear();
            self.axes.clear();
            self.comparison_lines = None;
            self.relaxations = None;
            self.assumptions = None;
        }
        self.revision = self
            .revision
            .checked_add(1)
            .expect("UI input revision exhausted");
        self.busy = false;
        self.continuation = ContinuationState::default();
        self.status = "Inputs changed. Run again to check this selection.".into();
    }

    pub fn stale(&self) -> bool {
        self.response.is_some() && self.response_revision != Some(self.revision)
    }

    pub fn scenarios(&self) -> Vec<String> {
        let mut names = Vec::new();
        if let Some(description) = &self.description {
            for query in &description.queries {
                if !names.contains(&query.scenario) {
                    names.push(query.scenario.clone());
                }
            }
        }
        names
    }

    pub fn properties(&self) -> Vec<Query> {
        self.description
            .as_ref()
            .map(|d| {
                d.queries
                    .iter()
                    .filter(|q| q.scenario == self.inputs.scenario)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn select_scenario(&mut self, scenario: String) {
        self.inputs.scenario = scenario;
        let choices = self.properties();
        if !choices.iter().any(|q| q.property == self.inputs.property) {
            self.inputs.property = choices
                .first()
                .map(|q| q.property.clone())
                .unwrap_or_default();
        }
    }

    pub fn accept_description(&mut self, description: Description) {
        self.description = Some(description);
        if !self.scenarios().contains(&self.inputs.scenario) {
            self.inputs.scenario = self.scenarios().first().cloned().unwrap_or_default();
        }
        self.select_scenario(self.inputs.scenario.clone());
    }

    pub fn trace_available(&self) -> bool {
        self.has_evidence("trace")
            || self
                .inputs
                .trace
                .as_ref()
                .is_some_and(|trace| trace.source_at_load == self.inputs.source)
    }

    pub fn has_evidence(&self, field: &str) -> bool {
        self.evidence_text(field).is_some()
    }

    pub fn evidence(&self, field: &str) -> Option<String> {
        self.evidence_text(field).map(str::to_owned)
    }

    fn evidence_text(&self, field: &str) -> Option<&str> {
        let response = self.response.as_ref()?;
        if self.stale() || response["ok"] != true {
            return None;
        }
        response.get("report")?.get(field)?.as_str()
    }
}

#[derive(Serialize)]
pub struct WorkerRequest {
    pub id: String,
    pub revision: String,
    pub request: String,
}

#[derive(Deserialize)]
pub struct WorkerResponse {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Option<String>,
    pub revision: Option<String>,
    pub response: Option<String>,
    pub presentation_sha256: Option<String>,
    pub message: Option<String>,
}

pub fn format_value(value: &Value) -> String {
    let body = &value["value"];
    let items = |open: &str, close: &str| {
        format!(
            "{open}{}{close}",
            body.as_array()
                .map(|a| a.iter().map(format_value).collect::<Vec<_>>().join(", "))
                .unwrap_or_default()
        )
    };
    match value["kind"].as_str().unwrap_or_default() {
        "atom" => body["name"].as_str().unwrap_or("?").into(),
        "bool" | "nat" => body.to_string(),
        "set" => items("{", "}"),
        "seq" => items("[", "]"),
        "record" => items("(", ")"),
        "map" => format!(
            "{{{}}}",
            body.as_array()
                .map(|entries| entries
                    .iter()
                    .map(|e| format!("{}: {}", format_value(&e[0]), format_value(&e[1])))
                    .collect::<Vec<_>>()
                    .join(", "))
                .unwrap_or_default()
        ),
        _ => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> AppState {
        let mut state = AppState::default();
        state.accept_description(Description {
            variables: Vec::new(),
            fairness_groups: vec![],
            model: "Lock".into(),
            queries: vec![
                Query {
                    expectation: None,
                    scenario: "Weak".into(),
                    property: "BothWaiting".into(),
                    kind: "reachable".into(),
                },
                Query {
                    expectation: None,
                    scenario: "Weak".into(),
                    property: "Safe".into(),
                    kind: "invariant".into(),
                },
                Query {
                    expectation: None,
                    scenario: "Strong".into(),
                    property: "Safe".into(),
                    kind: "invariant".into(),
                },
            ],
        });
        state
    }

    #[test]
    fn scenario_choices_preserve_only_declared_associations() {
        let mut state = ready();
        assert_eq!(state.inputs.property, "BothWaiting");
        state.select_scenario("Strong".into());
        assert_eq!(state.inputs.property, "Safe");
        assert_eq!(state.properties().len(), 1);
    }

    #[test]
    fn snapshot_changes_cover_every_run_input_and_evidence_becomes_stale() {
        let mut state = ready();
        state.response = Some(json!({"ok":true,"report":{"trace":"evidence"}}).into());
        state.response_revision = Some(0);
        assert!(!state.stale());
        assert_eq!(state.evidence("trace").as_deref(), Some("evidence"));
        state.inputs.work_limit = "18446744073709551615".into();
        state.invalidate();
        assert!(state.stale());
        assert!(state.evidence("trace").is_none());
        let snapshot = state.inputs.clone();
        for change in 0..9 {
            let mut next = snapshot.clone();
            match change {
                0 => next.source.push('x'),
                1 => next.scenario.push('x'),
                2 => next.property.push('x'),
                3 => next.work_limit = "0".into(),
                4 => next.generation = "generic".into(),
                5 => next.execution = "enumerate".into(),
                6 => next.canonical_keys = "name".into(),
                7 => {
                    next.pin = Some(Artifact {
                        text: Arc::new("{}".into()),
                        source_at_load: next.source.clone(),
                    })
                }
                _ => {
                    next.trace = Some(Artifact {
                        text: Arc::new("{}".into()),
                        source_at_load: next.source.clone(),
                    })
                }
            }
            assert_ne!(next, snapshot);
        }
    }

    #[test]
    fn unsuccessful_responses_cannot_expose_evidence() {
        let mut state = ready();
        state.response_revision = Some(0);
        let report = json!({"trace":"trace","instance_artifact":"configuration"});
        for response in [
            json!({"report":report}),
            json!({"ok":false,"report":report}),
        ] {
            state.response = Some(response.into());
            assert!(!state.stale());
            for field in ["trace", "instance_artifact"] {
                assert!(!state.has_evidence(field));
                assert!(state.evidence(field).is_none());
            }
        }
    }

    #[test]
    fn fairness_inspection_preserves_pin_bytes_and_rejects_stale_source() {
        let mut inputs = Inputs {
            scenario: "S".into(),
            property: "P".into(),
            ..Inputs::default()
        };
        let inspect = |inputs: &Inputs| inputs.request("inspect_fairness", None);
        assert!(inspect(&inputs).unwrap().get("instance").is_none());
        let text = " { }\r\n";
        inputs.pin = Some(Artifact {
            text: Arc::new(text.into()),
            source_at_load: inputs.source.clone(),
        });
        assert_eq!(inspect(&inputs).unwrap()["instance"], text);
        inputs.source = "edited".into();
        assert!(inspect(&inputs).is_err());
    }

    #[test]
    fn automatic_checks_preserve_options_and_pins_without_changing_replay() {
        let mut inputs = Inputs {
            scenario: "S".into(),
            property: "P".into(),
            ..Inputs::default()
        };
        let request = inputs.request("check", None).unwrap();
        assert_eq!(request["operation"], "check_verified");
        assert_eq!(request["solver"], "auto");
        assert_eq!(
            inputs.request("describe", None).unwrap()["operation"],
            "describe"
        );
        inputs.pin = Some(Artifact {
            text: Arc::new("{}".into()),
            source_at_load: inputs.source.clone(),
        });
        inputs.generation = "generic".into();
        let pinned = inputs.request("check", None).unwrap();
        assert_eq!(pinned["solver"], "auto");
        assert_eq!(pinned["instance"], "{}");
        assert_eq!(pinned["options"]["generation"], "generic");
        let replay = inputs.request("replay", Some("trace")).unwrap();
        assert_eq!(replay["operation"], "replay");
        assert!(replay.get("solver").is_none());
        inputs.solver = None;
        assert_eq!(
            inputs.request("check", None).unwrap()["operation"],
            "check_pinned"
        );
    }

    #[test]
    fn exact_limits_and_incompatible_pins_are_not_silently_changed() {
        let mut inputs = Inputs {
            source: "model".into(),
            scenario: "S".into(),
            property: "P".into(),
            work_limit: u64::MAX.to_string(),
            ..Default::default()
        };
        assert_eq!(
            inputs.request("check", None).unwrap()["options"]["work_limit"],
            u64::MAX.to_string()
        );
        inputs.pin = Some(Artifact {
            text: Arc::new("{}".into()),
            source_at_load: "earlier".into(),
        });
        assert!(inputs.request("check", None).is_err());
        assert!(inputs.pin.is_some());
        inputs.pin = None;
        inputs.work_limit = "01".into();
        assert!(inputs.request("check", None).is_err());
        inputs.source = "é".repeat(SOURCE_LIMIT / 2 + 1);
        assert!(inputs.request("describe", None).is_err());
    }
}
