//! Validate request/revision identity before accepting engine output.

use super::*;
use crate::worker_envelope::{Presentation, decode};
use model_workbench_protocol::{WorkUnits, worker::WorkerResponse};
use serde::Deserialize;

#[derive(Deserialize)]
struct ReplayReceipt<'a> {
    kind: &'a str,
    trace_sha256: &'a str,
    work: WorkUnits,
}

fn validate_replay_receipt(
    response: &serde_json::Value,
    trace_sha256: &str,
    allowance: &str,
    explain_fairness: bool,
    reveal_loop: bool,
    presentation: &Presentation,
) -> Result<(), &'static str> {
    let invalid = "The Worker returned invalid replay evidence.";
    if response["ok"] != true {
        return Err(invalid);
    }
    let report = &response["report"];
    if explain_fairness && (report.get("fairness").is_none() || !presentation.matches()) {
        return Err(invalid);
    }
    let expected = reveal_loop && !report["lasso"].is_null();
    if report.get("guards").is_some() != expected
        || (expected
            && WorkUnits::deserialize(&report["guards"]["work_limit"]).ok()
                != Some(WorkUnits(GUARD_LIMIT)))
    {
        return Err(invalid);
    }
    let receipt = ReplayReceipt::deserialize(report).map_err(|_| invalid)?;
    let selection = &report["selection"];
    let witness = &report["witness"];
    if receipt.kind != "replay"
        || receipt.trace_sha256 != trace_sha256
        || !["model", "scenario", "property"]
            .iter()
            .all(|key| selection[*key].is_string())
        || !selection["scope"].is_object()
        || !witness["initial"].is_array()
        || !witness["steps"].is_array()
    {
        return Err(invalid);
    }
    if !allowance
        .parse::<u64>()
        .is_ok_and(|limit| limit.to_string() == allowance && receipt.work.0 <= limit)
    {
        return Err(
            "The Worker returned invalid replay evidence. It reported work outside the requested limit.",
        );
    }
    Ok(())
}

// A failed refresh must leave the last check intact. Only accept a model
// diagnostic when the engine explicitly returned an error instead of a report.
fn read_description(response: &serde_json::Value) -> Result<Option<Description>, &'static str> {
    match response["ok"].as_bool() {
        Some(true)
            if response.get("error").is_none() && response["report"]["kind"] == "description" =>
        {
            let mut description: Description =
                Description::deserialize(&response["report"]["description"])
                    .map_err(|_| "Invalid model description.")?;
            description.variables = Deserialize::deserialize(&response["report"]["variables"])
                .map_err(|_| "Invalid state variable list.")?;
            description.fairness_groups =
                Deserialize::deserialize(&response["report"]["fairness_groups"])
                    .unwrap_or_default();
            Ok(Some(description))
        }
        Some(false)
            if response.get("report").is_none()
                && response["error"]["kind"].is_string()
                && response["error"]["message"].is_string() =>
        {
            Ok(None)
        }
        _ => Err("Invalid model declaration response."),
    }
}

fn changed_inputs(pending: &Pending, current: &AppState) -> bool {
    current.revision != pending.revision || current.inputs != pending.inputs
}

