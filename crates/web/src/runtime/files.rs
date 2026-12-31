//! Same-origin examples and explicit local file imports.
use super::*;
use crate::state::{ARTIFACT_LIMIT, Artifact, Catalog, SOURCE_LIMIT};
use wasm_bindgen_futures::{JsFuture, spawn_local};

#[derive(Clone, Copy)]
pub enum FileKind {
    Source,
    Configuration,
    Coverage,
    Trace,
}

async fn fetch_text(path: &str) -> Result<String, String> {
    let window = web_sys::window().ok_or("Browser window is unavailable")?;
    let value = JsFuture::from(window.fetch_with_str(path))
        .await
        .map_err(js_error)?;
    let response = value.dyn_into::<web_sys::Response>().map_err(js_error)?;
    if !response.ok() {
        return Err(format!("Could not load {path}: HTTP {}", response.status()));
    }
    JsFuture::from(response.text().map_err(js_error)?)
        .await
        .map_err(js_error)?
        .as_string()
        .ok_or("Expected UTF-8 text".into())
}

// Only fixed lesson identifiers may select a model outside the regular catalog.
fn lesson_example(id: &str) -> Option<crate::state::Example> {
    let (title, scenario, property, description) = match id {
        "startup-pair" => (
            "Startup · two services",
            "Pair",
            "Ready",
            "Can the API start before its database? After your repair, check Serving to see if the API can still start.",
        ),
        "invitation-reissue" => (
            "Invitation reissue",
            "AccountMatch",
            "OnlyPresentedPending",
            "Can a replacement invitation make a revoked link work again?",
        ),
        "delivery-policy" => (
            "Delivery · compare repairs",
            "Fifo",
            "Delivered",
            "Compare Fifo with Bypass and BypassAndLoss. Does excluding one failed execution guarantee delivery?",
        ),
        _ => return None,
    };
    Some(crate::state::Example {
        id: id.into(),
        title: title.into(),
        source: format!("examples/{id}.model"),
        scenario: scenario.into(),
        property: property.into(),
        description: description.into(),
        guide: None,
    })
}

pub(super) fn load_catalog() {
    spawn_local(async {
        let result = async {
            let text = fetch_text("./examples/catalog.json").await?;
            let catalog: Catalog =
                serde_json::from_str(&text).map_err(|error| error.to_string())?;
            if catalog.version != 1 || catalog.examples.is_empty() {
                return Err("Unsupported or empty example catalog".into());
            }
            Ok::<_, String>(catalog)
        }
        .await;
        match result {
            Ok(mut catalog) => {
                let requested = bridge::initial_example().unwrap_or_else(|_| "startup".into());
                // Exercise links offer both variants without revealing the answer
                // through the ordinary example guide or accepting arbitrary URLs.
                if matches!(requested.as_str(), "worker-a" | "worker-b") {
                    for (id, title) in [("worker-a", "Worker A"), ("worker-b", "Worker B")] {
                        catalog.examples.push(crate::state::Example {
                            id: id.into(),
                            title: title.into(),
                            source: format!("examples/{id}.model"),
                            scenario: "ReservedCapacity".into(),
                            property: "CompletionRequiresAdmission".into(),
                            description: "Would you deploy this worker? Compare the two designs."
                                .into(),
                            guide: None,
                        });
                    }
                }
                if matches!(requested.as_str(), "backup-upload" | "backup-reconnect") {
                    for (id, title) in [
                        ("backup-upload", "Backup · original"),
                        ("backup-reconnect", "Backup · reconnect"),
                    ] {
                        catalog.examples.push(crate::state::Example {
                            id: id.into(),
                            title: title.into(),
                            source: format!("examples/{id}.model"),
                            scenario: "Standard".into(),
                            property: "BackupFinishes".into(),
                            description: "Can the connection drop before upload finishes? Compare the two backup policies.".into(),
                            guide: None,
                        });
                    }
                }
                if let Some(exercise) = lesson_example(&requested) {
                    catalog.examples.push(exercise);
                }
                let initial = catalog
                    .examples
                    .iter()
                    .find(|entry| entry.id == requested)
                    .or_else(|| catalog.examples.iter().find(|entry| entry.id == "startup"))
                    .unwrap_or(&catalog.examples[0])
                    .id
                    .clone();
                let mut untouched = false;
                with(|runtime| {
                    untouched = runtime.state.get_untracked().revision == 0;
                    runtime
                        .state
                        .update(|state| state.catalog = catalog.examples);
                });
                if untouched {
                    load_selection(&initial, requested == initial);
                }
            }
            Err(message) => with(|runtime| runtime.fail(&message)),
        }
    });
}
pub fn load_example(id: &str) {
    load_selection(id, false);
}

