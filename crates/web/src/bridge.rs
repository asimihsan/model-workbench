//! Narrow browser bridge; no parser or evaluator is imported by the UI.
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = WorkbenchDiagram)]
    pub fn draw(
        host: &web_sys::Element,
        source: &str,
        trace: &str,
        work: &str,
        render: bool,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_namespace = WorkbenchEditor, js_name = initialExample)]
    pub fn initial_example() -> Result<String, JsValue>;
    #[wasm_bindgen(catch, js_namespace = WorkbenchEditor)]
    pub fn mount(
        host: &web_sys::Element,
        source: &str,
        change: &js_sys::Function,
        run: &js_sys::Function,
        cursor: &js_sys::Function,
    ) -> Result<u32, JsValue>;
    #[wasm_bindgen(catch, js_namespace = WorkbenchEditor, js_name = setText)]
    pub fn set_text(handle: u32, text: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_namespace = WorkbenchEditor, js_name = clearDiagnostics)]
    pub fn clear_diagnostics(handle: u32) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_namespace = WorkbenchEditor)]
    pub fn diagnostic(
        handle: u32,
        source: &str,
        start: f64,
        end: f64,
        message: &str,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_namespace = WorkbenchEditor, js_name = focusSpan)]
    pub fn focus_span(handle: u32, source: &str, start: f64, end: f64) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_namespace = WorkbenchEditor,js_name=replaceBinding)]
    pub fn replace_binding(
        handle: u32,
        source: &str,
        start: u32,
        old: &str,
        replacement: &str,
        from: u32,
        to: u32,
    ) -> Result<bool, JsValue>;
    #[wasm_bindgen(catch, js_namespace = WorkbenchEditor)]
    pub fn destroy(handle: u32) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_namespace = WorkbenchEditor)]
    pub fn download(name: &str, text: &str) -> Result<(), JsValue>;
}
