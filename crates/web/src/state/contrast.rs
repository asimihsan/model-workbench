use super::{AppState, Value, json};

#[cfg(any(test, target_arch = "wasm32"))]
impl super::Inputs {
    fn matches_comparison_pin(&self, report: &Value) -> bool {
        let Some(pin) = &self.pin else {
            return report.get("instance") == Some(&Value::Null);
        };
        let Some(payload) = crate::verified_report::configuration_payload(
            &pin.text,
            report["source_sha256"].as_str().unwrap_or_default(),
        ) else {
            return false;
        };
        let instance = json!(payload.instance);
        if self.contrast_mode != "fairness" || report["instance"] != instance {
            return false;
        }
        for side in [&report["baseline"], &report["alternative"]] {
            if side["assumptions"].is_null() {
                if report["status"] == "complete" {
                    return false;
                }
            } else if side["assumptions"]["instance"] != instance {
                return false;
            }
            if !side["result"].is_null() {
                let selection = &side["result"]["selection"];
                if selection["scope"] != instance["scope"] || selection["model"] != payload.model {
                    return false;
                }
            }
            if let Some(trace) = side["replay"]["trace"].as_str() {
                let Ok(model_workbench_protocol::strict_json::Strict(envelope)) =
                    serde_json::from_str(trace)
                else {
                    return false;
                };
                let body = if envelope.is_array() {
                    &envelope[2]
                } else {
                    &envelope["payload"]
                };
                let bindings = if body.is_array() {
                    &body[4]
                } else {
                    &body["bindings"]
                };
                if bindings != &instance["bindings"] {
                    return false;
                }
            }
        }
        true
    }

    pub fn accepts_observations(&self, report: &Value, step: Option<usize>) -> bool {
        use model_workbench_protocol::contrast::v1::Assessment;
        // An empty selection relaxes the observation requirement only.
        let matches_request = report["kind"] == "contrast"
            && report["mode"] == self.contrast_mode
            && report["source_sha256"] == crate::artifact_digest::sha256(self.source.as_bytes())
            && report["baseline"]["scenario"] == self.scenario
            && report["alternative"]["scenario"] == self.alternative
            && report["property"] == self.property
            && report["work_limit"] == self.work_limit
            && match step {
                Some(i) => report["selected_state"]["state"] == i,
                None => report["selected_state"].is_null(),
            };
        if !matches_request || !self.matches_comparison_pin(report) {
            return false;
        }
        if self.observables.is_empty() {
            return report.get("observables").is_none()
                && report["assessment"].get("observations").is_none();
        }
        match report["assessment"]["status"].as_str() {
            Some("not_applicable")
                if report["baseline"]["result"]["outcome"] == "holds"
                    && report["baseline"]["replay"].is_null() => {}
            Some("complete") if report["baseline"]["replay"]["status"] == "verified" => {}
            Some("unstarted" | "cutoff" | "error") if report["status"] != "complete" => {}
            _ => return false,
        }
        let calls = report["baseline"]["replay"]["calls"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok());
        self.contrast_mode == "behavior"
            && report["observables"] == json!(self.observables)
            && serde_json::from_value::<Assessment<'static>>(report["assessment"].clone())
                .is_ok_and(|assessment| assessment.matches_observations(&self.observables, calls))
    }
}

impl AppState {
    // Only the isolated literal replacement and its inverse leave every
    // declaration and type intact. Keep preferences out of Worker requests
    // until a fresh, source-bound declaration index confirms the names.
    pub fn remember_comparison(&mut self, binding_only: bool) {
        if !binding_only {
            self.pending_observables.clear();
        } else if !self.inputs.observables.is_empty() {
            self.pending_observables = std::mem::take(&mut self.inputs.observables);
        }
    }

    pub fn restore_comparison(&mut self, variables: &[String], indexed: bool) -> bool {
        let pending = std::mem::take(&mut self.pending_observables);
        if pending.is_empty() {
            return true;
        }
        if !indexed
            || self.inputs.contrast_mode != "behavior"
            || pending
                .iter()
                .any(|name| variables.iter().filter(|v| *v == name).count() != 1)
        {
            return false;
        }
        self.inputs.observables = pending;
        true
    }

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

