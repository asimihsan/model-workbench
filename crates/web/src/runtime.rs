//! Browser coordinator: one real engine Worker and immutable request snapshots.
mod continuation;
pub(crate) mod editor;
mod files;
pub(crate) mod group;
mod messages;
mod recording_response;
pub use continuation::{check_continuation, list_continuations, replay_continuation};
pub use files::{FileKind, focus_coverage_probe, load_example, open_file};
use messages::receive;
pub(crate) use recording_response::{
    Acceptance as RecordingObservationAcceptance, investigate_recording,
};

use crate::{
    bridge,
    state::{AppState, Description, Inputs},
};
use leptos::prelude::*;
use model_workbench_protocol::worker::WorkerRequest;
use std::cell::RefCell;
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{ErrorEvent, Event, MessageEvent, Worker, WorkerOptions, WorkerType};

thread_local! { static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) }; }

struct Timer {
    id: i32,
    _callback: Closure<dyn FnMut()>,
}
impl Timer {
    fn new(delay: i32, action: impl FnMut() + 'static) -> Result<Self, String> {
        let callback = Closure::wrap(Box::new(action) as Box<dyn FnMut()>);
        let id = web_sys::window()
            .ok_or("Browser window is unavailable")?
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.as_ref().unchecked_ref(),
                delay,
            )
            .map_err(js_error)?;
        Ok(Self {
            id,
            _callback: callback,
        })
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            window.clear_timeout_with_handle(self.id);
        }
    }
}
struct Pending {
    id: String,
    revision: u64,
    inputs: Inputs,
    operation: String,
    replay_trace_sha256: Option<String>,
    selected_edit: Option<(u8, String)>,
    explain_fairness: bool,
    reveal_loop: bool,
    group: Option<group::Run>,
    recording_receiver: Option<recording_response::Receiver>,
}
struct Runtime {
    state: RwSignal<AppState>,
    worker: Option<Worker>,
    _message: Option<Closure<dyn FnMut(MessageEvent)>>,
    _error: Option<Closure<dyn FnMut(Event)>>,
    pending: Option<Pending>,
    next_id: u64,
    coverage_import_id: u64,
    watchdog: Option<Timer>,
    debounce: Option<Timer>,
    editor: Option<u32>,
    context: editor::Context,
    _cursor: Option<Closure<dyn FnMut(u32, u32)>>,
    _edit: Option<Closure<dyn FnMut(String, bool)>>,
}

fn with(action: impl FnOnce(&mut Runtime)) {
    RUNTIME.with(|cell| {
        if let Some(runtime) = cell.borrow_mut().as_mut() {
            action(runtime);
        }
    });
}
pub fn install(state: RwSignal<AppState>) {
    let context = editor::Context::new();
    provide_context(context);
    RUNTIME.with(|cell| {
        *cell.borrow_mut() = Some(Runtime {
            state,
            worker: None,
            _message: None,
            _error: None,
            pending: None,
            next_id: 0,
            coverage_import_id: 0,
            watchdog: None,
            debounce: None,
            editor: None,
            context,
            _cursor: None,
            _edit: None,
        })
    });
    files::load_catalog();
}
pub fn dispose() {
    with(|runtime| {
        runtime.stop_worker();
        runtime.debounce.take();
        if let Some(editor) = runtime.editor.take() {
            let _ = bridge::destroy(editor);
        }
    });
    RUNTIME.with(|cell| *cell.borrow_mut() = None);
}
pub fn mount_editor(host: &web_sys::Element) {
    with(|runtime| {
        if runtime.editor.is_some() {
            return;
        }
        let context = runtime.context;
        let cursor = Closure::wrap(
            Box::new(move |from, to| context.select(from, to)) as Box<dyn FnMut(u32, u32)>
        );
        let edit = Closure::wrap(Box::new(edit_source) as Box<dyn FnMut(String, bool)>);
        let source = runtime.state.get_untracked().inputs.source;
        runtime.editor = bridge::mount(
            host,
            &source,
            edit.as_ref().unchecked_ref(),
            cursor.as_ref().unchecked_ref(),
        )
        .map_err(|error| {
            runtime.fail(&format!(
                "Editor initialization failed: {}",
                js_error(error)
            ))
        })
        .ok();
        runtime._cursor = Some(cursor);
        runtime._edit = Some(edit);
    });
}
fn edit_source(source: String, binding_only: bool) {
    change_input(
        move |state| {
            state.remember_comparison(binding_only);
            state.inputs.source = source;
            state.example_id.clear();
        },
        true,
    );
}
pub fn change_input(change: impl FnOnce(&mut AppState), source_changed: bool) {
    with(|runtime| {
        runtime.apply_input(change, source_changed);
        if let Some(editor) = runtime.editor
            && let Err(error) = bridge::clear_diagnostics(editor)
        {
            runtime.fail(&format!("Editor diagnostics failed: {}", js_error(error)));
            return;
        }
        if runtime.state.get_untracked().description.is_none() {
            runtime.debounce = Timer::new(500, refresh_choices).ok();
        }
    });
}
pub fn refresh_choices() {
    run_operation("describe");
}
pub(crate) const GUARD_LIMIT: u64 = 100_000;
pub fn explain_loop() {
    start_operation("replay", true);
}
pub fn run_operation(operation: &str) {
    start_operation(operation, false);
}
fn operation_request(state: &AppState, operation: &str) -> Result<serde_json::Value, String> {
    if operation == "compare_fairness" {
        return crate::progress_comparison::request(state);
    }
    let mut request = state
        .inputs
        .request(operation, state.evidence("trace").as_deref())?;
    if matches!(operation, "inspect_reduction" | "check_reduced_safety") {
        if let Some(error) = crate::quality::classes::issue(state) {
            return Err(error);
        }
        request["request"]["classes"] =
            serde_json::json!(crate::quality::classes::request(&state.proposals));
    }
    Ok(request)
}

