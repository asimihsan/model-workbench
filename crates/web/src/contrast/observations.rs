//! Compare variables only where the two executions actually align.
use crate::{runtime, state::AppState};
use leptos::prelude::*;
use serde_json::Value;

#[component]
pub(super) fn ChooseVariables(state: RwSignal<AppState>) -> impl IntoView {
    let names = move || {
        state.with(|app| {
            if app.inputs.contrast_mode != "behavior" || app.comparison_choices().is_err() {
                return Vec::new();
            }
            app.description
                .as_ref()
                .map(|d| d.variables.clone())
                .unwrap_or_default()
        })
    };
    view! {
        <Show when=move || !names().is_empty()>
            <fieldset id="compare-variables">
                <legend>"Compare state variables"</legend>
                <p>"Optional. Choose up to 16 variables to follow through both executions. Each variable costs one work unit per compared state."</p>
                <div>
                    <For each=names key=|name| name.clone() children=move |name| {
                        let label = name.clone();
                        let pressed = name.clone();
                        let limit = name.clone();
                        view! {
                            <button type="button"
                                aria-pressed=move || state.with(|s| s.inputs.observables.contains(&pressed)).to_string()
                                disabled=move || state.with(|s| s.busy || (s.inputs.observables.len() >= 16 && !s.inputs.observables.contains(&limit)))
                                on:click=move |_| runtime::change_input(|app| {
                                    let selected = &mut app.inputs.observables;
                                    if let Some(index) = selected.iter().position(|n| n == &name) {
                                        selected.remove(index);
                                    } else if selected.len() < 16 {
                                        selected.push(name.clone());
                                    }
                                },false)>{label}</button>
                        }
                    }/>
                </div>
            </fieldset>
        </Show>
    }
}

pub(super) fn summary(report: &Value, state: RwSignal<AppState>) -> Option<impl IntoView + use<>> {
    let names = report["observables"].as_array()?;
    let observations = &report["assessment"]["observations"];
    let count = observations["compared_states"].as_u64();
    let trace_available = report["baseline"]["replay"]["trace"].is_string();
    let heading = match (count, observations["scheduled_states"].as_u64()) {
        (Some(n), Some(total)) => {
            format!("Compared {n} of {total} scheduled states. State 0 is the initial state.")
        }
        _ => "No comparison available for the selected variables.".into(),
    };
    let blocked = report["assessment"]["path"]["status"] == "blocked";
    let rows = names.iter().enumerate().map(|(i, name)| {
        let row = &observations["variables"][i];
        let first = row["first_different_state"].as_u64().and_then(|n| u32::try_from(n).ok());
        let text = match (count, row["differing_states"].as_u64(), first, row["last_state_differs"].as_bool()) {
            (Some(n), Some(0), None, Some(false)) if n > 0 => "Equal at every compared state.".into(),
            (Some(n), Some(changes), Some(index), Some(last)) if changes > 0 && u64::from(index) < n => {
                let relation = if last { "Different" } else { "Equal again" };
                format!("Different at {changes} of {n} compared states. {relation} at state {}.",n-1)
            }
            _ => "No comparison available.".into(),
        };
        let sample = first.map(|index| {
            use crate::state::format_value;
            let change = &row["first_difference"];
            if change.is_null() { return "Values omitted at the display limit.".to_owned(); }
            format!("State {index} · Baseline {} · Alternative {}",format_value(&change["baseline"]),format_value(&change["alternative"]))
        });
        let label = name.as_str().unwrap_or_default().to_owned();
        let context = expect_context::<runtime::editor::Context>();
        let declaration = label.clone();
        let target = label.clone();
        view! {
            <li><code>{label}</code>" "{text}
                <button aria-label=format!("Show declaration of {declaration}") disabled=move || state.with(|s| s.busy || s.stale()) || !context.has_variable(&declaration)
                    on:click=move |_| runtime::editor::focus_variable(&target)>"Show declaration"</button>
                {sample.map(|text|view!{<p>{text}</p>})}
                {first.map(|index| view! {
                    <button data-variable-jump=index disabled=move || !trace_available || state.with(|s| s.busy || s.stale())
                        on:click=move |_| runtime::select_contrast_state(index)>
                        {format!("First differs at state {index}")}
                    </button>
                })}
            </li>
        }
    }).collect_view();
    Some(view! {
        <section id="compared-variables" tabindex="-1">
            <h3>"State variables"</h3><p>{heading}</p>
            {blocked.then(||view!{<p>"The comparison stops before the blocked call. No later values were compared."</p>})}
            <ul>{rows}</ul>
        </section>
    })
}
