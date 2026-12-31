//! Scenario controls for the contrast Worker operation.

use crate::{
    runtime,
    state::{AppState, grounded_call},
};
use leptos::prelude::*;
use serde_json::Value;
use std::sync::Arc;

mod observations;
mod steps;
use steps::ContrastSteps;

#[component]
pub(crate) fn ContrastControls(state: RwSignal<AppState>) -> impl IntoView {
    view! {
        <details id="compare-panel" class="contrast-controls">
            <summary id="compare-heading">"Compare two scenarios"</summary>
            {move || state.with(|s|crate::progress_comparison::names(s).is_ok()).then(||view!{
                <p><a href="#progress-heading">"Check progress across scenarios under Coverage"</a></p>
            })}
            <div class="option-grid">
                <label>"Comparison mode"
                    <select id="contrast-mode"
                        disabled=move || state.with(|s| s.choices_for_mode("behavior").is_err())
                        prop:value=move || state.get().inputs.contrast_mode
                        on:change=move |event| {
                            let mode = event_target_value(&event);
                            runtime::change_input(move |state| {
                                state.inputs.contrast_mode = mode;
                                state.inputs.observables.clear();
                                state.inputs.alternative.clear();
                            }, false);
                        }>
                        <option value="behavior">"Behavior"</option>
                        <option value="fairness">"Fairness"</option>
                    </select>
                </label>
                <label>"Alternative scenario"
                    <select id="contrast-alternative"
                        disabled=move || state.with(|s| s.comparison_choices().is_err())
                        prop:value=move || {
                            let app = state.get();
                            if app.contrast_alternatives().contains(&app.inputs.alternative) {
                                app.inputs.alternative
                            } else {
                                String::new()
                            }
                        }
                        on:change=move |event| {
                            let alternative = event_target_value(&event);
                            runtime::change_input(move |state| state.inputs.alternative = alternative, false);
                        }>
                        <option value="">"Choose an alternative"</option>
                        {move || state.get().contrast_alternatives().into_iter().map(|scenario| {
                            let value = scenario.clone();
                            view! { <option value=value>{scenario}</option> }
                        }).collect_view()}
                    </select>
                </label>
                <button id="run-contrast" disabled=move || {
                    let app = state.get();
                    app.busy || !app.inputs.pin_compatible()
                        || !app.contrast_alternatives().contains(&app.inputs.alternative)
                } on:click=move |_| runtime::run_operation("contrast")>"Compare scenarios"</button>
            </div>
            {move || state.with(|s| {
                let response = s.response.as_ref()?;
                let report = &response["report"];
                if s.stale() || s.busy {
                    return None;
                }
                let label = if response["ok"] == false && s.comparison_diagnostic {
                    "View comparison diagnostic"
                } else if response["ok"] == true && report["kind"] == "contrast" {
                    match report["status"].as_str() {
                        Some("complete") => "View comparison",
                        Some("cutoff") => "View incomplete comparison",
                        _ => "View comparison diagnostic",
                    }
                } else {
                    return None;
                };
                Some(view! {
                    <button id="view-comparison" on:click=move |_| runtime::editor::focus("check-evidence")>
                        {label}
                    </button>
                })
            })}
            <observations::ChooseVariables state=state />
            <p aria-live="polite">{move || state.with(|s| match s.comparison_choices() {
                Ok(_) => "The scenario selected above is the baseline. Both scenarios must declare the selected property.",
                Err(message) => message,
            })}</p>
            {move || state.with(|s| {
                let (href, label) = match s.example_id.as_str() {
                    "backup-upload" => ("?example=backup-reconnect", "Open the reconnect design in a new tab"),
                    "backup-reconnect" => ("?example=backup-upload", "Open the original design in a new tab"),
                    _ => return None,
                };
                Some(view!{<p>"These backup designs are separate models. "
                    <a href=href target="_blank" rel="noopener">{label}</a>
                    ". Run BackupFinishes in each tab and check when the connection drops under Coverage."
                </p>})
            })}
        </details>
    }
}

