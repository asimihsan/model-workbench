//! Present finite response observations separately from the saved check result.

mod fair;

use std::sync::Arc;

use leptos::prelude::*;
use model_workbench_protocol::{
    Binding, WorkUnits,
    recording::{RecordingResponse, RecordingResponseKind},
    strict_json::binding_shapes,
};
use serde_json::json;

use super::{LoadedPair, Outcome, RecordingInvestigation};
use crate::{
    artifact_digest::sha256,
    runtime::{self, RecordingObservationAcceptance as Acceptance},
    state::AppState,
};

type ObservationResult = Result<Arc<RecordingResponse>, String>;

#[component]
pub(super) fn ResponseObservation(
    investigation: Arc<RecordingInvestigation>,
    state: RwSignal<AppState>,
    pair: LoadedPair,
) -> impl IntoView {
    let Outcome::Matched { path, .. } = &investigation.outcome else {
        return ().into_any();
    };
    let path_states = path.steps.len() + 1;
    let scenario = investigation.recording.scenario.clone();
    let choices = Memo::new(move |_| {
        state.with(|current| {
            current
                .description
                .iter()
                .flat_map(|description| &description.queries)
                .filter(|query| query.scenario == scenario && query.kind == "temporal")
                .map(|query| query.property.clone())
                .collect::<Vec<_>>()
        })
    });
    let selected = RwSignal::new(String::new());
    let grounding = RwSignal::new("[]".to_owned());
    let result = RwSignal::new(None::<(String, ObservationResult)>);
    let current_budget =
        Memo::new(move |_| state.with(|current| current.inputs.work_limit.clone()));
    view! {
        {move || {
            let names = choices.get();
            if names.is_empty() {
                return ().into_any();
            }
            let investigation = Arc::clone(&investigation);
            view! {
                <section aria-labelledby="recording-response-heading">
                    <h4 id="recording-response-heading">"Response obligations on the saved model path"</h4>
                    <p>"This follows one replayed model path. It does not assess other possible paths or prove eventual progress."</p>
                    {investigation.uses_operation_mapping.then(|| view! {
                        <p>"State positions start at zero and include the modeled states within each command."</p>
                    })}
                    <label>"Response property"
                        <select id="recording-response-property"
                            prop:value=move || selected.get()
                            on:change=move |event| {
                                selected.set(event_target_value(&event));
                                result.set(None);
                            }>
                            <option value="">"Choose a response property"</option>
                            {names.into_iter().map(|name| {
                                let label = name.clone();
                                view! { <option value=name>{label}</option> }
                            }).collect_view()}
                        </select>
                    </label>
                    <label>"Quantified bindings (JSON)"
                        <input id="recording-response-grounding" type="text"
                            spellcheck="false" prop:value=move || grounding.get()
                            on:input=move |event| {
                                grounding.set(event_target_value(&event));
                                result.set(None);
                            } />
                    </label>
                    <p>"Use [] for a response without quantified variables, or supply typed bindings for one assignment."</p>
                    <button id="recording-observe-response"
                        disabled=move || selected.with(String::is_empty) || state.with(|model| model.busy)
                        on:click=move |_| {
                            if !pair.is_current() {
                                return;
                            }
                            let snapshot = state.get_untracked();
                            if snapshot.busy || !investigation.matches_source(&snapshot.inputs.source) {
                                return;
                            }
                            let Some(report_text) = pair.report.with_untracked(|slot| slot.content.clone().and_then(Result::ok))
                            else { return };
                            let text = grounding.get_untracked();
                            let property = selected.get_untracked();
                            let work_limit = snapshot.inputs.work_limit;
                            let Some(bindings) = read_grounding(&text) else {
                                result.set(Some((work_limit, Err("Enter a JSON array of typed bindings.".into()))));
                                return;
                            };
                            let request = json!({
                                "operation": "recording_response", "source": snapshot.inputs.source,
                                "recording_report": report_text.as_ref(), "property": property,
                                "grounding": bindings, "work_limit": work_limit,
                            });
                            let report_digest = sha256(report_text.as_bytes());
                            let source_digest = investigation.recording.source_sha256.clone();
                            let scenario = investigation.recording.scenario.clone();
                            let path_property = investigation.recording.property.clone();
                            result.set(None);
                            runtime::investigate_recording(
                                request,
                                "recording_response",
                                "Replaying the model path and observing responses…",
                                move |response: Result<RecordingResponse, String>| {
                                if !pair.is_current() || selected.get_untracked() != property
                                    || grounding.get_untracked() != text
                                {
                                    return Acceptance::Obsolete;
                                }
                                let checked = response.and_then(|observation| {
                                    verify_work_charge(&work_limit, &[
                                        observation.setup_work,
                                        observation.replay_work,
                                        observation.observation_work,
                                    ])?;
                                    if observation.kind == RecordingResponseKind::RecordingResponse
                                        && observation.recording_report_sha256 == report_digest
                                        && observation.source_sha256 == source_digest
                                        && observation.scenario == scenario && observation.path_property == path_property
                                        && observation.property == property
                                        && (observation.grounding.as_ref() == Some(&bindings)
                                            || (observation.cutoff && observation.grounding.is_none()))
                                        && observation.observed_states <= path_states
                                        && (observation.cutoff || observation.observed_states == path_states)
                                        && valid_positions(&observation)
                                    {
                                        Ok(Arc::new(observation))
                                    } else {
                                        Err("The Worker returned evidence for a different observation.".into())
                                    }
                                });
                                let acceptance = match &checked {
                                    Ok(observation) if observation.cutoff => Acceptance::Cutoff,
                                    Ok(_) => Acceptance::Complete,
                                    Err(_) => Acceptance::Invalid,
                                };
                                result.set(Some((work_limit, checked)));
                                acceptance
                            });
                        }>"Observe response"</button>
                    {move || result.get().and_then(|(work_limit, observation)| {
                        (current_budget.get() == work_limit).then(|| match observation {
                            Ok(observation) => {
                                let summary = display(&observation);
                                let futures = fair::controls(observation, work_limit, state, pair, result);
                                view! { {summary}{futures} }.into_any()
                            },
                            Err(error) => view! { <p id="recording-response-result" role="status">{error}</p> }.into_any(),
                        })
                    })}
                </section>
            }.into_any()
        }}
    }.into_any()
}

