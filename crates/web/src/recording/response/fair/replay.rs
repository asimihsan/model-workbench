//! Replay an exported hypothetical trace without changing the saved recording.

use std::sync::Arc;

use leptos::prelude::*;
use model_workbench_protocol::{
    Instance, Lasso, SelectionInfo, Witness, WorkUnits,
    recording::{SavedRecordingCheck, operations::OperationRecordingOutcome},
};
use serde::Deserialize;
use serde_json::json;

use super::{
    Acceptance, ActiveObservation, AppState, FairResult, Outcome, RecordingContinuation, runtime,
    sha256, verify_work_charge,
};
use crate::bridge;

#[derive(Deserialize)]
struct Replay {
    kind: String,
    selection: SelectionInfo,
    instance: Instance,
    witness: Witness,
    lasso: Option<Lasso>,
    work: WorkUnits,
}

pub(super) fn actions(
    future: Arc<RecordingContinuation>,
    state: RwSignal<AppState>,
    active: ActiveObservation,
    latest: RwSignal<Option<FairResult>>,
) -> impl IntoView + use<> {
    let Outcome::FairFailure { trace } = &future.outcome else {
        return ().into_any();
    };
    let download = trace.clone();
    let to_save = Arc::clone(&future);
    let save_context = active.clone();
    let replayed = RwSignal::new(None::<String>);
    let save_error = RwSignal::new(false);
    view! {
        <div class="button-row">
            <button disabled=move || state.with(|current| current.busy) on:click=move |_| {
                let snapshot = state.get_untracked();
                if snapshot.busy || !current(&active, latest, &future) {
                    return;
                }
                let Some(bytes) = active.pair.report.with_untracked(|slot| slot.content.clone().and_then(Result::ok))
                else { return };
                if sha256(bytes.as_bytes()) != future.recording_report_sha256
                    || sha256(snapshot.inputs.source.as_bytes()) != future.source_sha256
                {
                    return;
                }
                let Ok(recorded) = SavedRecordingCheck::decode(bytes.as_bytes()) else { return };
                let OperationRecordingOutcome::Matched { path, .. } = recorded.result else { return };
                let Outcome::FairFailure { trace } = &future.outcome else { return };
                let work_limit = snapshot.inputs.work_limit;
                let request = json!({
                    "operation": "replay", "source": snapshot.inputs.source,
                    "trace": trace, "work_limit": work_limit,
                });
                let future = Arc::clone(&future);
                let active = active.clone();
                replayed.set(None);
                runtime::investigate_recording(request, "recording_fair_replay", "Replaying the modeled fair failure…",
                    move |response: Result<Replay, String>| {
                        if !current(&active, latest, &future) {
                            return Acceptance::Obsolete;
                        }
                        let outcome = response.and_then(|replay| {
                            verify_work_charge(&work_limit, &[replay.work])?;
                            if replay.kind != "replay"
                                || replay.instance != recorded.instance
                                || replay.selection.scenario != future.scenario
                                || replay.selection.property != future.property
                                || replay.witness.initial != path.initial
                                || !replay.witness.steps.starts_with(&path.steps)
                                || replay.lasso.as_ref().is_none_or(|lasso| {
                                    lasso.trigger as usize != future.trigger
                                        || lasso.grounding != future.grounding
                                        || !(path.steps.len()..replay.witness.steps.len())
                                            .contains(&(lasso.loop_start as usize))
                                })
                            {
                                return Err("The replay does not match the modeled failure.".into());
                            }
                            Ok(format!("Modeled failure replay verified · {} steps", replay.witness.steps.len()))
                        });
                        let acceptance = if outcome.is_ok() { Acceptance::Complete } else { Acceptance::Invalid };
                        replayed.set(Some(outcome.unwrap_or_else(|error| error)));
                        acceptance
                    }
                );
            }>"Replay modeled failure"</button>
            <button on:click=move |_| {
                if current(&save_context, latest, &to_save) {
                    save_error.set(bridge::download("modeled-fair-failure.json", &download).is_err());
                }
            }>
                "Save modeled failure trace"
            </button>
        </div>
        {move || replayed.get().map(|text| view! { <p id="recording-fair-replay-result">{text}</p> })}
        {move || save_error.get().then(|| view! { <p>"Could not save the modeled failure trace."</p> })}
    }.into_any()
}

fn current(
    active: &ActiveObservation,
    latest: RwSignal<Option<FairResult>>,
    expected: &Arc<RecordingContinuation>,
) -> bool {
    active.is_current()
        && latest
            .try_with_untracked(|current| {
                current.as_ref().is_some_and(|value| {
                    value
                        .as_ref()
                        .is_ok_and(|value| Arc::ptr_eq(value, expected))
                })
            })
            .unwrap_or(false)
}
