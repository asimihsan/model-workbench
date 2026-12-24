//! JavaScript adapter for the portable Workbench JSON API.
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn execute(request: &str) -> String {
    model_workbench::wire::execute_json(request)
}

/// Worker-owned session. Terminating the Worker drops the complete cache.
#[wasm_bindgen]
#[derive(Default)]
pub struct WorkbenchSession(model_workbench::wire::Session);

#[wasm_bindgen]
impl WorkbenchSession {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn execute(&mut self, request: &str) -> String {
        self.0.execute_json(request)
    }
}
