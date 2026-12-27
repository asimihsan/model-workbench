//! Continuation requests use the current check's original source-bound artifacts.
use super::{AppState, Arc, Value, json};

#[derive(Clone, Debug, Default)]
pub struct ContinuationState {
    pub choices: Option<Arc<Value>>,
    pub checked: Option<Arc<Value>>,
    pub replay: Option<Arc<Value>>,
}

impl AppState {
    pub fn continuation_report(&self) -> Option<&Value> {
        if self.stale() {
            return None;
        }
        let response = self.response.as_ref()?;
        let report = &response["report"];
        (response["ok"] == true
            && report["kind"] == "check"
            && report["outcome"] == "violation"
            && report["lasso"].is_object()
            && report["trace"].is_string()
            && report["instance_artifact"].is_string())
        .then_some(report)
    }

    pub fn continuation_request(&self, command: Value) -> Result<Value, String> {
        let report = self
            .continuation_report()
            .ok_or("Run a temporal check that returns a failure trace first.")?;
        let through = u32::try_from(self.selected_step)
            .map_err(|_| "The selected state is outside the portable trace range.")?;
        if report["witness"]["steps"]
            .as_array()
            .is_none_or(|steps| self.selected_step > steps.len())
        {
            return Err("The selected state is outside the original trace.".into());
        }
        Ok(json!({
            "operation": "continuation",
            "source": self.inputs.source,
            "scenario": report["selection"]["scenario"],
            "property": report["selection"]["property"],
            "trace": report["trace"],
            "instance": report["instance_artifact"],
            "through": through,
            "command": command,
            "work_limit": self.inputs.work_limit,
        }))
    }

    pub fn continuation_replay_request(&self, failure: bool) -> Result<Value, String> {
        let report = self
            .continuation_report()
            .ok_or("No current temporal trace to replay.")?;
        let trace = if failure {
            self.continuation
                .checked
                .as_ref()
                .and_then(|response| response["report"]["failure_trace"].as_str())
        } else {
            report["trace"].as_str()
        }
        .ok_or("No current continuation failure trace to replay.")?;
        let mut inputs = self.inputs.clone();
        inputs.trace = None;
        inputs.request("replay", Some(trace))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuation_requests_keep_the_original_artifacts_and_selected_prefix() {
        let response = json!({"ok": true, "report": {
            "kind": "check", "outcome": "violation",
            "selection": {"scenario": "Fair", "property": "Delivered"},
            "trace": "original", "instance_artifact": "fixed",
            "lasso": {"trigger": 1}, "witness": {"steps": [{"action": "accept"}]},
        }});
        let mut app = AppState {
            response: Some(response.into()),
            response_revision: Some(0),
            selected_step: 1,
            ..Default::default()
        };
        let command = json!({"kind": "choices", "limit": 4});
        let request = app.continuation_request(command.clone()).unwrap();
        assert_eq!(request["through"], 1);
        assert_eq!(request["trace"], "original");
        assert_eq!(request["instance"], "fixed");
        assert_eq!(request["scenario"], "Fair");

        app.continuation.checked = Some(json!({"report": {"failure_trace": "branch"}}).into());
        assert_eq!(
            app.continuation_replay_request(false).unwrap()["trace"],
            "original"
        );
        assert_eq!(
            app.continuation_replay_request(true).unwrap()["trace"],
            "branch"
        );
        app.selected_step = 2;
        assert!(app.continuation_request(command.clone()).is_err());
        app.invalidate();
        assert!(app.continuation_request(command).is_err());
        assert!(app.continuation_replay_request(true).is_err());
    }
}
