use super::AppState;

impl AppState {
    pub fn shows_failure_exercise(&self) -> bool {
        let (Some(response), Some(description)) = (&self.response, &self.description) else {
            return false;
        };
        let report = &response["report"];
        let selection = &report["selection"];
        !self.stale()
            && response["ok"] == true
            && report["kind"] == "check"
            && report["outcome"] == "holds"
            && selection["model"] == description.model
            && selection["scenario"] == self.inputs.scenario
            && selection["property"] == self.inputs.property
            && description.queries.iter().any(|query| {
                query.kind == "temporal"
                    && query.scenario == self.inputs.scenario
                    && query.property == self.inputs.property
            })
    }
}

#[cfg(test)]
mod tests {
    use super::AppState;
    use crate::state::{Description, Query};
    use serde_json::json;

    #[test]
    fn failure_exercise_requires_current_matching_passing_progress_evidence() {
        let mut state = AppState::default();
        state.accept_description(Description {
            model: "Lock".into(),
            queries: vec![
                Query {
                    scenario: "Weak".into(),
                    property: "Progress".into(),
                    kind: "temporal".into(),
                },
                Query {
                    scenario: "Weak".into(),
                    property: "Safe".into(),
                    kind: "invariant".into(),
                },
            ],
        });
        state.inputs.property = "Progress".into();
        state.response_revision = Some(state.revision);
        let passing = json!({"ok": true, "report": {
            "kind": "check",
            "outcome": "holds",
            "selection": {"model":"Lock","scenario":"Weak","property":"Progress","scope":{}}
        }});
        state.response = Some(passing.clone().into());
        assert!(state.shows_failure_exercise());

        for (pointer, replacement) in [
            ("/ok", json!(false)),
            ("/report/kind", json!("replay")),
            ("/report/outcome", json!("cutoff")),
            ("/report/outcome", json!("violation")),
            ("/report/selection/model", json!("OtherModel")),
            ("/report/selection/scenario", json!("Strong")),
            ("/report/selection/property", json!("Safe")),
        ] {
            let mut response = passing.clone();
            *response.pointer_mut(pointer).unwrap() = replacement;
            state.response = Some(response.into());
            assert!(!state.shows_failure_exercise(), "{pointer}");
        }

        state.response = Some(passing.clone().into());
        state.invalidate();
        assert!(!state.shows_failure_exercise());

        let mut invariant = passing;
        invariant["report"]["selection"]["property"] = json!("Safe");
        state.inputs.property = "Safe".into();
        state.response = Some(invariant.into());
        state.response_revision = Some(state.revision);
        assert!(!state.shows_failure_exercise());
    }
}
