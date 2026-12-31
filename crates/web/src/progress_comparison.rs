//! Compare declared scenarios without replacing the current investigation.
use crate::{artifact_digest::sha256, state::AppState};
use model_workbench_protocol::{
    check::v1::{CheckResult, Verdict},
    fairness::v1::{Completion, Minimality, Mode, ReplayEvidence, Report, RowStatus},
    quality::v3::TriggerCoverage,
};
use serde_json::{Value, json};

pub fn names(state: &AppState) -> Result<Vec<&str>, &'static str> {
    let inputs = &state.inputs;
    let missing = "This shortcut needs two scenarios with the same scope and identical fixed bindings for this property. Use the fairness command for other groups or a pin that completes the bindings.";
    let d = state.description.as_ref().ok_or(missing)?;
    if d.queries.len() != d.fairness_groups.len() {
        return Err(missing);
    }
    let candidates = d
        .queries
        .iter()
        .zip(&d.fairness_groups)
        .filter(|(q, _)| q.kind == "temporal" && q.property == inputs.property);
    let group = candidates
        .clone()
        .find(|(q, _)| q.scenario == inputs.scenario)
        .and_then(|(_, g)| *g)
        .ok_or(missing)?;
    let names: Vec<_> = candidates
        .filter(|(_, g)| **g == Some(group))
        .map(|(q, _)| q.scenario.as_str())
        .collect();
    match names.len() {
        0 | 1 => Err(missing),
        2..=64 => Ok(names),
        _ => Err("More than 64 scenarios match. Use the fairness command to select a smaller set."),
    }
}

pub fn request(state: &AppState) -> Result<Value, String> {
    let mut request = state.inputs.request("inspect_fairness", None)?;
    request.as_object_mut().unwrap().remove("scenario");
    request["operation"] = json!("compare_fairness");
    let group = names(state)?;
    request["scenarios"] = json!(group);
    if let Some(points) = crate::state::ranking::coordinates(&state.axes, &group)? {
        request["coordinates"] = json!(points);
    }
    Ok(request)
}

#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub violation: Option<String>,
}

impl Line {
    pub fn note(text: String) -> Self {
        Self {
            text,
            violation: None,
        }
    }
}

