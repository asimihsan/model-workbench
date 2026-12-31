//! Only link a current, concrete witness to declarations in its own source.
use super::*;
use crate::editor_index::Transition;
use model_workbench_protocol::editor::Span;
use serde_json::Value;

fn steps(state: &AppState) -> Option<&[Value]> {
    if state.stale() || state.busy {
        return None;
    }
    let response = state.response.as_ref()?;
    let report = &response["report"];
    if response["ok"] != true || !matches!(report["kind"].as_str(), Some("check" | "replay")) {
        return None;
    }
    report["witness"]["steps"].as_array().map(Vec::as_slice)
}

fn reveal(response: &Arc<Value>, step: usize, name: &str, span: Span) {
    with(|runtime| {
        let state = runtime.state.get_untracked();
        if !state
            .response
            .as_ref()
            .is_some_and(|r| Arc::ptr_eq(r, response))
            || state.selected_step != step
            || !steps(&state)
                .and_then(|s| s.get(step - 1))
                .is_some_and(|s| s["action"] == name)
        {
            return;
        }
        if let Some(editor) = runtime.editor {
            let _ = bridge::focus_span(
                editor,
                &state.inputs.source,
                span.start.into(),
                span.end.into(),
            );
        }
    });
}

pub(crate) fn trace_links(
    state: RwSignal<AppState>,
    changed: &[Value],
) -> Option<impl IntoView + use<>> {
    let context = expect_context::<Context>();
    let app = state.get_untracked();
    let step = app.selected_step;
    let name = steps(&app)?.get(step.checked_sub(1)?)?["action"].as_str()?;
    let response = app.response.as_ref()?;
    if name == model_workbench_protocol::STUTTER_ACTION {
        return None;
    }
    let rows = context.rows.get_untracked();
    let (site, declaration) = rows.iter().find_map(|row| match &row.action {
        Action::Transition(site) if site.name == name => Some((site, row.name)),
        _ => None,
    })?;
    let button = |label: String, span: Span| {
        let name = name.to_owned();
        let response = response.clone();
        view! { <button on:click=move |_|reveal(&response,step,&name,span)>{label}</button> }
    };
    let mut buttons = vec![button(format!("Show action {name}"), declaration)];
    if let Some(guard) = site.guard {
        buttons.push(button(format!("Show guard for {name}"), guard));
    }
    let changed = changed
        .iter()
        .filter_map(|v| v["name"].as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let mut omitted = false;
    for (variable, span) in &site.writes {
        if changed.contains(variable.as_str()) {
            if buttons.len() >= 10 {
                omitted = true;
                break;
            }
            buttons.push(button(format!("Show assignment to {variable}"), *span));
        }
    }
    Some(view! {
        <div id="trace-links" class="step-navigation">{buttons}{omitted.then_some("Open the action to see additional assignments.")}</div>
    })
}

fn jump(state: RwSignal<AppState>, response: Arc<Value>, name: &str, step: usize) {
    if !state.with_untracked(|s| {
        s.response
            .as_ref()
            .is_some_and(|r| Arc::ptr_eq(r, &response))
            && steps(s)
                .and_then(|steps| steps.get(step - 1))
                .is_some_and(|entry| entry["action"] == name)
    }) {
        return;
    }
    select_step(step);
    request_animation_frame(move || {
        if state.try_with_untracked(|s| {
            s.selected_step == step
                && steps(s).is_some()
                && s.response
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(r, &response))
        }) == Some(true)
        {
            focus("selected-step");
        }
    });
}

fn blocked(app: &AppState) -> Option<(&str, u64)> {
    // The blocked call belongs to the completed comparison. It remains
    // available while the worker reads a state from that same execution.
    // contrast_trace still rejects edited inputs and replaced evidence.
    if app.response.as_ref()?["ok"] != true {
        return None;
    }
    app.contrast_trace("baseline")?;
    let call = &app.response.as_ref()?["report"]["assessment"]["path"]["blocked_step"];
    Some((call["action"].as_str()?, call["call"].as_u64()?))
}

fn current_block(app: &AppState, response: &Arc<Value>) -> bool {
    app.response
        .as_ref()
        .is_some_and(|r| Arc::ptr_eq(r, response))
        && blocked(app).is_some()
}

pub(crate) fn blocked_link(state: RwSignal<AppState>) -> Option<impl IntoView + use<>> {
    let app = state.get_untracked();
    let (name, _) = blocked(&app)?;
    let response = app.response.clone()?;
    let rows = expect_context::<Context>().rows.get_untracked();
    let (label, span) = rows.iter().find_map(|row| match &row.action {
        Action::Transition(site) if site.name == name => Some(match site.guard {
            Some(span) => (format!("Show guard for {name}"), span),
            None => (format!("Show action {name}"), row.name),
        }),
        _ => None,
    })?;
    Some(view! {
        <div class="step-navigation" id="blocked-link">
            <button on:click=move |_| with(|runtime| {
                let app = runtime.state.get_untracked();
                if current_block(&app, &response) && let Some(editor) = runtime.editor {
                    runtime.context.comparison_origin.set(Weak::new());
                    let _ = bridge::focus_span(editor, &app.inputs.source, span.start.into(), span.end.into());
                }
            })>{label}</button>
        </div>
    })
}

