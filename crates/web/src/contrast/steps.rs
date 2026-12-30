use super::action;
use crate::{
    results::Bindings,
    runtime,
    state::{AppState, format_value},
};
use leptos::prelude::*;
use serde_json::Value;

#[component]
pub(super) fn ContrastSteps(state: RwSignal<AppState>) -> impl IntoView {
    view! { {move || {
        let app = state.get();
        let Some(report) = app.response.as_ref().map(|response| &response["report"]) else {
            return ().into_any();
        };
        let replay = &report["baseline"]["replay"];
        let Some(last) = replay["calls"].as_u64().and_then(|value| u32::try_from(value).ok()) else {
            return ().into_any();
        };
        let disabled = app.stale() || app.busy || !replay["trace"].is_string();
        let selected = u32::try_from(app.selected_step).unwrap_or(last).min(last);
        let assessment = &report["assessment"];
        let jumps = [
            ("First difference", &assessment["path"]["first_different_state"]),
            ("Before blocked call", &assessment["path"]["blocked_step"]["source_state"]),
            ("Trigger", &assessment["property"]["trigger"]),
            ("Loop start", &assessment["loop"]["start"]),
            ("Response", &assessment["property"]["first_response"]),
        ].into_iter().filter_map(|(label, target)| {
            let index = u32::try_from(target.as_u64()?).ok()?;
            (index <= last).then_some((label, index))
        }).collect::<Vec<_>>();
        let detail = (!app.stale()).then_some(app.contrast_detail.as_ref()).flatten()
            .map(|response| response["report"]["selected_state"].clone())
            .filter(|state| state.is_object());
        let position = describe_position(assessment, selected);
        view! {
            <section class="witness" aria-labelledby="contrast-steps-heading">
                <h3 id="contrast-steps-heading">"Follow the baseline calls"</h3>
                {(replay["trace_omitted"] == true).then(|| view! {
                    <p>"The verified trace exceeds the browser’s inline size limit."</p>
                })}
                <div class="step-navigation">
                    <button disabled=disabled || selected == 0
                        on:click=move |_| runtime::select_contrast_state(selected.saturating_sub(1))>"Previous"</button>
                    <button id="contrast-inspect-state" disabled=disabled
                        on:click=move |_| runtime::select_contrast_state(selected)>{format!("Inspect state {selected}")}</button>
                    <span>{format!("of {last}")}</span>
                    <button id="contrast-next-state" disabled=disabled || selected == last
                        on:click=move |_| runtime::select_contrast_state(selected.saturating_add(1))>"Next"</button>
                </div>
                <div class="step-navigation">
                    {jumps.into_iter().map(|(label, index)| view! {
                        <button disabled=disabled on:click=move |_| runtime::select_contrast_state(index)>{label}</button>
                    }).collect_view()}
                </div>
                {detail.map(|detail| view! { <SelectedState detail=detail position=position /> })}
            </section>
        }.into_any()
    }} }
}

#[component]
fn SelectedState(detail: Value, position: Vec<String>) -> impl IntoView {
    let state = detail["state"].to_string();
    let incoming = &detail["incoming_call"];
    let call = incoming["action"].as_str().map(|name| {
        let args = incoming["arguments"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|argument| format_value(&argument["value"]))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{name}({args})")
    });
    let baseline = detail["baseline"].clone();
    let difference = &detail["difference"];
    let changes = difference["changes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let omitted = difference["omitted"].as_u64().unwrap_or(0);
    let alternative = match detail["alternative_reached"].as_bool() {
        Some(false) => "The alternative did not reach this state.",
        None => "The checker did not establish whether the alternative reaches this state.",
        Some(true) if difference.is_null() => "The alternative has the same values at this state.",
        Some(true) => "The alternative reached this state with different values.",
    };
    view! {
        <div id="contrast-state-detail" tabindex="-1">
            <h4>{format!("State {state}")}</h4>
            {call.map(|label| view! { <p id="contrast-incoming-call">{label}</p> })}
            {(detail["incoming_call_omitted"] == true).then(|| view! { <p>"The incoming call exceeds the display limit."</p> })}
            {(!position.is_empty()).then(|| view! {
                <ul id="contrast-loop-position">
                    {position.into_iter().map(|label| view! { <li>{label}</li> }).collect_view()}
                </ul>
            })}
            <p id="contrast-state-alternative">{alternative}</p>
            {(detail["baseline_omitted"] == true).then(|| view! { <p>"The baseline state exceeds the display limit."</p> })}
            {baseline.is_array().then(|| view! { <details open><summary>"Baseline values"</summary><Bindings values=baseline /></details> })}
            {(!changes.is_empty()).then(|| view! {
                <table><thead><tr><th>"Variable"</th><th>"Baseline"</th><th>"Alternative"</th></tr></thead>
                <tbody>{changes.into_iter().map(|change| view! {
                    <tr><th>{change["name"].as_str().unwrap_or("?").to_owned()}</th>
                    <td>{format_value(&change["baseline"])}</td><td>{format_value(&change["alternative"])}</td></tr>
                }).collect_view()}</tbody></table>
            })}
            {(omitted > 0).then(|| view! { <p>{format!("{omitted} changed values exceed the display limit.")}</p> })}
        </div>
    }
}

fn describe_position(assessment: &Value, selected: u32) -> Vec<String> {
    let loop_ = &assessment["loop"];
    let (Some(start), Some(count)) = (loop_["start"].as_u64(), loop_["positions"].as_u64()) else {
        return Vec::new();
    };
    let selected = u64::from(selected);
    let Some(offset) = selected.checked_sub(start) else {
        return Vec::new();
    };
    if offset >= count {
        return Vec::new();
    }
    let mut labels = vec![format!("Loop position {} of {count}", offset + 1)];
    for rule in assessment["fairness"]["rejected"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let sampled = |field: &str| {
            rule[field]
                .as_array()
                .into_iter()
                .flatten()
                .any(|value| value.as_u64() == Some(selected))
        };
        let status = if sampled("enabled_at") {
            "enabled at this position"
        } else if sampled("disabled_at") {
            "disabled at this position"
        } else {
            "position omitted from the fairness sample"
        };
        labels.push(format!("{} · {status}", action(rule)));
    }
    labels
}