pub fn read(response: &Value, state: &AppState, receipt: bool) -> Result<Vec<Line>, String> {
    let invalid = "The comparison did not match the current request. Run it again.";
    if response["ok"] == false && response.get("report").is_none() {
        return Err(response["error"]["message"]
            .as_str()
            .unwrap_or(invalid)
            .into());
    }
    let outer = &response["report"];
    let inputs = &state.inputs;
    let source = sha256(inputs.source.as_bytes());
    if !receipt
        || response["ok"] != true
        || response.get("error").is_some()
        || outer["kind"] != "fairness_comparison_v1"
        || outer.get("pin_sha256")
            != Some(&json!(
                inputs.pin.as_ref().map(|pin| sha256(pin.text.as_bytes()))
            ))
    {
        return Err(invalid.into());
    }
    let report = Report::decode(outer["comparison"].to_string().as_bytes()).map_err(|_| invalid)?;
    let req = &report.header.request;
    let group = names(state)?;
    let points = crate::state::ranking::coordinates(&state.axes, &group)?;
    if report.header.source_sha256.as_deref() != Some(source.as_str())
        || (req.mode == Mode::Settings) != points.is_some()
        || req.scenarios.iter().enumerate().any(|(i, s)| {
            s.coordinates.as_deref() != points.as_ref().and_then(|p| p.get(i)).map(Vec::as_slice)
        })
        || req.property != inputs.property
        || req.work_limit.0.to_string() != inputs.work_limit
        || req.trace_requested
        || !req.reuse_graph
        || req.instance_requested != inputs.pin.is_some()
        || req
            .scenarios
            .iter()
            .map(|s| s.identity.scenario.as_ref())
            .ne(group)
    {
        return Err(invalid.into());
    }
    if let Some(pin) = &inputs.pin {
        let payload =
            crate::verified_report::configuration_payload(&pin.text, &source).ok_or(invalid)?;
        if req.instance.as_deref() != Some(&payload.instance) {
            return Err(invalid.into());
        }
    }
    let summary = report.summary.ok_or(invalid)?;
    let complete = |phase| {
        if phase == Completion::Complete {
            "complete"
        } else {
            "incomplete"
        }
    };
    let mut lines = vec![Line::note(format!(
        "Checks {} · {} work units. Replay phase {} · {} verified work units.",
        complete(summary.comparison),
        summary.check_work.0,
        complete(summary.evidence),
        summary.verified_replay_work.0
    ))];
    let mut waiting = false;
    for row in report.rows {
        let violation = row
            .evidence
            .is_some()
            .then(|| row.identity.scenario.to_string());
        let mut outcome = match row.status {
            RowStatus::Unstarted => "not started".to_owned(),
            RowStatus::Diagnostic => {
                format!("unresolved · {}", row.diagnostic.ok_or(invalid)?.message)
            }
            RowStatus::Checked => {
                let check: CheckResult<'static> =
                    serde_json::from_value(row.result.ok_or(invalid)?).map_err(|_| invalid)?;
                match check.verdict {
                    Verdict::Holds => "holds in this scope".into(),
                    Verdict::Cutoff => "inconclusive · work limit reached".into(),
                    Verdict::Violation => match row.evidence.ok_or(invalid)? {
                        ReplayEvidence::Verified { .. } => "violation · replay verified".into(),
                        ReplayEvidence::Unstarted { .. } => "violation · replay not started".into(),
                        ReplayEvidence::Diagnostic { diagnostic, .. } => {
                            format!("violation · replay failed · {}", diagnostic.message)
                        }
                    },
                    _ => return Err(invalid.into()),
                }
            }
        };
        if let Some(setting) = row.setting {
            let label = match setting.minimality {
                Minimality::MinimalAmongListed => "minimal among listed settings".to_owned(),
                Minimality::Dominated => format!(
                    "a lower setting also holds in {}",
                    setting.predecessor.ok_or(invalid)?.scenario
                ),
                Minimality::UnresolvedPredecessor => format!(
                    "minimality unknown because {} is unresolved",
                    setting.predecessor.ok_or(invalid)?.scenario
                ),
                Minimality::Violates => "not sufficient".to_owned(),
                Minimality::Unresolved => "sufficiency unknown".to_owned(),
            };
            let values = state
                .axes
                .iter()
                .zip(setting.coordinates.iter())
                .enumerate()
                .map(|(i, (axis, value))| format!("{} = {value}", axis.name(i)))
                .collect::<Vec<_>>()
                .join(", ");
            outcome.push_str(&format!(" · {label} · {values}"));
        }
        if let Some(TriggerCoverage::Observed {
            exhaustive,
            responses,
            ..
        }) = row.trigger_coverage
        {
            for (i, r) in responses.iter().enumerate() {
                waiting |= r.pending.0 > 0;
                outcome.push_str(&format!(
                    " · response {}{} bindings: {} immediate only, {} pending at least once, {} with no observed trigger",
                    i + 1,
                    if exhaustive { "" } else { " (partial scan)" },
                    r.immediate.0,
                    r.pending.0,
                    r.no_trigger.0
                ));
            }
        }
        lines.push(Line {
            text: format!("{} · {outcome}", row.identity.scenario),
            violation,
        });
    }
    if waiting {
        lines.push(Line::note("Pending at least once means a response was owed in a reachable state. A guarantee can still hold if every admitted execution eventually supplies that response.".into()));
    }
    if points.is_some() {
        lines.push(Line::note("Only the listed settings were compared. The order you supplied does not prove that one assumption implies another.".into()));
    } else if let Some(first) = summary.sufficient {
        lines.push(Line::note(format!("{} is the first listed scenario observed to hold. This does not establish the weakest sufficient assumptions.",first.scenario)));
    }
    Ok(lines)
}