fn start_operation(operation: &str, reveal_loop: bool) {
    with(|runtime| {
        runtime.debounce.take();
        // Refresh may race the edit debounce. Never restart the same read.
        if operation == "describe"
            && runtime.pending.as_ref().is_some_and(|pending| {
                pending.operation == operation
                    && runtime.state.with_untracked(|state| {
                        pending.revision == state.revision && pending.inputs == state.inputs
                    })
            })
        {
            return;
        }
        if operation == "replay" {
            let state = runtime.state.get_untracked();
            if let Some(text) = state.evidence("trace") {
                runtime.state.update(|state| {
                    state.inputs.trace = Some(crate::state::Artifact {
                        text: text.into(),
                        source_at_load: state.inputs.source.clone(),
                    });
                    state.invalidate();
                });
            }
        }
        let state = runtime.state.get_untracked();
        if let Err(message) = operation_request(&state, operation) {
            runtime.stop_worker();
            runtime.state.update(|state| {
                state.busy = false;
                if operation == "pending_coverage" {
                    state.pending_error = Some(message.clone());
                }
                state.status = format!("Input error: {message}");
            });
            return;
        }
        if let Err(message) = runtime.send_with_loop(operation, None, reveal_loop) {
            runtime.fail(&message);
        }
    });
}
pub fn replay_reduced() {
    with(|runtime| {
        let state = runtime.state.get_untracked();
        if state.busy {
            return;
        }
        let Some(text) = state.reduction.as_ref().and_then(|r| r.trace.clone()) else {
            return;
        };
        runtime.debounce.take();
        runtime.state.update(|state| {
            state.inputs.trace = Some(crate::state::Artifact {
                text,
                source_at_load: state.inputs.source.clone(),
            });
            state.invalidate();
        });
        if let Err(message) = runtime.send("replay", None) {
            runtime.fail(&message);
        }
    });
}

pub fn collect_edit(index: u8) {
    with(|runtime| {
        let state = runtime.state.get_untracked();
        if state.busy
            || !state
                .relaxations
                .as_ref()
                .is_some_and(|r| r.choices.iter().any(|(i, _)| *i == index))
        {
            return;
        }
        let Ok(mut request) = operation_request(&state, "relax_fairness") else {
            return;
        };
        request["evidence_row"] = serde_json::json!(index);
        if let Err(message) = runtime.dispatch("relax_fairness", request, state, |app| {
            app.relaxations = None;
            app.status =
                "Rechecking the original comparison and collecting one verified replay…".into();
        }) {
            runtime.fail(&message);
        }
    });
}
pub fn select_contrast_state(index: u32) {
    with(|runtime| {
        runtime.debounce.take();
        if let Err(message) = runtime.send("contrast_detail", Some(index)) {
            runtime.fail(&message);
        }
    });
}

