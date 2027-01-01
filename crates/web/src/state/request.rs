//! Build portable engine requests from the current editor inputs.

use model_workbench_protocol::{
    WorkUnits,
    check::v2::{CanonicalRows, SolverMode},
    wire::{
        check::{
            CheckOptions, CheckRequest, OrdinaryCheckArguments, PinnedCheckArguments,
            VerifiedCheckArguments,
        },
        describe::{DescribeArguments, DescribeRequest},
    },
};
use serde_json::{Value, json};

use super::{Inputs, SOURCE_LIMIT};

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
            return Ok(json!(DescribeRequest::Describe(DescribeArguments {
                source: self.source.as_str().into(),
                include_reduction_choices: true,
                include_variables: true,
                include_fairness_groups: true,
                include_action_locations: true,
                ..Default::default()
            })));
        }
        let work_limit = self
            .work_limit
            .parse::<u64>()
            .ok()
            .filter(|limit| limit.to_string() == self.work_limit)
            .ok_or("Work limit must be a canonical unsigned 64-bit decimal integer.")?;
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
        self.check_request(WorkUnits(work_limit))
    }

    fn check_request(&self, work_limit: WorkUnits) -> Result<Value, String> {
        let symmetry = if self.canonical_keys.trim().is_empty() {
            None
        } else {
            let keys: Vec<_> = self.canonical_keys.split(',').map(str::trim).collect();
            if keys.contains(&"") {
                return Err("Canonical keys must be comma-separated nonempty names.".into());
            }
            Some(CanonicalRows {
                keys: keys.into_iter().map(str::to_owned).collect(),
            })
        };
        let options = CheckOptions {
            work_limit: Some(work_limit),
            generation: serde_json::from_value(json!(self.generation))
                .map_err(|_| "Select a valid generation mode.")?,
            execution: serde_json::from_value(json!(self.execution))
                .map_err(|_| "Select a valid execution mode.")?,
            symmetry,
        };
        let source = self.source.as_str().into();
        let scenario = self.scenario.as_str().into();
        let property = self.property.as_str().into();
        let instance = self.pin.as_ref().map(|pin| pin.text.as_str().into());
        let request = match (self.solver, instance) {
            (Some(solver), instance) => CheckRequest::CheckVerified(VerifiedCheckArguments {
                source,
                scenario,
                property,
                options,
                solver,
                instance,
            }),
            (None, Some(instance)) => CheckRequest::CheckPinned(PinnedCheckArguments {
                source,
                scenario,
                property,
                options,
                instance,
            }),
            (None, None) => CheckRequest::Check(OrdinaryCheckArguments {
                source,
                scenario,
                property,
                options,
                include_trace: false,
                include_instance: false,
            }),
        };
        Ok(json!(request))
    }
}
