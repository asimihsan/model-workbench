//! Browser-only Leptos shell; model execution belongs to the engine Worker.
#[cfg(any(test, target_arch = "wasm32"))]
mod artifact_digest;
#[cfg(any(test, target_arch = "wasm32"))]
mod editor_index;
#[cfg(any(test, target_arch = "wasm32"))]
mod group_inputs;
mod guide;
#[cfg(any(test, target_arch = "wasm32"))]
mod quality_report;
#[cfg(any(test, target_arch = "wasm32"))]
mod recording_report;
#[cfg(any(target_arch = "wasm32", test))]
mod shared_group;
mod state;
#[cfg(any(test, target_arch = "wasm32"))]
mod verified_report;
#[cfg(any(test, target_arch = "wasm32"))]
mod worker_envelope;

#[cfg(target_arch = "wasm32")]
mod app;
#[cfg(target_arch = "wasm32")]
mod bridge;
#[cfg(target_arch = "wasm32")]
mod continuation;
#[cfg(target_arch = "wasm32")]
mod contrast;
#[cfg(target_arch = "wasm32")]
mod handoff;
#[cfg(target_arch = "wasm32")]
mod inspection;
#[cfg(target_arch = "wasm32")]
mod progress_comparison;
#[cfg(target_arch = "wasm32")]
mod quality;
#[cfg(target_arch = "wasm32")]
mod recording;
#[cfg(target_arch = "wasm32")]
mod relaxation;
#[cfg(target_arch = "wasm32")]
mod results;
#[cfg(target_arch = "wasm32")]
mod runtime;

#[cfg(target_arch = "wasm32")]
fn main() {
    console_error_panic_hook::set_once();
    if let Some(document) = web_sys::window().and_then(|window| window.document())
        && let Some(loading) = document.get_element_by_id("loading")
    {
        loading.remove();
    }
    leptos::mount::mount_to_body(app::App);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("model-workbench-web is a browser WASM application; use mise run web:build");
}
