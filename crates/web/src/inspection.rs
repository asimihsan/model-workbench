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
        "(no variables)".into()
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
    let limit = inputs.work_limit.parse::<u64>().map_err(|_| invalid)?;
    if !report.matches_request(
        &sha256(inputs.source.as_bytes()),
        &inputs.scenario,
        &inputs.property,
        limit,
    ) {
        return Err(invalid.into());
    }
    let o = report.observations;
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

pub(crate) fn assumptions(
    response: &Value,
    inputs: &Inputs,
    receipt: bool,
) -> Result<Vec<String>, String> {
    use model_workbench_protocol::{contrast::v1::Strength, fairness::v1::Inspection as Rules};
    let invalid = "The fairness assumptions do not match this request.";
    if response["ok"] == false && response.get("report").is_none() {
        return Err(if response["error"]["kind"] == "cutoff" {
            "Inspection incomplete. Increase the work limit or reduce the scope.".into()
        } else {
            response["error"]["message"]
                .as_str()
                .unwrap_or(invalid)
                .to_owned()
        });
    }
    if !receipt || response["ok"] != true || response.get("error").is_some() {
        return Err(invalid.into());
    }
    let Rules::Assumptions {
        source_sha256,
        scenario,
        property,
        work_limit,
        pin_sha256,
        assumptions,
    } = Rules::deserialize(&response["report"]).map_err(|_| invalid)?;
    if source_sha256 != sha256(inputs.source.as_bytes())
        || scenario != inputs.scenario
        || property != inputs.property
        || work_limit.0.to_string() != inputs.work_limit
        || assumptions.work.0 > work_limit.0
        || !assumptions.has_consistent_grounding()
        || pin_sha256 != inputs.pin.as_ref().map(|pin| sha256(pin.text.as_bytes()))
    {
        return Err(invalid.into());
    }
    if let Some(pin) = &inputs.pin {
        let payload = crate::verified_report::configuration_payload(&pin.text, &source_sha256)
            .ok_or(invalid)?;
        if payload.instance != *assumptions.instance {
            return Err(invalid.into());
        }
    }
    let mut lines = vec![format!(
        "{property} in {scenario} · {} directives · {} distinct obligations · {} work units",
        assumptions.groups.len(),
        assumptions.obligations.len(),
        assumptions.work.0
    )];
    if !assumptions.groups.is_empty() {
        lines.push("Weak fairness rules out ignoring a continuously enabled action forever. Strong fairness also covers actions enabled infinitely often.".into());
    }
    let mut remaining = 32;
    for group in &assumptions.groups {
        if remaining == 0 {
            lines.push("More directives omitted.".into());
            break;
        }
        let strength = match group.strength {
            Strength::Weak => "Weak",
            Strength::Strong => "Strong",
        };
        let origin = group.label.as_ref().map_or_else(
            || group.declaring_scenario.to_string(),
            |label| format!("{} · {label}", group.declaring_scenario),
        );
        if group.obligation_indices.is_empty() {
            lines.push(format!(
                "{strength} fairness · No obligations for this scope. Declared in {origin}."
            ));
            remaining -= 1;
        }
        for &index in group.obligation_indices.iter() {
            if remaining == 0 {
                lines.push("More groundings omitted.".into());
                return Ok(lines);
            }
            let call =
                crate::state::grounded_call(&serde_json::json!(assumptions.obligations[index]));
            lines.push(format!("{strength} · {call} · Declared in {origin}"));
            remaining -= 1;
        }
    }
    Ok(lines)
}

#[derive(Debug)]
pub(crate) struct Reduction {
    pub lines: Vec<String>,
    pub trace: Option<std::sync::Arc<String>>,
}