fn verify_work_charge(limit: &str, charges: &[WorkUnits]) -> Result<(), String> {
    limit
        .parse::<u64>()
        .ok()
        .filter(|value| value.to_string() == limit)
        .and_then(|limit| {
            charges
                .iter()
                .try_fold(limit, |remaining, work| remaining.checked_sub(work.0))
        })
        .map(|_| ())
        .ok_or_else(|| "The Worker reported work outside the requested limit.".into())
}

fn read_grounding(text: &str) -> Option<Vec<Binding>> {
    let model_workbench_protocol::strict_json::Strict(value) =
        serde_json::from_str::<model_workbench_protocol::strict_json::Strict>(text).ok()?;
    if !binding_shapes(&value) {
        return None;
    }
    serde_json::from_value::<Vec<Binding>>(value).ok()
}

fn valid_positions(observation: &RecordingResponse) -> bool {
    if observation.grounding.is_none() && observation.observed_states != 0 {
        return false;
    }
    observation.obligations.iter().all(|obligation| {
        obligation.triggered_at < observation.observed_states
            && obligation.responded_at.is_none_or(|response| {
                (obligation.triggered_at..observation.observed_states).contains(&response)
            })
    }) && observation
        .obligations
        .windows(2)
        .all(|pair| pair[0].triggered_at < pair[1].triggered_at)
}

fn display(observation: &RecordingResponse) -> impl IntoView + use<> {
    let heading = if observation.cutoff {
        format!(
            "Work limit reached after observing {} states.",
            observation.observed_states
        )
    } else {
        format!(
            "Observed {} states on the replayed path.",
            observation.observed_states
        )
    };
    let entries = observation
        .obligations
        .iter()
        .map(|obligation| {
            let text = match obligation.responded_at {
                Some(response) => format!(
                    "Triggered at state {}. Discharged at state {response}.",
                    obligation.triggered_at
                ),
                None => format!(
                    "Triggered at state {}. Pending at the last observed state.",
                    obligation.triggered_at
                ),
            };
            view! { <li>{text}</li> }
        })
        .collect_view();
    let empty = observation.obligations.is_empty();
    view! {
        <div id="recording-response-result" role="status">
            <p>{heading}</p>
            {if empty {
                view! { <p>"No obligation triggered in the observed states."</p> }.into_any()
            } else {
                view! { <ul>{entries}</ul> }.into_any()
            }}
        </div>
    }
}