fn load_selection(id: &str, initial: bool) {
    // Only a direct lesson link may override the catalog question. Never
    // reapply its fragment when a reader switches examples later.
    let guided = initial && crate::handoff::requested(id);
    let fragment_is = |expected: &str| {
        document().url().is_ok_and(|url| {
            url.split_once('#')
                .is_some_and(|(_, fragment)| fragment == expected)
        })
    };
    let scheduling = initial && id == "print-shop" && fragment_is("relaxation-heading");
    let recording = initial && id == "durable-inbox" && fragment_is("recording-heading");
    let mut selection = None;
    with(|runtime| {
        selection = runtime
            .state
            .get_untracked()
            .catalog
            .into_iter()
            .find(|entry| entry.id == id)
    });
    let Some(example) = selection else {
        return;
    };
    let revision = begin_load();
    spawn_local(async move {
        let result = fetch_text(&example.source).await;
        if !current_revision(revision) {
            return;
        }
        match result {
            Ok(source) if source.len() <= SOURCE_LIMIT => {
                let guided = guided && crate::handoff::requested(&example.id);
                load_source(revision, source, |state, source| {
                    state.inputs = Inputs {
                        source,
                        scenario: example.scenario,
                        property: if guided {
                            crate::handoff::first_property().into()
                        } else if scheduling && fragment_is("relaxation-heading") {
                            "AllOrdersPrinted".into()
                        } else {
                            example.property
                        },
                        pin: state.inputs.pin.clone(),
                        trace: state.inputs.trace.clone(),
                        ..Inputs::default()
                    };
                    state.example_id = example.id;
                });
                if guided {
                    crate::handoff::open_initial();
                } else if recording {
                    // Realign the fragment after the source loads, unless
                    // the reader has already moved elsewhere.
                    let mut loaded = None;
                    with(|runtime| loaded = Some(runtime.state.with_untracked(|s| s.revision)));
                    request_animation_frame(move || {
                        if loaded.is_some_and(current_revision)
                            && fragment_is("recording-heading")
                            && document().active_element() == document().body().map(Into::into)
                            && window().scroll_y().is_ok_and(|y| y == 0.0)
                        {
                            editor::focus("recording-heading");
                        }
                    });
                }
            }
            Ok(_) => with(|runtime| runtime.fail("The bundled model exceeds the source limit.")),
            Err(message) => with(|runtime| runtime.fail(&message)),
        }
    });
}
pub fn open_file(file: Option<web_sys::File>, kind: FileKind) {
    let Some(file) = file else {
        return;
    };
    if matches!(kind, FileKind::Coverage) {
        open_coverage(file);
        return;
    }
    let limit = if matches!(kind, FileKind::Source) {
        SOURCE_LIMIT
    } else {
        ARTIFACT_LIMIT
    };
    let revision = begin_load();
    if file.size() > limit as f64 {
        reject_file(&format!("File exceeds the {limit}-byte limit."));
        return;
    }
    spawn_local(async move {
        let result = if matches!(kind, FileKind::Source) {
            read_model_file(&file).await
        } else {
            JsFuture::from(file.text())
                .await
                .map(|value| value.as_string().unwrap_or_default())
                .map_err(js_error)
        };
        if !current_revision(revision) {
            return;
        }
        let text = match result {
            Ok(text) => text,
            Err(message) => {
                reject_file(&message);
                return;
            }
        };
        if text.len() > limit {
            reject_file("Decoded file exceeds the byte limit.");
            return;
        }
        if matches!(kind, FileKind::Source) {
            load_source(revision, text, |state, source| {
                state.inputs.source = source;
                state.example_id.clear();
            });
            return;
        }
        change_input(
            |state| {
                let artifact = Artifact {
                    text: text.into(),
                    source_at_load: state.inputs.source.clone(),
                };
                if matches!(kind, FileKind::Configuration) {
                    state.inputs.pin = Some(artifact);
                } else {
                    state.inputs.trace = Some(artifact);
                }
            },
            false,
        );
        with(|runtime| {
            runtime.state.update(|state| {
                state.status = "Local artifact loaded. The engine validates it when used.".into()
            });
        });
    });
}

