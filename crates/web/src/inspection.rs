//! Present potential dependencies separately from evidence of execution.
use crate::{artifact_digest::sha256, state::Inputs};
use model_workbench_protocol::{
    property_influence::{Action, Influence, Report},
    property_observations::{Access, ExpressionRole, Observation, Origin},
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug)]
pub(crate) struct Inspection {
    pub lines: Vec<String>,
    pub complete: bool,
}

fn names(list: &[String]) -> String {
    if list.is_empty() {
        "none".into()
    } else {
        list.join(", ")
    }
}

pub(crate) fn read(response: &Value, inputs: &Inputs) -> Result<Inspection, String> {
    let invalid = "The dependency report does not match this request.";
    if response["ok"] != true {
        return Err(response["error"]["message"]
            .as_str()
            .unwrap_or(invalid)
            .into());
    }
    let report = Report::deserialize(&response["report"]).map_err(|_| invalid)?;
    let o = report.observations;
    let limit = inputs.work_limit.parse::<u64>().map_err(|_| invalid)?;
    if o.source_sha256 != sha256(inputs.source.as_bytes())
        || o.scenario != inputs.scenario
        || o.property != inputs.property
        || o.expression_work_limit.0 > limit
        || o.expression_work.0 > o.expression_work_limit.0
        || report.analysis_work_limit.0 > limit - o.expression_work.0
        || report.analysis_work.0 > report.analysis_work_limit.0
        || o.sections.is_empty()
    {
        return Err(invalid.into());
    }
    let mut lines = Vec::new();
    let mut complete = true;
    for section in o.sections {
        let role = match section.role {
            ExpressionRole::Property => "Property",
            ExpressionRole::Trigger => "Trigger",
            ExpressionRole::Response => "Response",
        };
        match section.observation {
            Observation::Known { reads } => {
                let fields: Vec<_> = reads
                    .iter()
                    .map(|r| {
                        let phase = match r.access {
                            Access::Constant => "constant",
                            Access::Current => "current",
                            Access::Next => "next",
                        };
                        let origin = if r.origin == Origin::Helper {
                            " via helper"
                        } else {
                            ""
                        };
                        format!("{} ({phase}{origin})", r.name)
                    })
                    .collect();
                lines.push(format!("{role} reads · {}", names(&fields)));
            }
            Observation::Unknown { message, .. } => {
                complete = false;
                lines.push(format!("{role} reads unknown · {message}"));
            }
        }
    }
    match report.influence {
        Influence::Unknown { message, .. } => {
            complete = false;
            lines.push(format!("Upstream dependencies unknown · {message}"));
        }
        Influence::Known {
            upstream_state,
            actions,
            ..
        } => {
            lines.push(format!("Upstream state · {}", names(&upstream_state)));
            let upstream: std::collections::BTreeSet<_> = upstream_state.into_iter().collect();
            for action in actions {
                match action {
                    Action::Update { name, writes, .. } => {
                        let targets: Vec<_> = writes
                            .into_iter()
                            .map(|w| w.target)
                            .filter(|t| upstream.contains(t))
                            .collect();
                        if !targets.is_empty() {
                            lines.push(format!("{name} write targets · {}", names(&targets)));
                        }
                    }
                    Action::Relation { name, .. } => lines.push(format!(
                        "{name} uses a transition relation. Its writes are not listed."
                    )),
                }
            }
        }
    }
    lines.push(format!(
        "Analysis work · {} of {limit}",
        o.expression_work.0 + report.analysis_work.0
    ));
    Ok(Inspection { lines, complete })
}
