//! Optional aggregation. Clocks and allocator callbacks remain outside the engine.
use serde_json::{Value, json};

#[cfg(feature = "phase-events")]
mod enabled {
    use super::*;
    use model_workbench::observe::Event;
    use std::{
        cell::RefCell,
        collections::{BTreeMap, BTreeSet},
        rc::Rc,
        time::Instant,
    };

    struct Frame {
        phase: String,
        start: Instant,
        children: u128,
    }
    #[derive(Default)]
    struct State {
        stack: Vec<Frame>,
        totals: BTreeMap<String, (u64, u128, u128)>,
        snapshots: BTreeSet<String>,
        errors: Vec<String>,
    }
    pub fn collect<T>(f: impl FnOnce() -> T) -> (T, Value) {
        let state = Rc::new(RefCell::new(State::default()));
        let observed = state.clone();
        let result = model_workbench::observe::with_observer(
            Rc::new(move |event| {
                let now = Instant::now();
                match event {
                    Event::Begin(phase) => {
                        observed.borrow_mut().stack.push(Frame {
                            phase: format!("{phase:?}"),
                            start: now,
                            children: 0,
                        });
                    }
                    Event::End(phase) => {
                        let mut state = observed.borrow_mut();
                        let Some(frame) = state.stack.pop() else {
                            state.errors.push("unbalanced phase end".into());
                            return;
                        };
                        if frame.phase != format!("{phase:?}") {
                            state.errors.push("mismatched phase end".into());
                            return;
                        }
                        let inclusive = now.duration_since(frame.start).as_nanos();
                        let exclusive = inclusive.saturating_sub(frame.children);
                        let total = state.totals.entry(frame.phase.clone()).or_default();
                        total.0 += 1;
                        total.1 += inclusive;
                        total.2 += exclusive;
                        if let Some(parent) = state.stack.last_mut() {
                            parent.children += inclusive;
                        }
                        let snapshot = state.snapshots.insert(frame.phase.clone());
                        drop(state);
                        // At most one snapshot per phase, even if successors emit many scopes.
                        if snapshot
                            && let Err(error) = crate::heap::snapshot(&frame.phase.to_lowercase())
                        {
                            observed.borrow_mut().errors.push(error);
                        }
                    }
                }
            }),
            f,
        );
        let state = state.borrow();
        let entries: BTreeMap<_,_> = state.totals.iter().map(|(name,(calls,inclusive,exclusive))| {
            (name, json!({"calls": calls.to_string(), "inclusive_ns": inclusive.to_string(), "exclusive_ns": exclusive.to_string()}))
        }).collect();
        (
            result,
            json!({"enabled":true,"phases":entries,"errors":state.errors,"balanced":state.stack.is_empty()}),
        )
    }
}

pub fn collect<T>(f: impl FnOnce() -> T) -> (T, Value) {
    #[cfg(feature = "phase-events")]
    {
        enabled::collect(f)
    }
    #[cfg(not(feature = "phase-events"))]
    {
        (f(), json!({"enabled":false,"phases":{}}))
    }
}

#[cfg(all(test, feature = "phase-events"))]
mod tests {
    #[test]
    fn nested_scope_exclusive_times_do_not_double_count() {
        use model_workbench::observe::{Phase, span};
        let (_, data) = super::collect(|| {
            let _outer = span(Phase::Generation);
            let _inner = span(Phase::Initialization);
        });
        let phases = &data["phases"];
        let get = |phase: &str, key: &str| {
            phases[phase][key]
                .as_str()
                .unwrap()
                .parse::<u128>()
                .unwrap()
        };
        assert!(data["balanced"].as_bool().unwrap());
        assert!(get("Generation", "inclusive_ns") >= get("Initialization", "inclusive_ns"));
        assert_eq!(
            get("Generation", "inclusive_ns"),
            get("Generation", "exclusive_ns") + get("Initialization", "inclusive_ns")
        );
    }
}
