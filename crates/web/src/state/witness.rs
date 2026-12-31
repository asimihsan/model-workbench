//! One original witness may survive edits to comparison-only choices.
//! The response is shared, and every other input change drops this slot.
use super::{AppState, Inputs};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(crate) struct OriginalWitness {
    response: Arc<Value>,
    settings: Arc<str>,
    step: usize,
    comparing: bool,
}

impl Inputs {
    fn only_comparison_changed(&self, mut before: Self) -> bool {
        if self == &before {
            return false;
        }
        before.alternative.clone_from(&self.alternative);
        before.observables.clone_from(&self.observables);
        before.contrast_mode.clone_from(&self.contrast_mode);
        self == &before
    }
}

impl AppState {
    fn current_witness(&self) -> Option<OriginalWitness> {
        let response = self.response.as_ref()?;
        let report = &response["report"];
        if self.stale()
            || response["ok"] != true
            || !matches!(report["kind"].as_str(), Some("check" | "replay"))
            || self.selected_step > report["witness"]["steps"].as_array()?.len()
        {
            return None;
        }
        Some(OriginalWitness {
            response: response.clone(),
            settings: self.checked_settings.clone(),
            step: self.selected_step,
            comparing: false,
        })
    }

    pub fn edit_inputs(&mut self, source_changed: bool, change: impl FnOnce(&mut Self)) {
        let saved = if source_changed {
            None
        } else {
            self.current_witness()
                .or_else(|| self.original.take())
                .map(|w| (self.inputs.clone(), w))
        };
        let fresh = !self.stale();
        self.invalidate();
        change(self);
        if let Some((before, witness)) = saved
            && self.inputs.only_comparison_changed(before)
        {
            // Comparison settings are absent from check and replay requests.
            // Never refresh a comparison or a previously stale response.
            if fresh
                && self
                    .response
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(r, &witness.response))
            {
                self.response_revision = Some(self.revision);
                self.status =
                    "Comparison settings changed. The original witness is still valid.".into();
            }
            self.original = Some(witness);
        }
    }

    pub fn replacing_result(&mut self, operation: &str) {
        if operation == "contrast" {
            self.original = self.current_witness().or_else(|| self.original.take());
            if let Some(w) = &mut self.original {
                // Comparison choices can change before the user finishes
                // stepping through the original. Ignore later side selections.
                if self
                    .response
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(r, &w.response))
                    && w.response["report"]["witness"]["steps"]
                        .as_array()
                        .is_some_and(|steps| self.selected_step <= steps.len())
                {
                    w.step = self.selected_step;
                }
                w.comparing = true;
            }
        } else {
            self.original = None;
        }
    }

    pub fn return_step(&self) -> Option<usize> {
        self.original
            .as_ref()
            .filter(|w| w.comparing)
            .map(|w| w.step)
    }

    pub fn restore_witness(&mut self) -> bool {
        if self.busy || self.return_step().is_none() {
            return false;
        }
        let Some(w) = self.original.take() else {
            return false;
        };
        self.response = Some(w.response);
        self.comparison_diagnostic = false;
        self.response_revision = Some(self.revision);
        self.selected_step = w.step;
        self.checked_settings = w.settings;
        self.contrast_detail = None;
        self.contrast_replay = None;
        self.continuation = Default::default();
        self.status = "Returned to the original witness without running another check.".into();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example(kind: &str, step: usize) -> AppState {
        AppState {
            response: Some(Arc::new(json!({"ok":true,"report":{
                "kind":kind,"witness":{"steps":[{},{}]},"trace":"original"
            }}))),
            response_revision: Some(0),
            selected_step: step,
            checked_settings: "original policy".into(),
            ..Default::default()
        }
    }

    #[test]
    fn comparison_choices_alone_preserve_each_original_occurrence() {
        for kind in ["check", "replay"] {
            for step in 0..=2 {
                for changes in 0..8 {
                    let mut state = example(kind, (step + 1) % 3);
                    if changes & 1 != 0 {
                        state.edit_inputs(false, |s| s.inputs.observables.push("stored".into()));
                    }
                    if changes & 2 != 0 {
                        state.edit_inputs(false, |s| s.inputs.alternative = "Safe".into());
                    }
                    if changes & 4 != 0 {
                        state.edit_inputs(false, |s| s.inputs.contrast_mode = "fairness".into());
                    }
                    assert!(!state.stale());
                    assert!(!state.restore_witness());
                    state.selected_step = step;
                    state.replacing_result("contrast");
                    state.response = None;
                    state.selected_step = 0;
                    state.checked_settings = "".into();
                    state.busy = true;
                    assert!(!state.restore_witness());
                    state.busy = false;
                    assert!(state.restore_witness());
                    assert_eq!(state.selected_step, step);
                    assert_eq!(&*state.checked_settings, "original policy");
                    assert_eq!(state.evidence("trace").as_deref(), Some("original"));
                    assert!(!state.restore_witness());
                }
            }
        }
    }

    #[test]
    fn changing_check_inputs_even_temporarily_drops_the_return() {
        for field in 0..10 {
            let mut state = example("check", 1);
            state.replacing_result("contrast");
            let initial = state.inputs.clone();
            state.edit_inputs(false, |s| {
                let i = &mut s.inputs;
                i.alternative = "Other".into();
                match field {
                    0 => i.source.push(' '),
                    1 => i.scenario = "Other".into(),
                    2 => i.property = "Other".into(),
                    3 => i.work_limit = "0".into(),
                    4 => i.solver = None,
                    5 => i.execution = "generic".into(),
                    6 => i.generation = "generic".into(),
                    7 => i.canonical_keys = "Client".into(),
                    8 | 9 => {
                        let slot = if field == 8 { &mut i.trace } else { &mut i.pin };
                        *slot = Some(super::super::Artifact {
                            text: Arc::new("{}".into()),
                            source_at_load: String::new(),
                        });
                    }
                    _ => unreachable!(),
                }
            });
            state.edit_inputs(false, |s| s.inputs = initial);
            state.replacing_result("contrast");
            assert!(!state.restore_witness());
        }
    }
}
