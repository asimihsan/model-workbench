//! Inspect saved recording checks independently of the active model query.

use std::sync::Arc;

use leptos::prelude::*;
use model_workbench_protocol::recording::{
    RECORDING_BYTE_LIMIT as RECORDING_LIMIT, RECORDING_CHECK_BYTE_LIMIT as REPORT_LIMIT,
};
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::{
    bridge,
    recording_report::{Field, Outcome, RecordingInvestigation, Stop},
    state::AppState,
};

#[derive(Clone, Default)]
struct FileSlot {
    ticket: u64,
    content: Option<Result<Arc<str>, String>>,
}

fn load(file: web_sys::File, limit: usize, slot: RwSignal<FileSlot>) {
    let ticket = slot.with_untracked(|current| {
        current
            .ticket
            .checked_add(1)
            .expect("recording import sequence exhausted")
    });
    slot.set(FileSlot {
        ticket,
        content: None,
    });
    spawn_local(async move {
        let read = async {
            if file.size() > limit as f64 {
                return Err(format!("The file exceeds the {limit}-byte limit."));
            }
            let buffer = JsFuture::from(file.array_buffer())
                .await
                .map_err(|_| "Could not read the local file.")?;
            let bytes = js_sys::Uint8Array::new(&buffer);
            if bytes.length() as usize > limit {
                return Err(format!("The decoded file exceeds the {limit}-byte limit."));
            }
            let text = String::from_utf8(bytes.to_vec())
                .map_err(|_| "The local file is not valid UTF-8.")?;
            Ok(Arc::<str>::from(text))
        }
        .await;
        let _ = slot.try_maybe_update(|current| {
            if current.ticket != ticket {
                return (false, ());
            }
            current.content = Some(read);
            (true, ())
        });
    });
}

#[component]
pub(crate) fn RecordingPanel(state: RwSignal<AppState>) -> impl IntoView {
    let recording = RwSignal::new(FileSlot::default());
    let report = RwSignal::new(FileSlot::default());
    let position = RwSignal::new(0usize);
    let download_error = RwSignal::new(None::<String>);
    let source = Memo::new(move |_| state.with(|s| s.inputs.source.clone()));
    let investigation = RwSignal::new(None::<Result<Arc<RecordingInvestigation>, String>>);
    Effect::new(move |_| {
        let recording = recording.with(|slot| slot.content.clone());
        let report = report.with(|slot| slot.content.clone());
        let source = source.get();
        let result = match (recording, report) {
            (Some(Ok(recording)), Some(Ok(report))) => {
                Some(RecordingInvestigation::read(&source, &recording, &report).map(Arc::new))
            }
            (Some(Err(error)), _) | (_, Some(Err(error))) => Some(Err(error)),
            _ => None,
        };
        let start = result
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .map_or(0, |result| outcome_step(&result.outcome));
        position.set(start);
        download_error.set(None);
        investigation.set(result);
    });
    view! {
        <section class="artifacts" aria-labelledby="recording-heading">
            <div class="artifact-intro">
                <h2 id="recording-heading">"Implementation recording"</h2>
                <p>"Inspect a normalized recording and the matching check report saved by the CLI."</p>
            </div>
            <div class="button-row">
                <label class="file-button">
                    "Open recording"
                    <input id="conformance-recording-file" type="file" accept=".json,application/json"
                        on:change=move |ev| {
                            let input=event_target::<web_sys::HtmlInputElement>(&ev);
                            if let Some(file) = input.files().and_then(|files| files.get(0)) {
                                load(file, RECORDING_LIMIT, recording);
                            }
                            input.set_value("");
                        } />
                </label>
                <label class="file-button">
                    "Open recording check report"
                    <input id="recording-check-file" type="file" accept=".json,application/json"
                        on:change=move |ev| {
                            let input=event_target::<web_sys::HtmlInputElement>(&ev);
                            if let Some(file) = input.files().and_then(|files| files.get(0)) {
                                load(file, REPORT_LIMIT, report);
                            }
                            input.set_value("");
                        } />
                </label>
            </div>
            {move || match investigation.get() {
                Some(Ok(investigation)) if investigation.matches_source(&source.get()) =>
                    show_recording(investigation, position, download_error).into_any(),
                Some(Ok(_)) => view! { <p role="status">"The editor source has changed."</p> }.into_any(),
                Some(Err(message)) => view! { <p role="status">{message}</p> }.into_any(),
                None => ().into_any(),
            }}
        </section>
    }
}

fn outcome_step(outcome: &Outcome) -> usize {
    match outcome {
        Outcome::Matched { .. } => 0,
        Outcome::Mismatch { step, .. } | Outcome::Unresolved { step, .. } => *step,
    }
}

fn display_fields(fields: &[Field]) -> impl IntoView + use<> {
    let items = fields
        .iter()
        .map(|field| {
            let name = field.name.clone();
            let value = field.value.to_string();
            view! { <dt>{name}</dt><dd>{value}</dd> }
        })
        .collect_view();
    view! { <dl>{items}</dl> }
}