#[component]
pub(crate) fn ContrastResults(
    response: Arc<Value>,
    stale: bool,
    state: RwSignal<AppState>,
) -> impl IntoView {
    let report = &response["report"];
    let assessment = &report["assessment"];
    let path = &assessment["path"];
    let blocked = &path["blocked_step"];
    let loop_ = &assessment["loop"];
    let disposition = match assessment["disposition"].as_str() {
        Some("excluded_by_fairness") => {
            "The alternative’s fairness assumptions exclude this execution."
        }
        Some("blocked") => "The alternative disables a call in this execution.",
        Some("initial_rejected") => "The alternative cannot start in the baseline state.",
        Some("loop_open") => "The alternative does not return to the selected loop entry.",
        Some("trigger_absent") => "The progress obligation does not start on the alternative path.",
        Some("response_seen") => "The expected response occurs on the alternative path.",
        Some("survives") => "This execution still violates the property under the alternative.",
        Some("no_violation_on_path") => {
            "The selected path does not violate the property under the alternative."
        }
        Some("no_baseline_violation") => "The baseline check produced no violation to compare.",
        _ => "The checker has not settled what happens to the selected execution.",
    };
    let cutoff = report["status"] == "cutoff";
    let diagnostic = report["diagnostic"]["message"].as_str().map(str::to_owned);
    let property = report["property"].as_str().unwrap_or("").to_owned();
    let blocked_summary = blocked.is_object().then(|| {
        if report["baseline"]["replay"]["trace_omitted"] == true {
            return format!(
                "Call {} is disabled. Its arguments cannot be checked without the inline trace.",
                blocked["call"]
            );
        }
        format!(
            "Call {} · {} is disabled after state {}.",
            blocked["call"],
            grounded_call(blocked),
            blocked["source_state"]
        )
    });
    let loop_summary = loop_.is_object().then(|| {
        format!(
            "Trigger at state {}. Loop starts at state {} and has {} positions.",
            loop_["trigger"], loop_["start"], loop_["positions"]
        )
    });
    let difference = path["first_different_state"]
        .as_u64()
        .map(|state| format!("The states first differ at state {state}."));
    let response_observed = assessment["property"]["first_response"]
        .as_u64()
        .map(|state| format!("The alternative reaches the response at state {state}."));
    let rejected = assessment["fairness"]["rejected"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let groups = report["alternative"]["assumptions"]["groups"].clone();
    view! {
        <div class="result-body" id="contrast-result">
            <div class="panel-heading"><h2>"Scenario comparison"</h2><span class="query-kind">{property}</span></div>
            {stale.then(|| view! { <p class="stale" id="stale-result">"Earlier inputs — run again before using this evidence."</p> })}
            {cutoff.then(|| view! { <p class="verdict cutoff">"Cutoff — comparison incomplete"</p> })}
            {diagnostic.map(|message| view! { <p class="error-kind">{message}</p> })}
            <dl class="stats">
                <dt>"Baseline"</dt><dd id="contrast-baseline-verdict">{side_result(&report["baseline"])}</dd>
                <dt>"Alternative"</dt><dd id="contrast-alternative-verdict">{side_result(&report["alternative"])}</dd>
            </dl>
            <section aria-labelledby="contrast-execution-heading">
                <h3 id="contrast-execution-heading">"Selected execution"</h3>
                <p id="contrast-disposition">{disposition}</p>
                {difference.map(|text| view! { <p>{text}</p> })}
                {blocked_summary.map(|text| view! { <p id="contrast-blocked" tabindex="-1">{text}</p>
                    {runtime::editor::blocked_link(state)} })}
                {loop_summary.map(|text| view! { <p id="contrast-loop">{text}</p> })}
                {response_observed.map(|text| view! { <p>{text}</p> })}
                {(!rejected.is_empty()).then(|| view! {
                    <h4>"Fairness obligations that reject the loop"</h4>
                    <ul id="contrast-fairness">
                        {rejected.into_iter().map(|rule| {
                            let call = action(&rule);
                            let origins = rule_origins(&rule, &groups);
                            view! {
                                <li>
                                    <strong>{call}</strong>
                                    {" · Enabled at "}{rule["enabled_count"].to_string()}
                                    {" positions. Satisfied by "}{rule["occurrence_count"].to_string()}{" pairs."}
                                    {(!origins.is_empty()).then(|| view! { <span>{format!(" · {origins}")}</span> })}
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                })}
            </section>
            {observations::summary(report, state)}
            <ContrastSteps state=state />
            <ContrastReplay state=state />
        </div>
    }
}

fn side_result(side: &Value) -> String {
    let verdict = match side["result"]["outcome"].as_str() {
        Some("holds") => "holds in this finite scope",
        Some("violation") => "violation found",
        Some("cutoff") => "cutoff",
        _ if side["origin"] == "supplied" && side["replay"]["status"] == "verified" => {
            "supplied violation replayed"
        }
        _ if side["search_status"] == "error" => "check failed",
        _ => "check incomplete",
    };
    let name = side["scenario"].as_str().unwrap_or("Unknown scenario");
    format!("{name} · {verdict}")
}

fn action(rule: &Value) -> String {
    let strength = rule["kind"].as_str().unwrap_or("?");
    format!("{strength}_fair({})", grounded_call(rule))
}

fn rule_origins(rule: &Value, groups: &Value) -> String {
    rule["origins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|origin| origin["group"].as_u64())
        .filter_map(|index| groups.get(index as usize))
        .filter_map(|group| {
            group["label"]
                .as_str()
                .or_else(|| group["declaring_scenario"].as_str())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[component]
fn ContrastReplay(state: RwSignal<AppState>) -> impl IntoView {
    view! { {move || {
        let app = state.get();
        let baseline = app.contrast_trace("baseline").is_some();
        let alternative = app.contrast_trace("alternative").is_some();
        if !baseline && !alternative {
            return ().into_any();
        }
        let feedback = app.contrast_replay.as_ref().map(|response| {
            if response["ok"] == true {
                let scenario = response["report"]["selection"]["scenario"].as_str().unwrap_or("Scenario");
                format!("{scenario} · original trace replayed")
            } else {
                response["error"]["message"].as_str().unwrap_or("Replay failed.").to_owned()
            }
        });
        view! {
            <div class="step-navigation">
                {baseline.then(|| view! { <button id="contrast-replay-baseline" disabled=app.busy
                    on:click=move |_| runtime::replay_contrast_side("baseline")>"Replay baseline trace"</button> })}
                {alternative.then(|| view! { <button id="contrast-replay-alternative" disabled=app.busy
                    on:click=move |_| runtime::replay_contrast_side("alternative")>"Replay alternative trace"</button> })}
                {feedback.map(|message| view! { <p id="contrast-replay-result">{message}</p> })}
            </div>
        }.into_any()
    }} }
}
