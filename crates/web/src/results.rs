//! Semantic results remain separate from browser transport status.
mod fairness;
mod outcome;
pub(crate) use outcome::CheckOutcome;

use crate::{
    continuation::Continuations,
    contrast::ContrastResults,
    guide::selected_guide,
    runtime,
    state::{AppState, format_value},
};
use leptos::prelude::*;
use serde_json::Value;
use std::sync::Arc;
#[derive(Clone)]
struct Report(Arc<Value>);
impl std::ops::Deref for Report {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.0["report"]
    }
}

#[component]
pub(crate) fn Bindings(values: Value) -> impl IntoView {
    let entries = values.as_array().cloned().unwrap_or_default();
    view! { <dl class="bindings">{entries.into_iter().map(|binding| view! { <dt>{binding["name"].as_str().unwrap_or("?").to_owned()}</dt><dd>{format_value(&binding["value"])}</dd> }).collect_view()}</dl> }
}

#[component]
pub(crate) fn ReturnWitness(state: RwSignal<AppState>) -> impl IntoView {
    let restore = move |_| {
        if state.try_update(AppState::restore_witness) == Some(true) {
            request_animation_frame(move || runtime::editor::focus("selected-step"));
        }
    };
    view! {
        {move || state.with(|s| s.return_step()).map(|step| view! {
            <button id="return-witness" disabled=move || state.with(|s| s.busy)
                on:click=restore>{format!("Back to original witness · step {step}")}</button>
        })}
    }
}