async fn read_model_file(file: &web_sys::File) -> Result<String, String> {
    let value = JsFuture::from(file.array_buffer())
        .await
        .map_err(js_error)?;
    let bytes = js_sys::Uint8Array::new(&value).to_vec();
    String::from_utf8(bytes).map_err(|_| "Model file is not valid UTF-8.".into())
}

fn load_source(revision: u64, source: String, install: impl FnOnce(&mut AppState, String)) {
    with(|runtime| {
        if runtime.state.get_untracked().revision != revision {
            return;
        }
        runtime.apply_input(
            |state| {
                state.remember_comparison(false);
                install(state, source.clone());
            },
            true,
        );
        if let Some(editor) = runtime.editor
            && let Err(error) = bridge::set_text(editor, &source)
        {
            runtime.fail(&format!("Editor source failed: {}", js_error(error)));
            return;
        }
        if let Err(error) = runtime.send("describe", None) {
            runtime.fail(&error);
        }
    });
}

fn reject_file(message: &str) {
    with(|runtime| {
        runtime.state.update(|state| {
            state.busy = false;
            state.status = format!("File error: {message}");
        })
    });
}

fn open_coverage(file: web_sys::File) {
    let mut request = None;
    with(|runtime| {
        runtime.coverage_import_id = runtime
            .coverage_import_id
            .checked_add(1)
            .expect("coverage import sequence exhausted");
        let source = runtime
            .state
            .with_untracked(|state| state.inputs.source.clone());
        request = Some((runtime.coverage_import_id, source));
        runtime.state.update(|state| {
            state.coverage_report = None;
            state.coverage_status = "Reading quality report…".into();
        });
    });
    let Some((id, source)) = request else {
        return;
    };
    spawn_local(async move {
        let result = async {
            if file.size() > ARTIFACT_LIMIT as f64 {
                return Err(format!(
                    "Quality report exceeds the {ARTIFACT_LIMIT}-byte limit."
                ));
            }
            let text = JsFuture::from(file.text())
                .await
                .map_err(js_error)?
                .as_string()
                .ok_or("Expected a text quality report.")?;
            if text.len() > ARTIFACT_LIMIT {
                return Err("Decoded quality report exceeds the byte limit.".into());
            }
            crate::quality_report::CoverageReport::read(&text, &source)
        }
        .await;
        with(|runtime| {
            if runtime.coverage_import_id != id {
                return;
            }
            runtime.state.update(|state| {
                state.coverage_status = if state.inputs.source != source {
                    "The model changed while the quality report was opening.".into()
                } else {
                    match result {
                        Ok(report) => {
                            state.coverage_report = Some(std::sync::Arc::new(report));
                            "Local quality report loaded.".into()
                        }
                        Err(message) => message,
                    }
                };
            });
        });
    });
}

pub fn focus_coverage_probe(index: usize) {
    with(|runtime| {
        let state = runtime.state.get_untracked();
        let source = &state.inputs.source;
        let Some((editor, report)) = runtime.editor.zip(
            state
                .coverage_report
                .as_ref()
                .filter(|report| report.matches_source(source)),
        ) else {
            return;
        };
        let Some(coverage) = report
            .probes
            .get(index)
            .and_then(|probe| probe.coverage.as_ref())
        else {
            return;
        };
        if let Err(error) = runtime.context.focus_condition(
            editor,
            source,
            coverage.span.clone(),
            super::editor::CoverageLink::Saved(std::sync::Arc::downgrade(report), index),
        ) {
            runtime.fail(&format!(
                "Could not show the branch source: {}",
                js_error(error)
            ));
        }
    });
}
