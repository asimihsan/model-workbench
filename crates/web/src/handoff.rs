//! A guided investigation using the ordinary selects, worker and evidence panel.
use crate::{runtime, state::AppState};
use leptos::prelude::*;

#[derive(Clone, Copy)]
struct Question {
    title: &'static str,
    scenario: &'static str,
    property: &'static str,
    prediction: &'static str,
    inspect: &'static str,
}

const QUESTIONS: [Question; 6] = [
    Question {
        title: "Read a snapshot",
        scenario: "Safe",
        property: "GrantAloneIsNotFence",
        prediction: "Can Bob hold the lease while storage shows Alice’s value?",
        inspect: "Inspect the final state. Could the same values arise if Alice wrote before the grant? Which event order does the predicate require?",
    },
    Question {
        title: "Check the delivery",
        scenario: "Safe",
        property: "GrantBlocksFirstOldWrite",
        prediction: "Does granting Bob the lease immediately block Alice’s first write?",
        inspect: "Compare the last two states. Before delivery, check lease and acknowledged. What happens to applied? Choose Verify by replay to check the recorded order.",
    },
    Question {
        title: "Keep the fence",
        scenario: "Safe",
        property: "NoStaleWrites",
        prediction: "Once storage acknowledges Two, can it still apply Alice’s older token after restart?",
        inspect: "Compare the event that starts this guarantee with the grant. Read the restart action. Which value does storage retain?",
    },
    Question {
        title: "Let Bob write",
        scenario: "Safe",
        property: "NewOwnerWrote",
        prediction: "Could this policy be safe simply because Bob can never write?",
        inspect: "Find deliver(c=Bob). Open Full state just before delivery. Was Two already acknowledged? The final state alone leaves the order open. Does one successful write prove eventual delivery?",
    },
    Question {
        title: "Ignore the fence",
        scenario: "LeaseOnly",
        property: "NoStaleWrites",
        prediction: "What if storage acknowledges Two but accepts writes without checking tokens?",
        inspect: "Compare applied and acknowledged after delivery. Which rule would have prevented this write?",
    },
    Question {
        title: "Forget on restart",
        scenario: "VolatileFence",
        property: "NoStaleWrites",
        prediction: "Can checking tokens protect Bob if the resource forgets its fence on restart?",
        inspect: "Find restart in the witness. Compare stored and acknowledged on each side. Which value does the next delivery consult?",
    },
];

fn guide_link() -> bool {
    document().url().is_ok_and(|url| {
        url.split_once('#')
            .is_some_and(|(_, fragment)| fragment == "handoff-guide")
    })
}

pub(crate) fn requested(example: &str) -> bool {
    example == "fencing" && guide_link()
}

pub(crate) fn first_property() -> &'static str {
    QUESTIONS[0].property
}

pub(crate) fn open_initial() {
    use wasm_bindgen::JsCast;
    request_animation_frame(|| {
        if guide_link()
            && let Some(panel) = document().get_element_by_id("handoff-guide")
        {
            let _ = panel.set_attribute("open", "");
            if let Some(element) = panel.dyn_ref::<web_sys::HtmlElement>()
                && document().active_element() == document().body().map(Into::into)
            {
                let _ = element.focus();
                panel.scroll_into_view();
            }
        }
    });
}

fn selected(app: &AppState, question: Question) -> bool {
    app.inputs.scenario == question.scenario && app.inputs.property == question.property
}

fn prompt(app: &AppState) -> String {
    if app.inputs.pin.is_some() {
        return "A pin restricts the investigation. Clear it under Configuration and traces to explore the full scenario.".into();
    }
    let Some(question) = QUESTIONS.iter().find(|q| selected(app, **q)) else {
        return "Choose a question to set the scenario and property. You can close this guide and keep exploring.".into();
    };
    if app.busy {
        return "Waiting for the worker. Use Cancel to stop the current operation.".into();
    }
    if app.stale() {
        return question.prediction.into();
    }
    let Some(response) = &app.response else {
        return question.prediction.into();
    };
    if response["ok"] != true {
        return "Read the diagnostic in Results before drawing a conclusion.".into();
    }
    let report = &response["report"];
    if report["kind"] != "check"
        || report["selection"]["scenario"] != question.scenario
        || report["selection"]["property"] != question.property
    {
        return question.prediction.into();
    }
    match report["outcome"].as_str() {
        Some("cutoff") => {
            "The check stopped early. The question remains open. Review the work limit under Advanced search options.".into()
        }
        Some("holds") if question.property == "NoStaleWrites" && question.scenario == "Safe" => {
            format!("Holds. {}", question.inspect)
        }
        Some("found") if report["witness"].is_object() => format!("Found. {}", question.inspect),
        Some("violation") if report["witness"].is_object() => format!("Violation. {}", question.inspect),
        _ => {
            "Inspect the result and scope before continuing. The usual example may no longer apply.".into()
        }
    }
}

#[component]
pub(crate) fn Handoff(state: RwSignal<AppState>) -> impl IntoView {
    view! {
        <Show when=move || state.with(|s| s.example_id == "fencing")>
            <details id="handoff-guide" tabindex="-1">
                <summary>"Guided investigation · When is a new lease safe?"</summary>
                <div class="handoff-grid">
                    <div>
                        <p>"Alice has token One. Bob gets Two. Choose a question, predict the answer, then run the check."</p>
                        <div role="group" aria-label="Fencing questions" class="handoff-choices">
                            {QUESTIONS.into_iter().enumerate().map(|(i,q)| view! {
                                <button aria-pressed=move || state.with(|s| selected(s,q)).to_string()
                                    disabled=move || state.with(|s| s.busy || s.description.is_none())
                                    on:click=move |_| {
                                        if !state.with_untracked(|s| selected(s,q)) {
                                            runtime::change_input(move |s| {
                                                s.select_scenario(q.scenario.into());
                                                s.inputs.property = q.property.into();
                                            },false);
                                        }
                                    }>{format!("{}. {}", i+1, q.title)}</button>
                            }).collect_view()}
                        </div>
                    </div>
                    <div class="handoff-prompt">
                        <strong>{move || state.with(|s| format!("{} · {}",s.inputs.scenario,s.inputs.property))}</strong>
                        <p role="status">{move || state.with(prompt)}</p>
                        <div class="button-row">
                            <button id="guide-run" class="primary"
                                aria-disabled=move || state.with(|s| s.busy.then_some("true"))
                                disabled=move || state.with(|s| s.description.is_none() || s.inputs.pin.is_some() || !QUESTIONS.iter().any(|q| selected(s,*q)))
                                on:click=move |_| { if !state.with_untracked(|s| s.busy) { runtime::run_operation("check"); } }>"Run this check"</button>
                            <a href="#check-evidence">"View evidence"</a>
                            <a href="../docs/fencing/#investigate-the-handoff">"Back to the lesson"</a>
                        </div>
                    </div>
                </div>
            </details>
        </Show>
    }
}