fn incoming(app: &AppState) -> Option<(&str, &Arc<Value>)> {
    if app.busy || app.stale() || app.selected_step == 0 {
        return None;
    }
    app.contrast_trace("baseline")?;
    let response = app.contrast_detail.as_ref()?;
    let detail = &response["report"]["selected_state"];
    if detail["state"] != app.selected_step || detail["incoming_call_omitted"] == true {
        return None;
    }
    let name = detail["incoming_call"]["action"].as_str()?;
    (name != model_workbench_protocol::STUTTER_ACTION).then_some((name, response))
}

pub(crate) fn comparison_links(state: RwSignal<AppState>) -> Option<impl IntoView + use<>> {
    let app = state.get_untracked();
    let (name, detail) = incoming(&app)?;
    let rows = expect_context::<Context>().rows.get_untracked();
    let (site, declaration) = rows.iter().find_map(|row| match &row.action {
        Action::Transition(site) if site.name == name => Some((site, row.name)),
        _ => None,
    })?;
    let button = |label: String, span: Span| {
        let detail = detail.clone();
        view! { <button on:click=move |_| with(|runtime| {
            let app = runtime.state.get_untracked();
            if incoming(&app).is_some_and(|(_, current)| Arc::ptr_eq(current, &detail))
                && let Some(editor) = runtime.editor
                && bridge::focus_span(editor, &app.inputs.source, span.start.into(), span.end.into()).is_ok()
            {
                runtime.context.comparison_origin.set(Arc::downgrade(&detail));
            }
        })>{label}</button> }
    };
    let mut buttons = vec![button(
        format!("Inspect baseline action {name}"),
        declaration,
    )];
    if let Some(guard) = site.guard {
        buttons.push(button(format!("Inspect baseline guard for {name}"), guard));
    }
    for (variable, span) in site.writes.iter().take(8) {
        buttons.push(button(format!("Inspect assignment to {variable}"), *span));
    }
    Some(view! {
        <div id="comparison-source">
            <div class="step-navigation">{buttons}</div>
            {(!site.writes.is_empty()).then_some("These assignments belong to the baseline action. An assignment can leave a value unchanged.")}
            {(site.writes.len()>8).then_some(" Open the action to see the remaining assignments.")}
        </div>
    })
}

pub(super) fn occurrences(site: Arc<Transition>, state: RwSignal<AppState>) -> impl IntoView {
    let app = state.get();
    if app.contrast_trace("baseline").is_some() {
        let mut links = Vec::new();
        if let Some((name, call)) = blocked(&app)
            && name == site.name
            && let Some(response) = app.response.clone()
        {
            links.push(
                view! {
                    <button on:click=move |_| {
                        if state.with_untracked(|app| current_block(app, &response)) {
                            focus("contrast-blocked");
                        }
                    }>{format!("Back to blocked call {call}")}</button>
                }
                .into_any(),
            );
        }
        if let Some((name, detail)) = incoming(&app)
            && name == site.name
        {
            // Alt+Enter follows the first button. A blocked call and a later
            // baseline assignment can belong to the same action declaration.
            let from_detail = expect_context::<Context>()
                .comparison_origin
                .with(|origin| origin.ptr_eq(&Arc::downgrade(detail)));
            let detail = detail.clone();
            links.push(view! {
                <button on:click=move |_| {
                    if state.with_untracked(|app| incoming(app).is_some_and(|(_, current)| Arc::ptr_eq(current, &detail))) {
                        focus("contrast-state-detail");
                    }
                }>{format!("Back to comparison state {}",app.selected_step)}</button>
            }.into_any());
            if from_detail {
                links.reverse();
            }
        }
        if links.is_empty() {
            links.push(view! {<span>"Select a comparison state reached by this action to follow it back."</span>}.into_any());
        }
        return links.into_any();
    }
    let Some(steps) = steps(&app) else {
        return view! {<span>"Run a check or replay to follow this action in a witness."</span>}
            .into_any();
    };
    let mut previous = None;
    let mut current = None;
    let mut next = None;
    for (index, step) in steps.iter().enumerate() {
        if step["action"] != site.name {
            continue;
        }
        let number = index + 1;
        match number.cmp(&app.selected_step) {
            std::cmp::Ordering::Less => previous = Some(number),
            std::cmp::Ordering::Equal => current = Some(number),
            std::cmp::Ordering::Greater => {
                next = Some(number);
                break;
            }
        }
    }
    if previous.is_none() && current.is_none() && next.is_none() {
        return view! {<span>"This action does not occur in the displayed witness."</span>}
            .into_any();
    }
    let links=[("Back to",current),("Previous call at",previous),("Next call at",next)]
        .into_iter().filter_map(|(title,step)|{
            let step=step?;
            let name=site.name.clone();
            let response=app.response.clone()?;
            Some(view!{<button on:click=move |_|jump(state,response.clone(),&name,step)>{format!("{title} step {step}")}</button>})
        }).collect_view();
    view! {<span>{format!("{} in this witness",site.name)}</span>{links}}.into_any()
}
