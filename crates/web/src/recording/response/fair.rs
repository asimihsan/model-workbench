//! Explore fair futures from a selected pending obligation.

mod replay;

use std::sync::Arc;

use leptos::prelude::*;
use model_workbench_protocol::recording::{
    RecordingContinuation, RecordingContinuationOutcome as Outcome, RecordingResponse,
    RecordingResponseKind,
};
use serde_json::json;

use super::{
    Acceptance, AppState, LoadedPair, ObservationResult, runtime, sha256, verify_work_charge,
};

type FairResult = Result<Arc<RecordingContinuation>, String>;

#[derive(Clone)]
struct ActiveObservation {
    pair: LoadedPair,
    slot: RwSignal<Option<(String, ObservationResult)>>,
    expected: Arc<RecordingResponse>,
}

impl ActiveObservation {
    fn is_current(&self) -> bool {
        self.pair.is_current()
            && self
                .slot
                .try_with_untracked(|current| {
                    current.as_ref().is_some_and(|(_, value)| {
                        value
                            .as_ref()
                            .is_ok_and(|value| Arc::ptr_eq(value, &self.expected))
                    })
                })
                .unwrap_or(false)
    }
}

pub(super) fn controls(
    observed: Arc<RecordingResponse>,
    work_limit: String,
    state: RwSignal<AppState>,
    pair: LoadedPair,
    observation: RwSignal<Option<(String, ObservationResult)>>,
) -> impl IntoView + use<> {
    if observed.cutoff
        || observed
            .obligations
            .iter()
            .all(|entry| entry.responded_at.is_some())
    {
        return ().into_any();
    }
    let result = RwSignal::new(None::<FairResult>);
    let active = ActiveObservation {
        pair,
        slot: observation,
        expected: Arc::clone(&observed),
    };
    let choices = observed.obligations.iter().filter(|entry| entry.responded_at.is_none()).map(|entry| {
        let trigger = entry.triggered_at;
        let expected = Arc::clone(&observed);
        let choice = active.clone();
        let work_limit = work_limit.clone();
        view! {
            <li><button disabled=move || state.with(|current| current.busy)
                on:click=move |_| {
                    let snapshot = state.get_untracked();
                    if snapshot.busy || snapshot.inputs.work_limit != work_limit || !choice.is_current() {
                        return;
                    }
                    let Some(report) = pair.report.with_untracked(|slot| slot.content.clone().and_then(Result::ok))
                    else { return };
                    if sha256(report.as_bytes()) != expected.recording_report_sha256
                        || sha256(snapshot.inputs.source.as_bytes()) != expected.source_sha256
                    {
                        return;
                    }
                    let work_limit = work_limit.clone();
                    let request = json!({
                        "operation": "recording_continuation", "source": snapshot.inputs.source,
                        "recording_report": report.as_ref(), "property": expected.property,
                        "grounding": expected.grounding, "trigger": trigger, "work_limit": work_limit,
                    });
                    let expected = Arc::clone(&expected);
                    let choice = choice.clone();
                    result.set(None);
                    runtime::investigate_recording(
                        request, "recording_continuation", "Checking fair futures of the modeled path…",
                        move |response: Result<RecordingContinuation, String>| {
                            if !choice.is_current() {
                                return Acceptance::Obsolete;
                            }
                            let checked = response.and_then(|future| {
                                verify_work_charge(&work_limit, &[future.setup_work, future.continuation_work])?;
                                if future.kind == RecordingResponseKind::RecordingContinuation
                                    && future.recording_report_sha256 == expected.recording_report_sha256
                                    && future.source_sha256 == expected.source_sha256
                                    && future.scenario == expected.scenario && future.path_property == expected.path_property
                                    && future.property == expected.property && future.trigger == trigger
                                    && Some(&future.grounding) == expected.grounding.as_ref()
                                    && !matches!(future.outcome, Outcome::NotYetTriggered | Outcome::Discharged)
                                {
                                    Ok(Arc::new(future))
                                } else {
                                    Err("The Worker returned evidence for a different continuation.".into())
                                }
                            });
                            let status = match &checked {
                                Ok(future) if matches!(future.outcome, Outcome::Cutoff) => Acceptance::Cutoff,
                                Ok(_) => Acceptance::Complete,
                                Err(_) => Acceptance::Invalid,
                            };
                            result.set(Some(checked));
                            status
                        },
                    );
                }>{format!("Check fair futures for the trigger at state {trigger}")}</button></li>
        }
    }).collect_view();
    view! {
        <div class="continuation">
            <p>"These alternatives start at the end of the saved model path and use the recorded scenario’s fairness assumptions."</p>
            <ul>{choices}</ul>
            {move || result.get().map(|value| match value {
                Ok(future) => display(future, state, active.clone(), result).into_any(),
                Err(error) => view! { <p id="recording-fair-result" role="status">{error}</p> }.into_any(),
            })}
        </div>
    }.into_any()
}

fn display(
    future: Arc<RecordingContinuation>,
    state: RwSignal<AppState>,
    active: ActiveObservation,
    result: RwSignal<Option<FairResult>>,
) -> impl IntoView + use<> {
    let label = match &future.outcome {
        Outcome::NotYetTriggered | Outcome::Discharged => {
            "The selected obligation is no longer pending."
        }
        Outcome::NoFairFailure => "No fair continuation leaves the selected obligation pending.",
        Outcome::FairFailure { .. } => {
            "A fair modeled continuation can leave this obligation pending forever."
        }
        Outcome::Cutoff => "The fair continuation check reached its work limit.",
    };
    let trigger = future.trigger;
    let actions = matches!(future.outcome, Outcome::FairFailure { .. })
        .then(|| replay::actions(future, state, active, result));
    view! {
        <div id="recording-fair-result" role="status">
            <p>{format!("Trigger at state {trigger}. {label}")}</p>
            {actions}
        </div>
    }
}
