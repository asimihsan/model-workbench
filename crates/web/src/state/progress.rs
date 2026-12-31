use super::AppState;

impl AppState {
    pub fn shows_failure_exercise(&self) -> bool {
        self.passing_query("temporal")
    }

    pub fn passing_query(&self, kind: &str) -> bool {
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
                query.kind == kind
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
            variables: Vec::new(),
            fairness_groups: vec![],
            model: "Lock".into(),
            queries: vec![
                Query {
                    expectation: None,
                    scenario: "Weak".into(),
                    property: "Progress".into(),
                    kind: "temporal".into(),
                },
                Query {
                    expectation: None,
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
        state.response = Some(invariant.clone().into());
        state.response_revision = Some(state.revision);
        assert!(!state.shows_failure_exercise());
        assert!(state.passing_query("invariant"));
        for field in ["model", "scenario", "property"] {
            let mut wrong = invariant.clone();
            wrong["report"]["selection"][field] = json!("Other");
            state.response = Some(wrong.into());
            assert!(!state.passing_query("invariant"));
        }
    }
}
