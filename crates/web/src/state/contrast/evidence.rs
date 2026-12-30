//! Tie returned search and replay evidence to the comparison that requested it.
use super::{AppState, Value, json};
use crate::state::Inputs;

impl Inputs {
    pub(super) fn matches_comparison_pin(&self, report: &Value) -> bool {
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
}

fn matches_search(side: &Value, property: &Value, complete: bool) -> bool {
    if side["origin"] != "search" {
        return false;
    }
    let result = &side["result"];
    if result.is_null() {
        return !complete
            && side["replay"].is_null()
            && matches!(
                side["search_status"].as_str(),
                Some("unstarted" | "error" | "cutoff")
            );
    }
    if result["selection"]["scenario"] != side["scenario"]
        || result["selection"]["property"] != *property
    {
        return false;
    }
    match (
        side["search_status"].as_str(),
        result["outcome"].as_str(),
        side.get("replay"),
    ) {
        (Some("complete"), Some("holds"), Some(Value::Null)) => true,
        (Some("complete"), Some("violation"), Some(Value::Null))
        | (Some("cutoff"), Some("cutoff"), Some(Value::Null)) => !complete,
        (Some("complete"), Some("violation"), Some(replay)) => replay["status"] == "verified",
        _ => false,
    }
}

impl AppState {
    pub fn matches_comparison(&self, report: &Value, detail: bool) -> bool {
        let complete = match report["status"].as_str() {
            Some("complete") => true,
            Some("cutoff" | "error") => false,
            _ => return false,
        };
        let alternative = &report["alternative"];
        if !matches_search(alternative, &report["property"], complete)
            || (complete
                && report["assessment"]["disposition"] == "survives"
                && alternative["result"]["outcome"] == "holds")
        {
            return false;
        }
        let baseline = &report["baseline"];
        if !detail {
            return matches_search(baseline, &report["property"], complete);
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
}