/// Keep planning and checking separate even when both replies are genuine.
pub(crate) fn reduction(
    execute: bool,
    groups: &model_workbench_protocol::Scope,
    response: &Value,
    inputs: &Inputs,
    intact: bool,
) -> Result<Reduction, String> {
    use model_workbench_protocol::reduction_plan::{Decision, Decline, Phase, Report};
    let invalid = if execute {
        "The reduced check does not match this request."
    } else {
        "The reduction plan does not match this request."
    };
    if inputs.pin.is_some() || response.as_object().is_none_or(|object| object.len() != 2) {
        return Err(invalid.into());
    }
    if response["ok"] == false && response["error"].is_object() {
        // Gateway diagnostics use numeric byte offsets. Plan diagnostics use
        // the portable decimal-string representation inside the report.
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct GatewayError {
            kind: model_workbench_protocol::check::v2::DiagnosticKind,
            message: String,
            span: Option<Range>,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Range {
            start: usize,
            end: usize,
        }
        let error = &response["error"];
        let diagnostic = GatewayError::deserialize(error).map_err(|_| invalid)?;
        if !error["span"].is_object() && error.get("span") != Some(&Value::Null)
            || diagnostic.message.trim().is_empty()
            || diagnostic
                .span
                .is_some_and(|s| inputs.source.get(s.start..s.end).is_none())
        {
            return Err(invalid.into());
        }
        return Err(format!(
            "Could not {} this search ({:?}). {}",
            if execute { "run" } else { "plan" },
            diagnostic.kind,
            diagnostic.message
        ));
    }
    if !intact || response["ok"] != true || !response["report"].is_object() {
        return Err(invalid.into());
    }
    if execute {
        return reduced_run(&response["report"], inputs, groups).ok_or_else(|| invalid.to_owned());
    }
    let report = Report::decode(&serde_json::to_vec(&response["report"]).map_err(|_| invalid)?)
        .map_err(|_| invalid)?;
    let request = &report.request;
    if report.source_sha256.as_deref() != Some(sha256(inputs.source.as_bytes()).as_str())
        || request.scenario != inputs.scenario
        || request.property != inputs.property
        || request.work_limit.0.to_string() != inputs.work_limit
        || !crate::quality::classes::matches(groups, &request.classes)
        || request.analysis_work_limit.is_some()
    {
        return Err(invalid.into());
    }
    let certified = matches!(report.decision, Decision::Ready { .. });
    let mut lines = match report.decision {
        Decision::Ready {
            required_state,
            omitted_state,
        } => vec![
            "Reduced search can start. This plan gives no verdict.".into(),
            format!("Keep in the state key: {}.", names(&required_state)),
            format!("Leave out of the state key: {}.", names(&omitted_state)),
            if omitted_state.is_empty() && groups.is_empty() {
                "This plan keeps every state variable and uses no symmetry classes. Try Run check first.".into()
            } else {
                "Choose Run reduced check to test the invariant with this state key.".into()
            },
        ],
        Decision::Declined { reason, detail } => {
            let mut lines = vec![format!(
                "Reduced search unavailable · {}.",
                reason.description()
            )];
            if let Some(detail) = detail {
                lines.push(detail.into_owned());
            }
            if matches!(reason, Decline::SymmetryLayout) {
                lines.push("For example, ordered symmetry does not support set fields or grouping identities from an enum with more than 32 values. Clear the groups to try projection alone.".into());
            }
            lines.push("Use Run check for ordinary exploration.".into());
            lines
        }
        Decision::Cutoff {
            phase: Phase::Planning,
        } => vec!["Eligibility unresolved. The work limit stopped planning.".into()],
        Decision::Cutoff {
            phase: Phase::DependencyAnalysis,
        } => vec![
            "Eligibility unresolved. Dependency analysis reached its separate limit.".into(),
            "Use --analysis-work-limit in the CLI to change the analysis allowance.".into(),
        ],
        Decision::NoAdmissibleConfiguration => {
            vec!["No configuration satisfies the scenario facts.".into()]
        }
        Decision::Error { diagnostic } => vec![format!(
            "Could not plan this search. {}",
            diagnostic.message
        )],
    };
    if certified {
        for (sort, members) in groups {
            lines.push(format!("Certified {sort} group: {}.", members.join(", ")));
        }
    }
    lines.push(format!(
        "Planning used {} of {} work units.",
        report.work.0, request.work_limit.0
    ));
    Ok(Reduction { lines, trace: None })
}

fn reduced_run(
    raw: &Value,
    inputs: &Inputs,
    groups: &model_workbench_protocol::Scope,
) -> Option<Reduction> {
    use model_workbench_protocol::{
        check::v2::ArtifactPublication,
        reduced_safety::{Check, Cutoff, Verdict, portable::Run},
    };
    let run = Run::read(raw, sha256)?;
    let report = run.report;
    let req = &report.request;
    if report.source_sha256.as_deref() != Some(sha256(inputs.source.as_bytes()).as_str())
        || req.scenario != inputs.scenario
        || req.property != inputs.property
        || req.work_limit.0.to_string() != inputs.work_limit
        || !crate::quality::classes::matches(groups, &req.classes)
        || req.binding_strategy
            != (!groups.is_empty())
                .then_some(model_workbench_protocol::reduced_safety::BindingStrategy::Membership)
        || req.empty_cache_limits.is_some()
        || req.analysis_work_limit.is_some()
    {
        return None;
    }
    let Check::Checked { result } = report.check else {
        return None;
    };
    let label = format!("{} in {}", req.property, req.scenario);
    let group_status = match &result.verdict {
        Verdict::Holds | Verdict::Violation { .. } => "Certified",
        Verdict::Cutoff { .. } => "Proposed",
    };
    let first = match result.verdict {
        Verdict::Holds => format!("{label} holds. Reduced search completed."),
        Verdict::Violation { replayed_steps } => format!(
            "{label} failed. Verified a counterexample of {} steps.",
            replayed_steps.0
        ),
        Verdict::Cutoff { reason } => format!(
            "{label} remains unresolved. Search stopped during {}.",
            match reason {
                Cutoff::Planning => "planning",
                Cutoff::DependencyAnalysis => "dependency analysis",
                Cutoff::Traversal => "exploration",
                Cutoff::Retention => "state retention",
                Cutoff::Replay => "counterexample replay",
            }
        ),
    };
    let mut lines = vec![
        first,
        format!(
            "{} representatives and {} generated named edges. These counts describe the reduced search.",
            result.representatives.0, result.generated_named_edges.0
        ),
        format!(
            "Used {} of {} work units, including {} for analysis and {} for replay.",
            result.work.used.0, req.work_limit.0, result.work.analysis.0, result.work.replay.0
        ),
    ];
    for (sort, members) in groups {
        lines.push(format!(
            "{group_status} {sort} group: {}.",
            members.join(", ")
        ));
    }
    if let Some(ArtifactPublication::Failed { diagnostic }) = report.trace {
        lines.push(format!(
            "Could not export the verified trace. {}",
            diagnostic.message
        ));
    }
    Some(Reduction {
        lines,
        trace: run.trace.map(Into::into),
    })
}

/// Check the final WebMCP hop with the same typed reader as the visible
/// report. This reads only the supplied bytes and never touches the editor.
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn valid_reduced_receipt(raw: &str) -> bool {
    use model_workbench_protocol::{reduced_safety::portable::Run, strict_json::Strict};
    if raw.len() > 65_536 {
        return false;
    }
    let Ok(Strict(reply)) = serde_json::from_str(raw) else {
        return false;
    };
    Run::read(&reply["report"], sha256).is_some()
}

/// Read a compact configuration without granting semantic trust to a receipt.
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn valid_configuration_receipt(raw: &str) -> bool {
    raw.len() <= 65_536
        && model_workbench_protocol::configuration::ConfigurationArtifact::read_canonical(
            raw.as_bytes(),
        )
        .is_some()
}
