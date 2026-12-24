//! Same-origin examples and explicit local file imports.
use super::*;
use crate::state::{ARTIFACT_LIMIT, Artifact, Catalog, SOURCE_LIMIT};
use wasm_bindgen_futures::{JsFuture, spawn_local};

#[derive(Clone, Copy)]
pub enum FileKind {
    Source,
    Configuration,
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
            Ok(catalog) => {
                let requested = bridge::initial_example().unwrap_or_else(|_| "startup".into());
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
                    load_example(&initial);
                }
            }
            Err(message) => with(|runtime| runtime.fail(&message)),
        }
    });
}
pub fn load_example(id: &str) {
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
                let mut current = false;
                with(|runtime| current = runtime.state.get_untracked().revision == revision);
                if !current {
                    return;
                }
                change_input(
                    |state| {
                        state.inputs = Inputs {
                            source: source.clone(),
                            scenario: example.scenario,
                            property: example.property,
                            pin: state.inputs.pin.clone(),
                            trace: state.inputs.trace.clone(),
                            ..Inputs::default()
                        };
                        state.example_id = example.id;
                    },
                    true,
                );
                with(|runtime| {
                    if let Some(editor) = runtime.editor
                        && let Err(error) = bridge::set_text(editor, &source)
                    {
                        runtime.fail(&format!("Editor source failed: {}", js_error(error)));
                    }
                });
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
        let result = JsFuture::from(file.text()).await;
        if !current_revision(revision) {
            return;
        }
        let text = match result {
            Ok(value) => value.as_string().unwrap_or_default(),
            Err(error) => {
                reject_file(&js_error(error));
                return;
            }
        };
        let mut current = false;
        with(|runtime| current = runtime.state.get_untracked().revision == revision);
        if !current {
            return;
        }
        if text.len() > limit {
            reject_file("Decoded file exceeds the byte limit.");
            return;
        }
        change_input(
            |state| match kind {
                FileKind::Source => {
                    state.inputs.source = text.clone();
                    state.example_id.clear();
                }
                FileKind::Configuration => {
                    state.inputs.pin = Some(Artifact {
                        text: text.clone().into(),
                        source_at_load: state.inputs.source.clone(),
                    })
                }
                FileKind::Trace => {
                    state.inputs.trace = Some(Artifact {
                        text: text.clone().into(),
                        source_at_load: state.inputs.source.clone(),
                    })
                }
            },
            matches!(kind, FileKind::Source),
        );
        with(|runtime| {
            if matches!(kind, FileKind::Source) {
                if let Some(editor) = runtime.editor
                    && let Err(error) = bridge::set_text(editor, &text)
                {
                    runtime.fail(&format!("Editor source failed: {}", js_error(error)));
                }
            } else {
                runtime.state.update(|state| {
                    state.status =
                        "Local artifact loaded. The engine validates it when used.".into()
                });
            }
        });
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
