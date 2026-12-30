use super::{AppState, Value, json};

impl AppState {
    pub fn contrast_alternatives(&self) -> Vec<String> {
        self.comparison_choices().unwrap_or_default()
    }

    pub fn comparison_choices(&self) -> Result<Vec<String>, &'static str> {
        self.choices_for_mode(&self.inputs.contrast_mode)
    }

    pub fn choices_for_mode(&self, mode: &str) -> Result<Vec<String>, &'static str> {
        let choose = "Select a scenario and property from the current model.";
        let description = self.description.as_ref().ok_or(choose)?;
        let baseline = description
            .queries
            .iter()
            .find(|query| {
                query.scenario == self.inputs.scenario && query.property == self.inputs.property
            })
            .ok_or(choose)?;
        if !matches!(baseline.kind.as_str(), "temporal" | "invariant") {
            return Err("Choose a state invariant or temporal property declared in two scenarios.");
        }
        let choices: Vec<_> = description
            .queries
            .iter()
            .filter(|query| {
                query.scenario != baseline.scenario
                    && query.kind == baseline.kind
                    && query.property == baseline.property
            })
            .map(|query| query.scenario.clone())
            .collect();
        if choices.is_empty() {
            return Err(
                "Only this scenario declares the selected check. Declare the same check in a second scenario to compare them.",
            );
        }
        if mode == "fairness" && baseline.kind != "temporal" {
            return Err(
                "Fairness needs a temporal property. Switch to Behavior to compare this invariant.",
            );
        }
        Ok(choices)
    }

    pub fn contrast_detail_request(&self, index: u32) -> Result<Value, String> {
        if self.stale() {
            return Err("Run the comparison again after changing inputs.".into());
        }
        let report = self
            .response
            .as_ref()
            .map(|response| &response["report"])
            .filter(|report| report["kind"] == "contrast")
            .ok_or("Run a scenario comparison first.")?;
        let replay = &report["baseline"]["replay"];
        let trace = replay["trace"]
            .as_str()
            .ok_or("The baseline trace is unavailable for stepping.")?;
        if replay["calls"]
            .as_u64()
            .is_none_or(|calls| u64::from(index) > calls)
        {
            return Err("The selected state is outside the baseline trace.".into());
        }
        let mut request = self.inputs.request("contrast", None)?;
        request["baseline_trace"] = json!(trace);
        request["state"] = json!(index);
        Ok(request)
    }

    pub fn contrast_trace(&self, side: &str) -> Option<&str> {
        if self.stale() || !matches!(side, "baseline" | "alternative") {
            return None;
        }
        let report = &self.response.as_ref()?["report"];
        if report["kind"] != "contrast" {
            return None;
        }
        report[side]["replay"]["trace"].as_str()
    }

    pub fn contrast_replay_request(&self, side: &str) -> Result<Value, String> {
        let trace = self
            .contrast_trace(side)
            .ok_or("No current trace for this scenario.")?;
        let mut inputs = self.inputs.clone();
        inputs.trace = None;
        inputs.request("replay", Some(trace))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_and_replay_use_only_current_original_artifacts() {
        let mut app = AppState::default();
        app.inputs.source = "model Source {}".into();
        app.inputs.scenario = "Reference".into();
        app.inputs.alternative = "Changed".into();
        app.inputs.property = "Safe".into();
        app.response = Some(
            json!({"ok": true, "report": {
                "kind": "contrast",
                "baseline": {"replay": {"trace": "baseline original bytes", "calls": 2}},
                "alternative": {"replay": {"trace": "alternative original bytes", "calls": 1}},
            }})
            .into(),
        );
        app.response_revision = Some(app.revision);
        app.inputs.trace = Some(crate::state::Artifact {
            text: "unrelated loaded trace".to_owned().into(),
            source_at_load: app.inputs.source.clone(),
        });
        let detail = app.contrast_detail_request(2).unwrap();
        assert_eq!(detail["baseline_trace"], "baseline original bytes");
        assert_eq!(detail["state"], 2);
        assert!(app.contrast_detail_request(3).is_err());
        assert_eq!(
            app.contrast_replay_request("alternative").unwrap()["trace"],
            "alternative original bytes"
        );

        app.inputs.source.push('\n');
        app.invalidate();
        assert!(app.contrast_detail_request(0).is_err());
        assert!(app.contrast_replay_request("baseline").is_err());
    }
}