pub fn replay_contrast_side(side: &str) {
    with(|runtime| {
        runtime.debounce.take();
        let operation = match side {
            "baseline" => "replay_baseline",
            "alternative" => "replay_alternative",
            _ => return,
        };
        if let Err(message) = runtime.send(operation, None) {
            runtime.fail(&message);
        }
    });
}

pub fn cancel() {
    with(|runtime| {
        let preserve_evidence = runtime.pending.as_ref().is_some_and(|pending| {
            continuation::is_operation(&pending.operation)
                || matches!(
                    pending.operation.as_str(),
                    "inspect_property"
                        | "inspect_reduction"
                        | "check_reduced_safety"
                        | "compare_fairness"
                        | "relax_fairness"
                        | "inspect_fairness"
                        | "group"
                        | "contrast"
                        | "contrast_detail"
                        | "replay_baseline"
                        | "replay_alternative"
                )
        });
        runtime.stop_worker();
        runtime.debounce.take();
        runtime.state.update(|state| {
            if preserve_evidence {
                state.busy = false;
            } else {
                state.invalidate();
            }
            state.status =
                "Cancelled. The worker was stopped; no semantic verdict was produced.".into();
        });
    });
}
pub fn use_configuration() {
    let mut artifact = None;
    with(|runtime| {
        let state = runtime.state.get_untracked();
        artifact = state
            .evidence("instance_artifact")
            .map(|text| crate::state::Artifact {
                text: text.into(),
                source_at_load: state.inputs.source,
            });
    });
    if let Some(artifact) = artifact {
        change_input(move |state| state.inputs.pin = Some(artifact), false);
    }
}
pub fn clear_pin() {
    change_input(|state| state.inputs.pin = None, false);
}
pub fn download(kind: &str) {
    with(|runtime| {
        let state = runtime.state.get_untracked();
        let model = state
            .description
            .as_ref()
            .map(|d| d.model.as_str())
            .unwrap_or("model");
        let content = match kind {
            "source" => Some(state.inputs.source.clone()),
            "configuration" => state.evidence("instance_artifact"),
            _ => state.evidence("trace").or_else(|| {
                state
                    .inputs
                    .trace
                    .as_ref()
                    .filter(|trace| trace.source_at_load == state.inputs.source)
                    .map(|trace| trace.text.as_ref().clone())
            }),
        };
        if let Some(content) = content {
            let name = match kind {
                "source" => format!("{model}.model"),
                "configuration" => format!("{model}.instance.json"),
                _ => format!("{model}.trace.json"),
            };
            if let Err(error) = bridge::download(&name, &content) {
                runtime.fail(&format!("Download failed: {}", js_error(error)));
            }
        }
    });
}
pub fn focus_live_site(index: usize) {
    use model_workbench_protocol::quality::live::Branches;
    with(|runtime| {
        let state = runtime.state.get_untracked();
        let Some((editor, report)) = runtime.editor.zip(state.live_coverage) else {
            return;
        };
        let Branches::Observed { sites, .. } = &report.branches else {
            return;
        };
        if let Some(site) = sites.get(index)
            && let Err(error) = runtime.context.focus_condition(
                editor,
                &state.inputs.source,
                site.start..site.end,
                editor::CoverageLink::Live(std::sync::Arc::downgrade(&report), index),
            )
        {
            runtime.fail(&format!("Could not focus condition: {}", js_error(error)));
        }
    });
}

pub fn select_step(step: usize) {
    with(|runtime| {
        if runtime.state.get_untracked().selected_step != step {
            continuation::leave_step(runtime);
            runtime.state.update(|state| state.selected_step = step);
        }
    });
}

impl Runtime {
    fn apply_input(&mut self, change: impl FnOnce(&mut AppState), source_changed: bool) {
        self.stop_worker();
        self.debounce.take();
        if source_changed {
            self.context.select(0, 0);
            self.context.reset(Vec::new());
        }
        self.state.update(|state| {
            // Keep a rank draft across budget edits, but never carry it to
            // another declaration or configuration.
            let ordering = (!source_changed && !state.axes.is_empty())
                .then(|| (state.inputs.clone(), std::mem::take(&mut state.axes)));
            let previous = (!source_changed && !state.proposals.is_empty())
                .then(|| (state.inputs.clone(), std::mem::take(&mut state.proposals)));
            state.edit_inputs(source_changed, change);
            if let Some((mut before, groups)) = previous {
                before.work_limit.clone_from(&state.inputs.work_limit);
                if before == state.inputs {
                    state.proposals = groups;
                }
            }
            if let Some((mut before, axes)) = ordering {
                before.work_limit.clone_from(&state.inputs.work_limit);
                if before == state.inputs {
                    state.axes = axes;
                }
            }
            if source_changed {
                state.description = None;
                state.inputs.observables.clear();
            }
        });
    }