pub(super) fn receive(text: &str) {
    with(|runtime| {
        let message = match decode(text) {
            Ok(message) => message,
            Err(identity) => {
                if let Some(identity) = identity {
                    let Some(pending) = runtime.pending.as_ref() else {
                        return;
                    };
                    let current = runtime.state.get_untracked();
                    if !identity.could_match(&pending.id, &pending.revision.to_string())
                        || changed_inputs(pending, &current)
                    {
                        return;
                    }
                }
                runtime.fail("Malformed Worker response.");
                return;
            }
        };
        let (id, revision) = match &message {
            WorkerResponse::Ready {} => return,
            WorkerResponse::Error {
                id: None, message, ..
            } => {
                runtime.fail(message);
                return;
            }
            WorkerResponse::Started { id, revision }
            | WorkerResponse::Result { id, revision, .. } => (id.as_str(), Some(revision.as_str())),
            WorkerResponse::Error {
                id: Some(id),
                revision,
                ..
            } => (id.as_str(), revision.as_deref()),
        };
        let Some(pending) = runtime.pending.as_ref() else {
            return;
        };
        let current = runtime.state.get_untracked();
        if id != pending.id
            || revision != Some(pending.revision.to_string().as_str())
            || changed_inputs(pending, &current)
        {
            return;
        }
        let presentation = match message {
            WorkerResponse::Ready {} | WorkerResponse::Started { .. } => return,
            WorkerResponse::Error { message, .. } => {
                runtime.fail(&message);
                return;
            }
            WorkerResponse::Result {
                response: raw,
                presentation_sha256: digest,
                ..
            } => Presentation { raw, digest },
        };
        let parsed = if pending.operation == "group" {
            crate::shared_group::parse_reply(&presentation.raw)
        } else {
            serde_json::from_str(&presentation.raw)
        };
        let mut response = match parsed {
            Ok(value) => value,
            Err(_) => {
                runtime.fail("Invalid engine response JSON.");
                return;
            }
        };
        let operation = pending.operation.clone();
        let selected_edit = pending.selected_edit.clone();
        let reveal_loop = pending.reveal_loop;
        if let Some(trace_sha256) = &pending.replay_trace_sha256
            && response["ok"] != false
            && let Err(message) = validate_replay_receipt(
                &response,
                trace_sha256,
                &pending.inputs.work_limit,
                pending.explain_fairness,
                reveal_loop,
                &presentation,
            )
        {
            response = serde_json::json!({
                "ok": false,
                "error": {"kind": "unsupported_response", "message": message}
            });
        }
        if matches!(operation.as_str(), "contrast" | "contrast_detail") {
            let successful = response["ok"] == true && response.get("error").is_none();
            let diagnostic = response["ok"] == false
                && response.get("report").is_none()
                && response["error"]["kind"].is_string()
                && response["error"]["message"].is_string();
            let step = (operation == "contrast_detail").then_some(current.selected_step);
            if !diagnostic
                && (!successful
                    || !presentation.matches()
                    || !pending
                        .inputs
                        .accepts_observations(&response["report"], step)
                    || !current.matches_comparison(&response["report"], step.is_some()))
            {
                runtime.fail("The comparison did not match the selected variables, states, configuration or trace.");
                return;
            }
        }
        if (operation == "group" || (operation == "check" && current.inputs.solver.is_some()))
            && response["ok"] == true
            && !presentation.matches()
        {
            runtime.fail("Verified check response changed in transit. Run the check again.");
            return;
        }
        let mut checked_settings = Default::default();
        let mut check_outcome = None;
        if operation == "check" && response["ok"] != false {
            if response["ok"] == true {
                if current.inputs.solver.is_some() {
                    if let Some(report) = current.description.as_ref().and_then(|description| {
                        let query = description.queries.iter().find(|q| {
                            q.scenario == current.inputs.scenario
                                && q.property == current.inputs.property
                        })?;
                        crate::verified_report::read(
                            &response["report"],
                            &current.inputs,
                            query.expectation,
                        )
                    }) {
                        check_outcome = crate::results::CheckOutcome::read(&report);
                        response["report"] = report;
                    }
                } else if current.inputs.matches_canonical_keys(&response["report"])
                    && current.inputs.accepts_search_policy(
                        &response["report"],
                        response["report"]["outcome"] == "cutoff",
                    )
                {
                    check_outcome = crate::results::CheckOutcome::read(&response["report"]);
                }
            }
            if check_outcome.is_some() {
                let settings = current.description.as_ref().and_then(|description| {
                    runtime.context.settings_at_check(
                        &current.inputs,
                        description,
                        &response["report"],
                    )
                });
                if let Some(snapshot) = settings {
                    checked_settings = snapshot;
                } else {
                    check_outcome = None;
                }
            }
            if check_outcome.is_none() {
                response = serde_json::json!({
                    "ok": false,
                    "error": {
                        "kind": "unsupported_response",
                        "message": "This browser cannot interpret the engine response as verification evidence."
                    }
                });
            }
        }
        let description = if operation == "describe" {
            match read_description(&response) {
                Ok(mut description) => {
                    if let Some(info) = &mut description
                        && !info.fairness_groups.is_empty()
                        && !presentation.matches()
                    {
                        info.fairness_groups.clear();
                    }
                    description
                }
                Err(message) => {
                    runtime.fail(message);
                    return;
                }
            }
        } else {
            None
        };
        runtime.watchdog.take();
        if operation == "group" {
            let run = runtime.pending.take().and_then(|p| p.group);
            group::accept(runtime, run, response);
            return;
        }
        let recording_receiver = runtime
            .pending
            .take()
            .and_then(|pending| pending.recording_receiver);
        if let Some(receiver) = recording_receiver {
            let intact = operation != "check_recording" || presentation.matches();
            recording_response::accept(runtime, receiver, &operation, response, intact);
            return;
        }
        if operation == "relax_fairness" {
            let results = crate::relaxation::read(
                &response,
                &current.inputs,
                presentation.matches(),
                selected_edit,
            )
            .unwrap_or_else(|message| crate::relaxation::Results {
                lines: vec![message],
                ..Default::default()
            });
            runtime.state.update(|state| {
                state.busy = false;
                state.status = results.lines[0].clone();
                state.relaxations = Some(results.into());
            });
            request_animation_frame(move || {
                let doc = document();
                let active = doc.active_element();
                if active == doc.body().map(Into::into)
                    || active.is_some_and(|e| e.id() == "relax-fairness")
                {
                    editor::focus(if doc.get_element_by_id("scheduling-pair").is_some() {
                        "scheduling-pair"
                    } else {
                        "relaxation-results"
                    });
                }
            });
            return;
        }
        if operation == "compare_fairness" {
            let result =
                crate::progress_comparison::read(&response, &current, presentation.matches());
            runtime.state.update(|state| {
                state.busy = false;
                let lines = result
                    .unwrap_or_else(|error| vec![crate::progress_comparison::Line::note(error)]);
                state.status = lines[0].text.clone();
                state.comparison_lines = Some(lines.into());
            });
            request_animation_frame(move || {
                let doc = document();
                let active = doc.active_element();
                if active == doc.body().map(Into::into)
                    || active.is_some_and(|e| e.id() == "compare-progress")
                {
                    editor::focus("progress-comparison");
                }
            });
            return;
        }
        if operation == "inspect_fairness" {
            let result =
                crate::inspection::assumptions(&response, &current.inputs, presentation.matches());
            runtime.state.update(|state| {
                state.busy = false;
                state.status = match &result {
                    Ok(_) => "Fairness assumptions available under Coverage.".into(),
                    Err(message) => message.clone(),
                };
                state.assumptions = Some(result.into());
            });
            return;
        }
        if matches!(
            operation.as_str(),
            "inspect_reduction" | "check_reduced_safety"
        ) {
            let result = crate::inspection::reduction(
                operation == "check_reduced_safety",
                &current.proposals,
                &response,
                &current.inputs,
                presentation.matches(),
            )
            .unwrap_or_else(|error| crate::inspection::Reduction {
                lines: vec![error],
                trace: None,
            });
            runtime.state.update(|state| {
                state.busy = false;
                state.status = result.lines[0].clone();
                state.reduction = Some(result.into());
            });
            request_animation_frame(move || {
                let doc = document();
                let active = doc.active_element();
                if active == doc.body().map(Into::into)
                    || active.is_some_and(|e| {
                        matches!(e.id().as_str(), "plan-reduction" | "run-reduction")
                    })
                {
                    editor::focus("reduction-report");
                }
            });
            return;
        }
        if operation == "inspect_property" {
            let result = crate::inspection::read(&response, &current.inputs);
            runtime.state.update(|state| {
                state.busy = false;
                state.status = match &result {
                    Ok(report) if report.complete => "Property dependencies available.".into(),
                    Ok(_) => "Some property dependencies remain unknown.".into(),
                    Err(message) => message.clone(),
                };
                state.inspection = Some(result.into());
            });
            return;
        }
        if operation == "pending_coverage" {
            let result = crate::quality_report::pending(response, &current.inputs);
            runtime.state.update(|state| {
                state.pending_error = result.as_ref().err().cloned();
                state.busy = false;
                state.status = match result {
                    Ok(report) => {
                        let complete = report.exhaustive;
                        state.pending_coverage = Some(report.into());
                        if complete {
                            "Response coverage available."
                        } else {
                            "Response coverage is incomplete."
                        }
                        .into()
                    }
                    Err(message) => message,
                };
            });
            return;
        }
        if operation == "invariant_coverage" {
            let result = crate::quality_report::live(response, &current.inputs);
            runtime.state.update(|state| {
                state.busy = false;
                state.status = match result {
                    Ok(report) => {
                        let status = match report.verdict {
                            model_workbench_protocol::quality::live::Verdict::Cutoff => {
                                "Work limit reached. Coverage is incomplete."
                            }
                            model_workbench_protocol::quality::live::Verdict::Violation => {
                                "Coverage stopped at a violation."
                            }
                            _ => "Coverage results available.",
                        };
                        state.live_coverage = Some(report.into());
                        status.into()
                    }
                    Err(message) => message,
                };
            });
            return;
        }
        if continuation::is_operation(&operation) {
            continuation::accept(runtime, &operation, response);
            return;
        }
        if matches!(operation.as_str(), "replay_baseline" | "replay_alternative") {
            runtime.state.update(|state| {
                state.busy = false;
                state.status = if response["ok"] == true {
                    "The original trace replayed successfully."
                } else {
                    "The original trace could not be replayed."
                }
                .into();
                state.contrast_replay = Some(response.into());
            });
            return;
        }
        if operation == "contrast_detail" {
            runtime.state.update(|state| {
                state.busy = false;
                state.status = contrast_status(&response, true);
                state.contrast_detail = Some(response.into());
            });
            if !current.inputs.observables.is_empty() {
                use wasm_bindgen::JsCast;
                let requested = current.selected_step.to_string();
                request_animation_frame(move || {
                    let active = document().active_element();
                    let on_jump = active
                        .as_ref()
                        .and_then(|e| e.get_attribute("data-variable-jump"))
                        .as_ref()
                        == Some(&requested);
                    if let Some(panel) = document().get_element_by_id("contrast-state-detail")
                        && (on_jump || active == document().body().map(Into::into))
                        && let Some(element) = panel.dyn_ref::<web_sys::HtmlElement>()
                    {
                        let _ = element.focus();
                        panel.scroll_into_view();
                    }
                });
            }
            return;
        }
        if let Some(description) = description {
            let rows = serde_json::from_value::<model_workbench_protocol::editor::Locations>(
                response["report"]["locations"].take(),
            )
            .ok()
            .filter(|locations| locations.schema == model_workbench_protocol::editor::Schema::V2)
            .and_then(|locations| {
                crate::editor_index::index(&current.inputs.source, &description, locations)
            })
            .unwrap_or_default();
            let indexed = !rows.is_empty();
            runtime.context.reset(rows);
            runtime.state.update(|state| {
                let before = state.inputs.clone();
                let retained = state.restore_comparison(&description.variables, indexed);
                if !indexed {
                    state.group = None;
                }
                let choices=(indexed && presentation.matches()).then(||Deserialize::deserialize(&response["report"]["reduction_choices"]).ok()).flatten().unwrap_or_default();
                if *state.reduction_choices!=choices {
                    state.reduction_choices=std::sync::Arc::new(choices);
                    state.proposals.clear();
                    state.reduction=None;
                }
                state.accept_description(description);
                // Ranks belong to the exact list of names, even when the
                // selected scenario, property and list length stay the same.
                if crate::progress_comparison::names(&current).ok()!=crate::progress_comparison::names(state).ok(){
                    state.axes.clear();
                    state.comparison_lines=None;
                }
                if state.inputs != before {
                    state.invalidate();
                }
                state.busy = false;
                state.status = if retained {
                    "Ready. Select a declared query and run a check."
                } else {
                    "Comparison choices cleared because the updated declarations could not be confirmed."
                }.into();
            });
        } else {
            if response["ok"] == false
                && let (Some(editor), Some(start), Some(end)) = (
                    runtime.editor,
                    response["error"]["span"]["start"].as_u64(),
                    response["error"]["span"]["end"].as_u64(),
                )
            {
                let _ = bridge::diagnostic(
                    editor,
                    &current.inputs.source,
                    start as f64,
                    end as f64,
                    response["error"]["message"]
                        .as_str()
                        .unwrap_or("Model diagnostic"),
                );
            }
            runtime.state.update(|state| {
                state.busy = false;
                state.status = if operation == "contrast" {
                    contrast_status(&response, false)
                } else if matches!(check_outcome, Some(crate::results::CheckOutcome::Cutoff)) {
                    if current.inputs.solver.is_some() {
                        "Resource limit reached. The check is incomplete.".into()
                    } else {
                        "Work limit reached. The check is incomplete.".into()
                    }
                } else if response["ok"] == true && operation == "replay" {
                    "Replay validated for the recorded selection.".into()
                } else if response["ok"] == true {
                    "Complete. Results apply to the current inputs.".into()
                } else {
                    "The engine returned a diagnostic.".into()
                };
                state.checked_settings = checked_settings;
                state.comparison_diagnostic = operation == "contrast" && response["ok"] == false;
                state.response = Some(response.into());
                state.response_revision = Some(state.revision);
                state.selected_step = 0;
            });
            if operation == "replay" {
                request_animation_frame(move || {
                    // Replay disables or replaces the initiating button. Leave
                    // the reader alone if they moved to another control.
                    let doc = document();
                    let active = doc.active_element();
                    if active == doc.body().map(Into::into)
                        || active.is_some_and(|element| element.id() == "replay")
                    {
                        editor::focus(
                            if reveal_loop && doc.get_element_by_id("fairness-title").is_some() {
                                "fairness-title"
                            } else {
                                "check-evidence"
                            },
                        );
                    }
                });
            }
        }
    });
}

fn contrast_status(response: &serde_json::Value, detail: bool) -> String {
    let report = &response["report"];
    let headline = match (response["ok"].as_bool(), report["status"].as_str(), detail) {
        (Some(true), Some("complete"), true) if report["selected_state"].is_object() => {
            "Selected contrast state is ready."
        }
        (Some(true), Some("complete"), false) => "Comparison complete.",
        (Some(true), Some("cutoff"), true) => {
            "Detail search reached its work limit. The comparison above is unchanged."
        }
        (Some(true), Some("cutoff"), false) => "Work limit reached. The comparison is incomplete.",
        (_, _, true) => "The checker could not read this contrast state.",
        _ => "The checker could not complete the comparison.",
    };
    let diagnostic = report["diagnostic"]["message"]
        .as_str()
        .or_else(|| response["error"]["message"].as_str());
    match diagnostic {
        Some(message) => format!("{headline} {message}"),
        None => headline.to_owned(),
    }
}