fn show_recording(
    investigation: Arc<RecordingInvestigation>,
    selection: RwSignal<usize>,
    download_error: RwSignal<Option<String>>,
) -> impl IntoView + use<> {
    let recording = &investigation.recording;
    let property = format!("{} in {}", recording.property, recording.scenario);
    let identity = format!(
        "Implementation {} · mapping {}",
        recording.implementation_revision, recording.mapping_revision
    );
    let mapping_digest = recording.mapping_sha256.clone();
    let label = match &investigation.outcome {
        Outcome::Matched { steps, .. } => format!("Saved check matched {steps} commands"),
        Outcome::Mismatch { step: 0, .. } => "Saved check found an initial mismatch".into(),
        Outcome::Mismatch { step, .. } => format!("Saved check found a mismatch at command {step}"),
        Outcome::Unresolved { step, reason } => {
            let reason = match reason {
                Stop::Budget => "verification limit reached",
                Stop::MissingObservation => "missing required observation",
                Stop::Interrupted => "capture interrupted",
            };
            format!("Saved check unresolved at position {step} · {reason}")
        }
    };
    let last = recording
        .steps
        .len()
        .max(outcome_step(&investigation.outcome));
    let current = selection.get().min(last);
    let observation = if current == 0 {
        view! {
            <h4>"Initial observation"</h4>
            {recording.initial.as_deref().map(display_fields)}
        }
        .into_any()
    } else if let Some(step) = recording.steps.get(current - 1) {
        let title = format!("Command {current} · {}", step.command);
        let reply = step.reply.clone().unwrap_or_else(|| "Missing reply".into());
        view! {
            <h4>{title}</h4>
            {display_fields(&step.arguments)}
            <p>{format!("Observed reply · {reply}")}</p>
            {step.destination.as_deref().map(display_fields)}
        }
        .into_any()
    } else {
        view! { <h4>"Capture ended before the next command"</h4> }.into_any()
    };
    let expected = match &investigation.outcome {
        Outcome::Mismatch {
            step,
            expected_examples,
            ..
        } if *step == current => {
            if expected_examples.is_empty() {
                view! { <p>"The saved report has no expected examples at this step."</p> }
                    .into_any()
            } else {
                let rows = expected_examples.iter().map(|example| {
                    let action = example.action.clone().unwrap_or_else(|| "Initial state".into());
                    let reply = example.reply.clone();
                    view! { <li><strong>{action}</strong>{reply.map(|reply| view! { <p>{format!("Expected reply · {reply}")}</p> })}{display_fields(&example.fields)}</li> }
                }).collect_view();
                view! { <h4>"Expected examples"</h4><ul>{rows}</ul> }.into_any()
            }
        }
        _ => ().into_any(),
    };
    let modeled = match &investigation.outcome {
        Outcome::Matched { path, .. } => {
            if current == 0 {
                view! { <h4>"Saved model path · initial state"</h4> {display_fields(&path.initial)} }.into_any()
            } else if let Some(step) = path.steps.get(current - 1) {
                view! {
                    <h4>{format!("Saved model path · {}", step.action)}</h4>
                    {display_fields(&step.arguments)}
                    {display_fields(&step.destination)}
                }
                .into_any()
            } else {
                ().into_any()
            }
        }
        _ => ().into_any(),
    };
    let exports = if let Outcome::Mismatch { step, .. } = &investigation.outcome {
        let before = Arc::clone(&investigation);
        let through = Arc::clone(&investigation);
        view! {
            <p>"Recheck a saved prefix with the same model and observation mapping. The original report applies to the full recording."</p>
            <div class="button-row">
                <button disabled=*step == 0 on:click=move |_| save_prefix(&before, true, download_error)>
                    "Save observations before mismatch"
                </button>
                <button on:click=move |_| save_prefix(&through, false, download_error)>
                    "Save observations through mismatch"
                </button>
            </div>
            {move || download_error.get().map(|error| view! { <p role="status">{error}</p> })}
        }.into_any()
    } else {
        ().into_any()
    };
    view! {
        <h3>{property}</h3>
        <p>{label}</p>
        <p title=mapping_digest>{identity}</p>
        <div class="step-navigation">
            <button disabled=current == 0 on:click=move |_| selection.set(current.saturating_sub(1))>"Previous observation"</button>
            <span>{format!("Position {current} of {last}")}</span>
            <button disabled=current == last on:click=move |_| selection.set((current + 1).min(last))>"Next observation"</button>
        </div>
        {observation}
        {modeled}
        {expected}
        {exports}
    }
}

fn save_prefix(
    investigation: &RecordingInvestigation,
    before: bool,
    error: RwSignal<Option<String>>,
) {
    let result = investigation
        .mismatch_prefix(before)
        .and_then(|(name, bytes)| {
            bridge::download(&name, &bytes)
                .map_err(|_| "Could not save the recording prefix.".to_owned())
        });
    error.set(result.err());
}