    #[cfg(any(test, target_arch = "wasm32"))]
    pub fn matches_baseline(&self, report: &Value, detail: bool) -> bool {
        let baseline = &report["baseline"];
        if !detail {
            return baseline["origin"] == "search";
        }
        let Some(trace) = self.contrast_trace("baseline") else {
            return false;
        };
        baseline["origin"] == "supplied"
            && baseline["search_status"] == "not_applicable"
            && baseline.get("result") == Some(&Value::Null)
            && match baseline.get("replay") {
                Some(Value::Null) => matches!(report["status"].as_str(), Some("cutoff" | "error")),
                Some(replay) => replay["status"] == "verified" && replay["trace"] == trace,
                None => false,
            }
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
    fn binding_refresh_restores_only_unambiguous_choices_in_selection_order() {
        for (indexed, names, expected) in [
            (true, vec!["intent", "running"], true),
            (false, vec!["intent", "running"], false),
            (true, vec!["intent"], false),
            (true, vec!["intent", "running", "running"], false),
        ] {
            let mut app = AppState::default();
            let choices = vec![String::from("running"), String::from("intent")];
            app.inputs.observables = choices.clone();
            app.remember_comparison(true);
            // Immediate Undo can arrive before the first describe response.
            app.remember_comparison(true);
            assert!(app.inputs.observables.is_empty());
            let vars = names.into_iter().map(String::from).collect::<Vec<_>>();
            assert_eq!(app.restore_comparison(&vars, indexed), expected);
            assert_eq!(
                app.inputs.observables,
                if expected { choices.clone() } else { vec![] }
            );
            app.remember_comparison(true);
            app.remember_comparison(false);
            assert!(app.restore_comparison(&choices, true));
            assert!(app.inputs.observables.is_empty());
        }
    }

    #[test]
    fn unobserved_comparisons_still_require_the_requested_identity() {
        for mode in ["behavior", "fairness"] {
            let inputs = super::super::Inputs {
                source: "source".into(),
                scenario: "A".into(),
                alternative: "B".into(),
                property: "Safe".into(),
                contrast_mode: mode.into(),
                ..Default::default()
            };
            for step in [None, Some(0), Some(3)] {
                let report = json!({"kind":"contrast","instance":null,"source_sha256":crate::artifact_digest::sha256(b"source"),
                    "mode":mode,"baseline":{"scenario":"A"},"alternative":{"scenario":"B"},
                    "property":"Safe","work_limit":"5000000",
                    "assessment":{"status":"unstarted","disposition":null},
                    "selected_state":step.map(|state|json!({"state":state}))});
                assert!(inputs.accepts_observations(&report, step));
                assert!(
                    !inputs.accepts_observations(&json!({"kind":"check","outcome":"holds"}), step)
                );
                for key in [
                    "kind",
                    "source_sha256",
                    "mode",
                    "baseline",
                    "alternative",
                    "property",
                    "work_limit",
                ] {
                    let mut changed = report.clone();
                    changed[key] = Value::Null;
                    assert!(!inputs.accepts_observations(&changed, step), "{mode} {key}");
                }
                assert!(!inputs.accepts_observations(&report, Some(1)));
            }
        }
    }

    #[test]
    fn observation_requests_remain_bound_even_before_the_first_state() {
        let inputs = super::super::Inputs {
            source: "source".into(),
            scenario: "A".into(),
            alternative: "B".into(),
            property: "Safe".into(),
            observables: vec!["bad".into()],
            ..Default::default()
        };
        let report = json!({"kind":"contrast","instance":null,"source_sha256":crate::artifact_digest::sha256(b"source"),
            "mode":"behavior","baseline":{"scenario":"A"},"alternative":{"scenario":"B"},
            "property":"Safe","observables":["bad"],"work_limit":"5000000",
            "assessment":{"status":"unstarted","disposition":null},"selected_state":null});
        assert!(inputs.accepts_observations(&report, None));
        assert!(!inputs.accepts_observations(&report, Some(0)));
        let mut absent = report.clone();
        absent["assessment"] =
            json!({"status":"not_applicable","disposition":"no_baseline_violation"});
        absent["baseline"]["result"] = json!({"outcome":"holds"});
        assert!(inputs.accepts_observations(&absent, None));
        absent["baseline"]["result"]["outcome"] = json!("violation");
        assert!(!inputs.accepts_observations(&absent, None));
        for key in [
            "source_sha256",
            "mode",
            "baseline",
            "alternative",
            "property",
            "observables",
            "work_limit",
            "assessment",
        ] {
            let mut changed = report.clone();
            changed[key] = Value::Null;
            assert!(!inputs.accepts_observations(&changed, None), "{key}");
        }
    }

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
        let mut reply = json!({"status":"complete","baseline":{"origin":"supplied",
            "search_status":"not_applicable","result":null,
            "replay":{"status":"verified","trace":"baseline original bytes"}}});
        assert!(app.matches_baseline(&reply, true));
        assert!(!app.matches_baseline(&reply, false));
        reply["baseline"]["origin"] = json!("search");
        assert!(!app.matches_baseline(&reply, true));
        reply["baseline"]["origin"] = json!("supplied");
        reply["baseline"]["replay"]["trace"] = json!("alternative original bytes");
        assert!(!app.matches_baseline(&reply, true));
        reply["baseline"]["replay"] = Value::Null;
        assert!(!app.matches_baseline(&reply, true));
        reply["status"] = json!("cutoff");
        assert!(app.matches_baseline(&reply, true));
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

pub(crate) fn grounded_call(call: &Value) -> String {
    let name = call["action"].as_str().unwrap_or("?");
    let Some(arguments) = call["arguments"].as_array() else {
        return format!("{name} (arguments unavailable)");
    };
    if arguments.iter().any(|arg| arg["value"].is_null()) {
        return format!("{name} (arguments unavailable)");
    }
    let args = arguments
        .iter()
        .map(|arg| super::format_value(&arg["value"]))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{name}({args})")
}

#[cfg(test)]
mod call_tests {
    use super::grounded_call;
    use serde_json::json;

    #[test]
    fn absent_arguments_are_distinct_from_zero_parameters() {
        let mut call = json!({"action": "deliver"});
        let unavailable = "deliver (arguments unavailable)";
        assert_eq!(grounded_call(&call), unavailable);
        call["arguments"] = json!([]);
        assert_eq!(grounded_call(&call), "deliver()");
        for missing in [json!({"name": "id"}), json!({"name": "id", "value": null})] {
            call["arguments"] =
                json!([{"name": "first", "value": {"kind": "bool", "value": true}}, missing]);
            assert_eq!(grounded_call(&call), unavailable);
        }
    }
}