    fn stop_worker(&mut self) {
        self.watchdog.take();
        self.pending.take();
        if let Some(worker) = self.worker.take() {
            worker.set_onmessage(None);
            worker.set_onerror(None);
            worker.terminate();
        }
        self._message.take();
        self._error.take();
    }
    fn start_worker(&mut self) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(());
        }
        let options = WorkerOptions::new();
        options.set_type(WorkerType::Module);
        let worker =
            Worker::new_with_options("./pkg/engine-worker.js", &options).map_err(js_error)?;
        let message = Closure::wrap(Box::new(|event: MessageEvent| {
            if let Some(text) = event.data().as_string() {
                receive(&text);
            } else {
                with(|runtime| runtime.fail("The worker returned an invalid message."));
            }
        }) as Box<dyn FnMut(MessageEvent)>);
        let error = Closure::wrap(Box::new(|event: Event| {
            event.prevent_default();
            // A failed worker module fetch can dispatch a plain Event.
            let message = match event.dyn_ref::<ErrorEvent>() {
                Some(error) => format!("Worker crashed: {}", error.message()),
                None => "Worker failed to load. Retry the operation.".into(),
            };
            with(|runtime| runtime.fail(&message));
        }) as Box<dyn FnMut(Event)>);
        worker.set_onmessage(Some(message.as_ref().unchecked_ref()));
        worker.set_onerror(Some(error.as_ref().unchecked_ref()));
        self.worker = Some(worker);
        self._message = Some(message);
        self._error = Some(error);
        Ok(())
    }
    fn send(&mut self, operation: &str, detail: Option<u32>) -> Result<(), String> {
        self.send_with_loop(operation, detail, false)
    }
    fn send_with_loop(
        &mut self,
        operation: &str,
        detail: Option<u32>,
        reveal_loop: bool,
    ) -> Result<(), String> {
        if self.pending.is_some() {
            self.stop_worker();
        }
        let snapshot = self.state.get_untracked();
        if operation == "contrast"
            && !snapshot
                .contrast_alternatives()
                .contains(&snapshot.inputs.alternative)
        {
            return Err("Choose an alternative that declares this property.".into());
        }
        let replay_side = match operation {
            "replay_baseline" => Some("baseline"),
            "replay_alternative" => Some("alternative"),
            _ => None,
        };
        let mut request = match (detail, replay_side) {
            (Some(index), _) => snapshot.contrast_detail_request(index)?,
            (_, Some(side)) => snapshot.contrast_replay_request(side)?,
            _ => operation_request(&snapshot, operation)?,
        };
        if reveal_loop {
            request["guard_work_limit"] = serde_json::json!(GUARD_LIMIT.to_string());
        }
        self.dispatch(operation, request, snapshot, |state| {
            if operation == "compare_fairness" {
                state.comparison_lines = None;
                state.status = "Checking progress across scenarios…".into();
                return;
            }
            if operation == "relax_fairness" {
                state.relaxations = None;
                state.status = "Testing one scheduling change at a time…".into();
                return;
            }
            if operation == "inspect_fairness" {
                state.assumptions = None;
                state.status = "Inspecting fairness assumptions…".into();
                return;
            }
            if matches!(operation, "inspect_reduction" | "check_reduced_safety") {
                state.reduction = None;
                state.status = if operation == "inspect_reduction" {
                    "Planning a safety reduction…"
                } else {
                    "Running reduced safety check…"
                }
                .into();
                return;
            }
            if operation == "inspect_property" {
                state.inspection = None;
                state.status = "Inspecting property dependencies…".into();
                return;
            }
            if matches!(operation, "invariant_coverage" | "pending_coverage") {
                state.live_coverage = None;
                state.pending_coverage = None;
                state.pending_error = None;
                state.status = "Measuring coverage…".into();
                return;
            }
            if operation != "describe" && detail.is_none() && replay_side.is_none() {
                state.replacing_result(operation);
                state.response = None;
                state.response_revision = None;
                state.comparison_diagnostic = false;
                state.contrast_detail = None;
                state.contrast_replay = None;
                state.continuation = Default::default();
            }
            if let Some(index) = detail {
                state.selected_step = index as usize;
                state.contrast_detail = None;
            }
            if replay_side.is_some() {
                state.contrast_replay = None;
            }
            state.status = match operation {
                "describe" => "Reading model declarations…",
                "replay" | "replay_baseline" | "replay_alternative" => "Replaying trace…",
                "contrast" => "Checking both scenarios and comparing evidence…",
                "contrast_detail" => "Reading the selected contrast state…",
                _ => "Running check…",
            }
            .into();
        })
    }

    fn dispatch(
        &mut self,
        operation: &str,
        request: serde_json::Value,
        snapshot: AppState,
        prepare: impl FnOnce(&mut AppState),
    ) -> Result<(), String> {
        if self.pending.is_some() {
            self.stop_worker();
        }
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or("Request counter exhausted. Reload the page.")?;
        let id = self.next_id.to_string();
        let replay_trace_sha256 = if request["operation"] == "replay" {
            let trace = request["trace"]
                .as_str()
                .ok_or("Replay requires trace bytes.")?;
            Some(crate::artifact_digest::sha256(trace.as_bytes()))
        } else {
            None
        };
        let envelope = WorkerRequest {
            id: id.clone(),
            revision: snapshot.revision.to_string(),
            request: request.to_string(),
        };
        let selected_edit =
            if operation == "relax_fairness" && request.get("evidence_row").is_some() {
                let index = serde_json::from_value::<u8>(request["evidence_row"].clone())
                    .map_err(|_| "Invalid scheduling row.")?;
                Some((
                    index,
                    snapshot
                        .relaxations
                        .as_ref()
                        .ok_or("Run scheduling checks first.")?
                        .identity
                        .clone(),
                ))
            } else {
                None
            };
        self.pending = Some(Pending {
            selected_edit,
            id: id.clone(),
            revision: snapshot.revision,
            inputs: snapshot.inputs,
            operation: operation.into(),
            replay_trace_sha256,
            reveal_loop: request.get("guard_work_limit").is_some(),
            explain_fairness: request["explain_fairness"] == true,
            group: None,
            recording_receiver: None,
        });
        // Startup can fail synchronously. Keep the request identity available
        // to the transport error handler even when no Worker was created.
        self.start_worker()?;
        self.state.update(|state| {
            if operation == "describe" {
                state.retry_choices = false;
            }
            state.busy = true;
            prepare(state);
        });
        self.worker
            .as_ref()
            .ok_or("Worker unavailable")?
            .post_message(&JsValue::from_str(
                &serde_json::to_string(&envelope).map_err(|e| e.to_string())?,
            ))
            .map_err(js_error)?;
        self.watchdog = Some(Timer::new(30_000, move || {
            with(|runtime| {
                if runtime
                    .pending
                    .as_ref()
                    .is_some_and(|pending| pending.id == id)
                {
                    if runtime.reading_choices() {
                        runtime.fail("Worker timed out after 30 seconds while loading choices. Your source is unchanged. Choose Retry loading choices.");
                    } else {
                        runtime.fail("Worker timed out after 30 seconds. No verification result was established. Lower the work limit or retry.");
                    }
                }
            });
        })?);
        Ok(())
    }
    fn reading_choices(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.operation == "describe")
    }

    fn fail(&mut self, message: &str) {
        let retry_choices = self.reading_choices();
        self.stop_worker();
        self.state.update(|state| {
            state.busy = false;
            state.retry_choices |= retry_choices;
            state.status = format!("Transport error: {message}");
        });
    }
}
fn js_error(error: JsValue) -> String {
    error.as_string().unwrap_or_else(|| format!("{error:?}"))
}

fn current_revision(revision: u64) -> bool {
    let mut current = false;
    with(|runtime| current = runtime.state.get_untracked().revision == revision);
    current
}
fn begin_load() -> u64 {
    let mut revision = 0;
    with(|runtime| {
        runtime.stop_worker();
        runtime.debounce.take();
        runtime.state.update(|state| {
            state.invalidate();
            state.busy = true;
            state.status = "Reading local input…".into();
        });
        revision = runtime.state.get_untracked().revision;
    });
    revision
}