#[component]
pub(crate) fn Results(state: RwSignal<AppState>) -> impl IntoView {
    // The comparison may temporarily replace Witness. Keep one disclosure
    // preference without retaining a second execution or its model.
    let disclosure = StoredValue::new(None::<Disclosure>);
    view! { {move || {
        let current=state.get();
        let Some(response)=current.response.clone() else {
            return view! { <div class="result-empty"><h2>"Evidence appears here"</h2><p>"A check reports its scope, verdict, and work. Behavioral checks can return a replayable witness. Arrangement checks can return a configuration."</p><p>"Start with a bundled example, or open your own .model file."</p></div> }.into_any();
        };
        let stale=current.stale();
        if response["ok"] != true {
            let error=&response["error"];
            return view! { <div class="result-body"><div class="panel-heading"><h2>"Engine diagnostic"</h2></div>{stale.then(||view!{<p class="stale">"Earlier inputs — this diagnostic is stale."</p>})}<p class="error-kind">{error["kind"].as_str().unwrap_or("error").to_owned()}</p><p id="engine-error">{error["message"].as_str().unwrap_or("Unknown diagnostic").to_owned()}</p>{error["span"].is_object().then(||view!{<p class="muted">{format!("Source bytes {}–{}",error["span"]["start"],error["span"]["end"])}</p>})}</div> }.into_any();
        }
        if response["report"]["kind"] == "contrast" {
            return view! { <ContrastResults response=response stale=stale state=state /> }.into_any();
        }
        let report=Report(response.clone());
        let replay=report["kind"]=="replay";
        let outcome=CheckOutcome::read(&report);
        let replayed_violation = replay && !report["lasso"].is_null();
        let (verdict, readable) = if replayed_violation {
            ("valid_replay".to_owned(), "Violation found · Replay validated")
        } else if replay {
            ("valid_replay".to_owned(), "Replay validated")
        } else if let (Some(outcome), Some(verdict)) = (outcome, report["outcome"].as_str()) {
            (verdict.to_owned(), outcome.label())
        } else {
            return view! { <div class="result-body">
                <h2>"Unrecognized verification result"</h2>
                <p>"This browser cannot interpret the result as verification evidence."</p>
            </div> }.into_any();
        };
        let interpretation = if replay && stale {
            "This replay was validated for earlier inputs. Replay it again before using the displayed evidence.".to_owned()
        } else if replay {
            "Replay validates the recorded selection, saved configuration, initial state and named steps against the model source used for replay. It checks the recorded witness obligation within that finite scope. Use a separate check to explore other executions.".to_owned()
        } else if stale {
            "This result belongs to earlier inputs. The guide now describes your current selection; run it again before drawing a conclusion from the displayed evidence.".to_owned()
        } else if report["verification"]["selected"] == "owned" {
            match outcome {
                Some(CheckOutcome::Holds) => "No legal configuration in this scope violates the invariant.",
                Some(CheckOutcome::InstanceNotFound) => "No legal configuration in this scope satisfies the requested predicate.",
                Some(CheckOutcome::Violation) => "The displayed configuration violates the invariant. Inspect its bindings to see why.",
                Some(CheckOutcome::InstanceFound) => "The displayed configuration satisfies the predicate. Other configurations may give different answers.",
                Some(CheckOutcome::Cutoff) => "The solver did not finish verification. The question remains open.",
                _ => "Read the solver evidence before drawing a conclusion about this design.",
            }.to_owned()
        } else if let (Some(guide), Some(outcome)) = (selected_guide(&current), outcome) {
            match outcome {
                CheckOutcome::Cutoff => guide.outcomes.cutoff,
                CheckOutcome::Violation | CheckOutcome::Found | CheckOutcome::InstanceFound => guide.outcomes.found,
                CheckOutcome::Holds | CheckOutcome::Unreachable | CheckOutcome::InstanceNotFound => guide.outcomes.exhausted,
                CheckOutcome::NoAdmissibleConfiguration | CheckOutcome::Unsupported => report["verification"]["evidence"].as_str().unwrap_or("").into(),
            }
        } else {
            "Interpret this result against the selected finite scope, model facts and scheduling assumptions. A witness establishes a bounded example; an incomplete search cannot settle the question.".to_owned()
        };
        let stats=report["stats"].clone();
        let solver=report["verification"]["solver"].as_str().map(str::to_owned);
        let solver_reason=report["verification"]["reason"].as_str().unwrap_or("").to_owned();
        let verification=report["verification"]["evidence"].as_str().map(str::to_owned);
        let count_label = match report["coverage"].as_str() {
            Some("projected" | "representatives") => "Admissible representatives",
            _ => "Admissible instances",
        };
        let show_generation=!replay && (report["verification"].is_null() || report["engine"].is_string());
        let scope=report["selection"]["scope"].as_object().cloned().unwrap_or_default();
        let bindings=report["instance"]["bindings"].clone();
        let property = report["selection"]["property"].as_str().unwrap_or("");
        let interpretation = if !stale && !replay && matches!(outcome, Some(CheckOutcome::Cutoff)) && !property.is_empty() {
            format!("{property} remains unresolved at this limit. {interpretation}")
        } else {
            interpretation
        };
        let query = match report["selection"]["scenario"].as_str() {
            Some(scenario) => format!("{property} in {scenario}"),
            None => property.to_owned(),
        };
        view! { <div class="result-body">
            <div class="panel-heading"><h2>"Result"</h2><span class="query-kind">{query}</span></div>
            {stale.then(||view!{<p class="stale" id="stale-result">"Earlier inputs — run again before using this evidence."</p>})}
            {(!current.checked_settings.is_empty()).then(||view!{
                <p id="checked-settings">"Source settings at check time · "{current.checked_settings.to_string()}</p>
            })}
            <p id="verdict" class=if replayed_violation {"verdict violation".to_owned()} else {format!("verdict {verdict}")} data-outcome=verdict>{readable}</p>
            {report["expectation_note"].as_str().filter(|_|!stale && !replay && current.inputs.solver.is_some() && current.inputs.pin.is_none()).map(|note|view!{
                <p id="query-expectation">{note.to_owned()}</p>
            })}
            {(!stale && !report["witness"].is_null()).then(||view! {
                <button on:click=move |_|runtime::editor::focus("witness-heading")>"View witness"</button>
            })}
            <p id="evidence-interpretation" class="evidence-interpretation">{interpretation}</p>
            {current.passing_query("invariant").then(||view!{
                <p>"Did the invariant exercise its conditions? "<a href="#branch-coverage-heading">"Inspect branch coverage"</a></p>
            })}
            {current.shows_failure_exercise().then(||view!{
                <p class="evidence-interpretation">"A passing progress check can leave a fault unexercised while a response is owed. "
                    <a href="#branch-coverage-heading">"Inspect response coverage"</a>" or try a worked example. "
                    <a href="../docs/how-to/#check-an-early-drop-in-the-browser" target="_blank" rel="noopener">
                        "Check whether a fault can happen before completion"
                    </a>
                </p>
            })}
            {solver.map(|solver|view!{<p id="selected-solver" class="coverage">{format!("Method · {solver} · {solver_reason}")}</p>})}
            {verification.map(|verification|view!{<p id="solver-evidence">{verification}</p>})}
            {show_generation.then(||view!{<p class="coverage">{format!("Generation: {} · Coverage: {}",report["engine"].as_str().unwrap_or("?"),report["coverage"].as_str().unwrap_or("?"))}</p>})}
            <dl class="stats"><dt>"Work"</dt><dd id="stat-work">{if replay{statistic(&report["work"])}else{statistic(&stats["work"])}}</dd>
                {show_generation.then(||view!{<dt>"States"</dt><dd id="stat-states">{statistic(&stats["states"])}</dd><dt>"Named edges"</dt><dd>{statistic(&stats["named_edges"])}</dd><dt>{count_label}</dt><dd id="stat-admissible">{statistic(&stats["admissible_instances"])}</dd>})}
            </dl>
            <details class="scope"><summary>"Finite scope"</summary><dl>{scope.into_iter().map(|(name,atoms)|view!{<dt>{name}</dt><dd>{atoms.as_array().map(|a|a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default()}</dd>}).collect_view()}</dl></details>
            {bindings.is_array().then(||view!{<details class="configuration-inspector" open><summary>"Configuration values"</summary><Bindings values=bindings /></details>})}
            {(!stale && !report["witness"].is_null()).then(|| view! { <Diagram state=state /> })}
            <Witness report=report state=state disclosure=disclosure />
        </div> }.into_any()
    }} }
}

fn statistic(value: &Value) -> String {
    value
        .as_str()
        .filter(|text| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .unwrap_or("Unavailable")
        .to_owned()
}

struct Disclosure {
    response: std::sync::Weak<Value>,
    step: usize,
    open: bool,
}

#[component]
fn Witness(
    report: Report,
    state: RwSignal<AppState>,
    disclosure: StoredValue<Option<Disclosure>>,
) -> impl IntoView {
    let witness = &report["witness"];
    let empty = Vec::new();
    let steps = witness["steps"].as_array().unwrap_or(&empty);
    if witness.is_null() {
        return ().into_any();
    }
    let count = steps.len();
    let initial = witness["initial"].clone();
    let selected = state.get_untracked().selected_step.min(count);
    let current = if selected == 0 {
        initial.clone()
    } else {
        steps[selected - 1]["destination"].clone()
    };
    let previous = if selected <= 1 {
        initial
    } else {
        steps[selected - 2]["destination"].clone()
    };
    let before = previous
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some((row["name"].as_str()?, row)))
        .collect::<std::collections::BTreeMap<_, _>>();
    let changed: Vec<_> = current
        .as_array()
        .into_iter()
        .flatten()
        .filter(|binding| {
            binding["name"]
                .as_str()
                .and_then(|name| before.get(name).copied())
                != Some(*binding)
        })
        .cloned()
        .collect();
    let links = runtime::editor::trace_links(state, &changed);
    let changes = changed
        .iter()
        .map(|row| {
            let name = row["name"].as_str().unwrap_or("?");
            let old = before
                .get(name)
                .map(|old| format_value(&old["value"]))
                .unwrap_or_else(|| "unavailable".into());
            let new = format_value(&row["value"]);
            view! {<dt>{name.to_owned()}</dt><dd>{old}" → "{new}</dd>}
        })
        .collect_view();
    let caption = if selected == 0 {
        "Initial state".into()
    } else {
        format!("{}. {}", selected, action_label(&steps[selected - 1]))
    };
    let fairness = fairness::panel(&report, state);
    let positions = crate::state::loop_positions::LoopPositions::read(&report["lasso"], count);
    let response = Arc::downgrade(&report.0);
    let expand = disclosure.with_value(|saved| {
        saved
            .as_ref()
            .filter(|entry| entry.step == selected && entry.response.ptr_eq(&response))
            .map(|entry| entry.open)
            .unwrap_or_else(|| {
                selected == 0
                    || positions.is_some_and(|p| selected == p.start || selected == p.trigger)
            })
    });
    let remember = move |event| {
        let panel = event_target::<web_sys::Element>(&event);
        if panel.is_connected() {
            disclosure.set_value(Some(Disclosure {
                response: response.clone(),
                step: selected,
                open: panel.has_attribute("open"),
            }));
        }
    };
    let start = selected.saturating_sub(2);
    let end = (selected + 3).min(count + 1);
    view! { <section class="witness" aria-label="Execution witness"><h3 id="witness-heading" tabindex="-1">"Witness"</h3>
        {positions.map(|positions| {
            let trigger = positions.trigger;
            let first = positions.start;
            view! {
                <div class="lasso" id="lasso">
                    <p>{format!("Repeating execution · trigger at state {trigger} · loop starts at state {first}")}</p>
                    <div class="step-navigation loop-jumps">
                        {(first != trigger).then(|| view! {
                            <button disabled=selected==trigger on:click=move |_| runtime::select_step(trigger)>
                                "Go to trigger"
                            </button>
                        })}
                        <button disabled=selected==first on:click=move |_| runtime::select_step(first)>
                            "Go to loop start"
                        </button>
                    </div>
                </div>
            }
        })}
        {fairness}
        <div class="step-navigation"><button disabled=selected==0 on:click=move |_|runtime::select_step(selected.saturating_sub(1))>"Previous"</button><label>"State"<input id="step-index" type="number" min="0" max=count.to_string() prop:value=selected.to_string() on:change=move |event|{if let Ok(index)=event_target_value(&event).parse::<usize>(){runtime::select_step(index.min(count));}} /></label><span>{format!("of {count}")}</span><button disabled=selected==count on:click=move |_|runtime::select_step((selected+1).min(count))>"Next"</button></div>
        <ol class="step-list" start=start.to_string()>{(start..end).map(|index|{let label=if index==0{"Initial".into()}else{action_label(&steps[index-1])};view!{<li><button class:active=index==selected on:click=move |_|runtime::select_step(index)>{format!("{index}. {label}")}</button></li>}}).collect_view()}</ol>
        <h4 id="selected-step" tabindex="-1">{caption}</h4>
        {(selected>0).then(|| if changed.is_empty() {
            view!{<p class="muted">"No state values changed."</p>}.into_any()
        } else {
            view!{<p class="muted">"Changed values · before → after"</p><dl class="bindings" id="witness-changes">{changes}</dl>}.into_any()
        })}
        {links}
        <details open=expand on:toggle=remember><summary>"Full state"</summary><Bindings values=current /></details>
        <Continuations state=state />
    </section> }.into_any()
}
pub(crate) fn action_label(step: &Value) -> String {
    let args = step["arguments"]
        .as_array()
        .map(|values| {
            values
                .iter()
                .map(|arg| {
                    format!(
                        "{}={}",
                        arg["name"].as_str().unwrap_or("?"),
                        format_value(&arg["value"])
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    format!("{}({args})", step["action"].as_str().unwrap_or("?"))
}

#[component]
fn Diagram(state: RwSignal<AppState>) -> impl IntoView {
    let host = NodeRef::<leptos::html::Div>::new();
    let temporal = state.with_untracked(|s| {
        s.response
            .as_ref()
            .is_some_and(|r| r["report"]["lasso"].is_object())
    });
    let replay = move |operation: &'static str| {
        let Some(host) = host.get() else { return };
        state.with_untracked(|app| {
            if app.stale() || app.busy {
                return;
            }
            let trace = diagram_trace(app);
            if !trace.is_some_and(|trace| {
                crate::bridge::draw(
                    host.as_ref(),
                    &app.inputs.source,
                    &trace,
                    &app.inputs.work_limit,
                    operation,
                )
                .is_ok()
            }) && let Some(status) = host.first_element_child()
            {
                status
                    .set_text_content(Some("No matching trace is available. Run the check again."));
            }
        });
    };
    view! {
        <div class="button-row">
            <button id="replay-witness" disabled=move || state.with(|s| s.busy) on:click=move |_| replay("local_replay")>"Verify by replay"</button>
            <button id="draw-replay" disabled=move || state.with(|s| s.busy) on:click=move |_| replay("replay_diagram")>"Draw execution diagram"</button>
            {temporal.then(||view!{
                <button id="shorten-loop" disabled=move ||state.with(|s|s.busy) on:click=move |_| replay("local_shorten")>"Shorten repeated loop"</button>
            })}
        </div>
        <div class="replay-diagram" node_ref=host>
            <div role="status"></div>
            <div class="replay-controls"></div>
        </div>
    }
}

// Replaying a valid trace establishes its own semantics. A diagram beside
// a check must additionally describe the particular result on screen.
fn diagram_trace(app: &AppState) -> Option<String> {
    let report = &app.response.as_ref()?["report"];
    if report["kind"] == "replay" {
        let artifact = app.inputs.trace.as_ref()?;
        let digest = app.evidence("trace_sha256")?;
        return (artifact.source_at_load == app.inputs.source
            && crate::artifact_digest::sha256(artifact.text.as_bytes()) == digest)
            .then(|| artifact.text.as_ref().clone());
    }
    let trace = app.evidence("trace")?;
    let encoded: Value = serde_json::from_str(&trace).ok()?;
    let payload = &encoded["payload"];
    (report["kind"] == "check"
        && payload["source_sha256"] == crate::artifact_digest::sha256(app.inputs.source.as_bytes())
        && ["model", "scenario", "property"]
            .iter()
            .all(|key| payload[*key].is_string() && payload[*key] == report["selection"][*key])
        && payload["bindings"] == report["instance"]["bindings"]
        && payload["witness"] == report["witness"]
        && payload["lasso"] == report["lasso"])
        .then_some(trace)
}
