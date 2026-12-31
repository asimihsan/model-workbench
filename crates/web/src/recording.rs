//! Inspect saved recording checks independently of the active model query.

mod check;
mod response;
use response::ResponseObservation;

use std::sync::Arc;

use leptos::prelude::*;
use model_workbench_protocol::check::v2::SolverMode;
use model_workbench_protocol::recording::{
    RECORDING_BYTE_LIMIT as RECORDING_LIMIT, RECORDING_CHECK_BYTE_LIMIT as REPORT_LIMIT,
};
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::{
    bridge,
    recording_report::{Field, Outcome, RecordingInvestigation, Stop},
    runtime,
    state::{AppState, Inputs},
};

#[derive(Clone, Copy, Default)]
enum Origin {
    #[default]
    Imported,
    Browser,
    Reproduced(&'static str),
    OtherLimit,
}

#[derive(Clone, Default)]
struct FileSlot {
    ticket: u64,
    origin: Origin,
    content: Option<Result<Arc<str>, String>>,
}

#[derive(Clone, Copy)]
struct LoadedPair {
    recording: RwSignal<FileSlot>,
    report: RwSignal<FileSlot>,
    recording_ticket: u64,
    report_ticket: u64,
}

impl LoadedPair {
    fn is_current(self) -> bool {
        self.recording
            .with_untracked(|slot| slot.ticket == self.recording_ticket)
            && self
                .report
                .with_untracked(|slot| slot.ticket == self.report_ticket)
    }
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
        origin: Origin::Imported,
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
    let action_error = RwSignal::new(None::<String>);
    let source = Memo::new(move |_| state.with(|s| s.inputs.source.clone()));
    let investigation =
        RwSignal::new(None::<Result<(Arc<RecordingInvestigation>, u64, u64), String>>);
    Effect::new(move |_| {
        let recording = recording.get();
        let report = report.get();
        let source = source.get();
        let result = match (recording.content, report.content) {
            (Some(Ok(recording_text)), Some(Ok(report_text))) => Some(
                RecordingInvestigation::read(&source, &recording_text, &report_text)
                    .map(|result| (Arc::new(result), recording.ticket, report.ticket)),
            ),
            (Some(Err(error)), _) | (_, Some(Err(error))) => Some(Err(error)),
            _ => None,
        };
        let start = result
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .map_or(0, |(result, _, _)| outcome_step(&result.outcome));
        position.set(start);
        action_error.set(None);
        investigation.set(result);
    });
    view! {
        <section class="artifacts" aria-labelledby="recording-heading">
            <div class="artifact-intro">
                <h2 id="recording-heading" tabindex="-1">"Implementation recording"</h2>
                <p>"Check observed commands against the model. A match explains this run only."</p>
            </div>
            <check::CheckRecording state=state recording=recording report=report />
            <div class="button-row">
                <label class="file-button">
                    "Open recording"
                    <input id="conformance-recording-file" type="file" accept=".json,application/json"
                        on:change=move |ev| {
                            let input=event_target::<web_sys::HtmlInputElement>(&ev);
                            if let Some(file) = input.files().and_then(|files| files.get(0)) {
                                if report.with_untracked(|s|!matches!(s.origin, Origin::Imported)) {
                                    check::clear_report(report);
                                }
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
                Some(Ok((investigation, recording_ticket, report_ticket)))
                    if investigation.matches_source(&source.get())
                        && recording.with(|slot| slot.ticket == recording_ticket)
                        && report.with(|slot| slot.ticket == report_ticket) =>
                    show_recording(investigation, state, position, action_error, LoadedPair {
                        recording, report, recording_ticket, report_ticket,
                    }).into_any(),
                Some(Ok((investigation, _, _))) if !investigation.matches_source(&source.get()) =>
                    view! { <p role="status">"The editor source has changed."</p> }.into_any(),
                Some(Err(message)) => view! { <p role="status">{message}</p> }.into_any(),
                Some(Ok(_)) | None => ().into_any(),
            }}
            {move || investigation.get().and_then(|value| value.ok()).and_then(
                |(investigation, recording_ticket, report_ticket)| {
                    let pair = LoadedPair { recording, report, recording_ticket, report_ticket };
                    (investigation.matches_source(&source.get())
                        && recording.with(|slot| slot.ticket == recording_ticket)
                        && report.with(|slot| slot.ticket == report_ticket))
                        .then(|| view! { <ResponseObservation investigation=investigation state=state pair=pair /> })
                }
            )}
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
    state: RwSignal<AppState>,
    selection: RwSignal<usize>,
    action_error: RwSignal<Option<String>>,
    pair: LoadedPair,
) -> impl IntoView + use<> {
    let recording = &investigation.recording;
    let property = format!("{} in {}", recording.property, recording.scenario);
    let identity = format!(
        "Implementation {} · mapping {}",
        recording.implementation_revision, recording.mapping_revision
    );
    let mapping_digest = recording.mapping_sha256.clone();
    let label = match &investigation.outcome {
        Outcome::Matched { command_ends, .. } => {
            format!("Saved check matched {} commands", command_ends.len())
        }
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
    let origin = pair.report.with_untracked(|s| s.origin);
    let live = !matches!(origin, Origin::Imported);
    let comparison = match origin {
        Origin::Reproduced(name) => Some(format!(
            "Reproduced saved report {name}, including the recorded work."
        )),
        Origin::OtherLimit => {
            Some("Different work limit. No comparison with the saved report.".into())
        }
        Origin::Imported | Origin::Browser => None,
    };
    let label = if live {
        label.replacen("Saved check", "Browser check", 1)
    } else {
        label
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
            } else {
                investigation
                    .modeled_steps(current)
                    .iter()
                    .map(|step| {
                        view! {
                            <h4>{format!("Saved model path · {}", step.action)}</h4>
                            {display_fields(&step.arguments)}
                            {display_fields(&step.destination)}
                        }
                    })
                    .collect_view()
                    .into_any()
            }
        }
        _ => ().into_any(),
    };
    let recheck = if investigation.uses_operation_mapping {
        "Recheck a saved prefix with the same model and operation mapping. The original report applies to the full recording."
    } else {
        "Recheck a saved prefix with the same model and observation mapping. The original report applies to the full recording."
    };
    let exports = if let Outcome::Mismatch { step, .. } = &investigation.outcome {
        let before = Arc::clone(&investigation);
        let through = Arc::clone(&investigation);
        view! {
            <p>{recheck}</p>
            <div class="button-row">
                <button disabled=*step == 0 on:click=move |_| {
                    if pair.is_current() && state.with_untracked(|current| before.matches_source(&current.inputs.source)) {
                        save_prefix(before.mismatch_prefix(true), action_error);
                    }
                }>
                    "Save observations before mismatch"
                </button>
                <button on:click=move |_| {
                    if pair.is_current() && state.with_untracked(|current| through.matches_source(&current.inputs.source)) {
                        save_prefix(through.mismatch_prefix(false), action_error);
                    }
                }>
                    "Save observations through mismatch"
                </button>
            </div>
        }.into_any()
    } else if matches!(investigation.outcome, Outcome::Matched { .. }) && current < last {
        let selected = Arc::clone(&investigation);
        view! {
            <p>{recheck}</p>
            <button on:click=move |_| {
                if pair.is_current() && state.with_untracked(|current| selected.matches_source(&current.inputs.source)) {
                    save_prefix(selected.observed_prefix(current), action_error);
                }
            }>"Save observations through this position"</button>
        }.into_any()
    } else {
        ().into_any()
    };
    let available = Arc::clone(&investigation);
    let selected = Arc::clone(&investigation);
    view! {
        <h3>{property}</h3>
        <p role="status">{label}</p>
        {comparison.map(|text| view! {<p>{text}</p>})}
        {live.then(||view!{<button on:click=move |_|check::download(pair,action_error)>"Save recording check"</button>})}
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
        <div class="button-row">
            <button id="recording-use-configuration"
                disabled=move || !state.with(|current| available.can_pin(current))
                on:click=move |_| {
                    if !pair.is_current() {
                        return;
                    }
                    let result = state.with_untracked(|current| selected.configuration_for(current));
                    match result {
                        Ok(pin) => {
                            let scenario = selected.recording.scenario.clone();
                            let property = selected.recording.property.clone();
                            runtime::change_input(move |state| {
                                state.inputs = Inputs {
                                    source: state.inputs.source.clone(),
                                    scenario,
                                    property,
                                    work_limit: state.inputs.work_limit.clone(),
                                    pin: Some(pin),
                                    solver: Some(SolverMode::Exhaustive),
                                    ..Inputs::default()
                                };
                            }, false);
                            action_error.set(None);
                            request_animation_frame(|| runtime::editor::focus("run"));
                        }
                        Err(error) => action_error.set(Some(error)),
                    }
                }>
                "Use recorded configuration"
            </button>
        </div>
        <p>"Run check explores the model with this configuration. Use the recording check to assess the observed commands."</p>
        {move || action_error.get().map(|error| view! { <p role="status">{error}</p> })}
    }
}

fn save_prefix(prefix: Result<(String, String), String>, error: RwSignal<Option<String>>) {
    let result = prefix.and_then(|(name, bytes)| {
        bridge::download(&name, &bytes)
            .map_err(|_| "Could not save the recording prefix.".to_owned())
    });
    error.set(result.err());
}
