//! Branch evidence is displayed beside the independent check result.
use crate::{
    guide::selected_guide,
    results::{Bindings, action_label},
    runtime,
    state::{AppState, format_value},
};
use leptos::prelude::*;
use serde_json::Value;

fn choice_label(step: &Value) -> String {
    let action = if step["action"] == "@stutter" {
        "Wait in this state".to_owned()
    } else {
        action_label(step)
    };
    let values = step["destination"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|binding| {
            format!(
                "{} = {}",
                binding["name"].as_str().unwrap_or("?"),
                format_value(&binding["value"]),
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    if values.is_empty() {
        action
    } else {
        format!("{action} → {values}")
    }
}

fn choice_status(response: Option<&Value>) -> Option<&str> {
    let response = response?;
    if response["ok"] == true {
        match response["report"]["completeness"].as_str() {
            Some("truncated")
                if response["report"]["choices"]
                    .as_array()
                    .is_some_and(|choices| choices.len() == 64) =>
            {
                Some("Showing the first 64 alternatives.")
            }
            Some("truncated") => Some("More alternatives are available."),
            Some("cutoff") => {
                Some("Listing reached its work limit. The set of alternatives is unknown.")
            }
            _ => None,
        }
    } else {
        response["error"]["message"].as_str()
    }
}

fn verdict(response: &Value) -> &str {
    if response["ok"] != true {
        return response["error"]["message"]
            .as_str()
            .unwrap_or("The branch could not be checked.");
    }
    match response["report"]["outcome"].as_str() {
        Some("discharged") => "This step satisfies the recorded obligation.",
        Some("no_fair_failure") => "Every fair continuation satisfies this pending obligation.",
        Some("fair_failure") => "A fair continuation can leave this obligation pending forever.",
        Some("not_yet_triggered") => {
            "The recorded obligation is still in the future at this state."
        }
        Some("disabled") => "This choice is unavailable at the selected state.",
        Some("cutoff") => "The branch check reached its work limit.",
        _ => "No branch result is available.",
    }
}

#[component]
pub(crate) fn Continuations(state: RwSignal<AppState>) -> impl IntoView {
    let current = state.get_untracked();
    let Some(report) = current.continuation_report() else {
        return ().into_any();
    };
    let busy = current.busy;
    let step = current.selected_step;
    let trigger = report["lasso"]["trigger"].as_u64().unwrap_or_default();
    let grounding = report["lasso"]["grounding"].clone();
    let alternatives = current.continuation.choices.as_deref();
    let choices = alternatives
        .and_then(|response| response["report"]["choices"].as_array())
        .cloned()
        .unwrap_or_default();
    let truncated =
        alternatives.is_some_and(|response| response["report"]["completeness"] == "truncated");
    let expansion_limit =
        (truncated && choices.len() < 64).then_some(if choices.len() < 16 { 16 } else { 64 });
    let list_message = choice_status(alternatives).map(str::to_owned);
    let checked = current.continuation.checked.clone();
    let replayed = current.continuation.replay.clone();
    let scenario = selected_guide(&current).and_then(|guide| {
        guide
            .scenarios
            .into_iter()
            .find(|entry| entry.name == current.inputs.scenario)
            .map(|entry| entry.explanation)
    });
    view! {
        <section class="continuation" aria-labelledby="continuation-heading">
            <h4 id="continuation-heading">{format!("Explore alternatives from state {step}")}</h4>
            <p>{format!("The original obligation starts at state {trigger}. Branch results apply to this obligation and this prefix.")}</p>
            <Bindings values=grounding />
            {scenario.map(|text| view! { <p class="continuation-assumption">{text}</p> })}
            <div class="button-row">
                <button id="continuation-list" disabled=busy on:click=move |_| runtime::list_continuations(4)>"List alternatives"</button>
                <button id="continuation-replay-original" disabled=busy on:click=move |_| runtime::replay_continuation(false)>"Replay original failure"</button>
                {expansion_limit.map(|limit| view! { <button id="continuation-list-more" disabled=busy on:click=move |_| runtime::list_continuations(limit)>{format!("List up to {limit} alternatives")}</button> })}
            </div>
            {list_message.map(|message| view! { <p id="continuation-list-status">{message}</p> })}
            {(!choices.is_empty()).then(|| view! {
                <ul class="continuation-choices">
                    {choices.into_iter().map(|choice| {
                        let label = choice_label(&choice);
                        view! { <li><button disabled=busy on:click=move |_| runtime::check_continuation(choice.clone())>{label}</button></li> }
                    }).collect_view()}
                </ul>
            })}
            {checked.map(|response| {
                let report = &response["report"];
                let label = report["selected"].is_object().then(|| choice_label(&report["selected"]));
                let text = verdict(&response).to_owned();
                let outcome = report["outcome"].as_str().unwrap_or("error").to_owned();
                let can_replay = report["failure_trace"].is_string();
                view! { <div class="continuation-result">
                    {label.map(|label| view! { <p>{label}</p> })}
                    <p id="continuation-verdict" data-outcome=outcome>{text}</p>
                    {can_replay.then(|| view! {
                        <button id="continuation-replay-failure" disabled=busy on:click=move |_| runtime::replay_continuation(true)>"Replay continuation failure"</button>
                    })}
                </div> }
            })}
            {replayed.map(|response| {
                let text = if response["ok"] == true {
                    format!("Replay validated · {} steps", response["report"]["witness"]["steps"].as_array().map_or(0, Vec::len))
                } else {
                    response["error"]["message"].as_str().unwrap_or("Replay failed.").to_owned()
                };
                view! { <p id="continuation-replay-result">{text}</p> }
            })}
        </section>
    }.into_any()
}
