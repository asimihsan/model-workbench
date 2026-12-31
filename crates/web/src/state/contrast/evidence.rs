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

// The UI only requests generated traces or the exact same trace for details.
// A blocked call can follow a violation already observed on the common prefix.
fn matches_blocked_call(report: &Value) -> bool {
    let assessment = &report["assessment"];
    let path = &assessment["path"];
    let blocked = &path["blocked_step"];
    if path["status"] != "blocked" {
        return blocked.is_null() && assessment["disposition"] != "blocked";
    }
    let replay = &report["baseline"]["replay"];
    let Some(index) = path["completed_steps"].as_u64() else {
        return false;
    };
    let property = &assessment["property"];
    let lasso = &replay["lasso"];
    if lasso.is_null() {
        if property.get("first_false_state").is_none() || property.get("trigger").is_some() {
            return false;
        }
    } else if property.get("first_false_state").is_some()
        || !lasso["trigger"].is_u64()
        || property["trigger"] != lasso["trigger"]
        || property["grounding"] != lasso["grounding"]
    {
        return false;
    }
    let failed = &property["first_false_state"];
    let expected = if failed.is_null() {
        "blocked"
    } else if failed.as_u64().is_some_and(|state| state <= index) {
        "survives"
    } else {
        return false;
    };
    if report["mode"] != "behavior"
        || assessment["status"] != "complete"
        || assessment["disposition"] != expected
        || replay["status"] != "verified"
        || !replay["calls"].as_u64().is_some_and(|calls| index < calls)
        || blocked["source_state"] != index
        || blocked["call"] != index + 1
        || !blocked["action"].is_string()
        || !blocked["arguments"].is_array()
    {
        return false;
    }
    if replay["trace_omitted"] == true {
        return replay.get("trace") == Some(&Value::Null);
    }
    let Some(trace) = replay["trace"].as_str() else {
        return false;
    };
    let Ok(model_workbench_protocol::strict_json::Strict(envelope)) = serde_json::from_str(trace)
    else {
        return false;
    };
    let payload = &envelope["payload"];
    let Some(steps) = payload["witness"]["steps"].as_array() else {
        return false;
    };
    replay["trace_omitted"] == false
        && payload["source_sha256"] == report["source_sha256"]
        && payload["scenario"] == report["baseline"]["scenario"]
        && payload["property"] == report["property"]
        && payload["lasso"] == replay["lasso"]
        && replay["calls"] == steps.len()
        && steps[index as usize]["action"] == blocked["action"]
        && steps[index as usize]["arguments"] == blocked["arguments"]
}

impl AppState {
    pub fn matches_comparison(&self, report: &Value, detail: bool) -> bool {
        let complete = match report["status"].as_str() {
            Some("complete") => true,
            Some("cutoff" | "error") => false,
            _ => return false,
        };
        let alternative = &report["alternative"];
        if !matches_blocked_call(report)
            || !matches_search(alternative, &report["property"], complete)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_blocked_position_preserves_prior_failures_and_trace_omission() {
        for index in 0..4 {
            let steps = (0..4)
                .map(|i| json!({"action":"send","arguments":[{"name":"id","value":i}]}))
                .collect::<Vec<_>>();
            let trace = json!({"payload":{"source_sha256":"hash","scenario":"free","property":"P","witness":{"steps":steps}}}).to_string();
            let mut report = json!({"mode":"behavior","property":"P","source_sha256":"hash",
            "baseline":{"scenario":"free","replay":{"status":"verified","calls":4,"trace_omitted":false,"trace":trace}},
            "assessment":{"status":"complete","disposition":"blocked",
                "property":{"first_false_state":null},
                "path":{"status":"blocked","completed_steps":index,"blocked_step":{
                    "call":index+1,"source_state":index,"action":"send","arguments":steps[index]["arguments"]
                }}}});
            assert!(matches_blocked_call(&report));
            for key in ["scenario", "property", "source_sha256", "lasso"] {
                let mut altered = report.clone();
                let mut raw: Value = serde_json::from_str(&trace).unwrap();
                raw["payload"][key] = json!("other");
                altered["baseline"]["replay"]["trace"] = json!(raw.to_string());
                assert!(!matches_blocked_call(&altered));
            }
            for (other, step) in steps.iter().enumerate() {
                report["assessment"]["path"]["blocked_step"]["arguments"] =
                    step["arguments"].clone();
                assert_eq!(matches_blocked_call(&report), index == other);
            }
            report["assessment"]["path"]["blocked_step"]["arguments"] =
                steps[index]["arguments"].clone();
            report["assessment"]["property"]["first_false_state"] = json!(index);
            assert!(!matches_blocked_call(&report));
            report["assessment"]["disposition"] = json!("survives");
            assert!(matches_blocked_call(&report));
            report["baseline"]["replay"]["trace"] = Value::Null;
            assert!(!matches_blocked_call(&report));
            report["baseline"]["replay"]["trace_omitted"] = json!(true);
            assert!(matches_blocked_call(&report));
        }
    }
}
