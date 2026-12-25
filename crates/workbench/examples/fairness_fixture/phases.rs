//! Separate instrumented diagnostics. Avoid clocks in the Valgrind workload.

use model_workbench::{
    Diagnostic,
    observe::{Event, Phase, with_observer},
};
use serde_json::json;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, time::Instant};

use super::Measurement;

struct Frame {
    phase: Phase,
    start: Instant,
    children: u128,
}

#[derive(Default)]
struct Phases {
    stack: Vec<Frame>,
    totals: BTreeMap<Phase, (u64, u128, u128)>,
    invalid: bool,
}

impl Phases {
    fn record(&mut self, event: Event) {
        let now = Instant::now();
        match event {
            Event::Begin(phase) => self.stack.push(Frame {
                phase,
                start: now,
                children: 0,
            }),
            Event::End(phase) => {
                let Some(frame) = self.stack.pop() else {
                    self.invalid = true;
                    return;
                };
                let inclusive = now.duration_since(frame.start).as_nanos();
                if frame.phase != phase || frame.children > inclusive {
                    self.invalid = true;
                    return;
                }
                let row = self.totals.entry(phase).or_default();
                row.0 += 1;
                row.1 += inclusive;
                row.2 += inclusive - frame.children;
                if let Some(parent) = self.stack.last_mut() {
                    parent.children += inclusive;
                }
            }
        }
    }
}

pub(super) fn run(
    name: &str,
    workload: impl FnOnce() -> Result<Measurement, Diagnostic>,
) -> Result<(), Diagnostic> {
    let phases = Rc::new(RefCell::new(Phases::default()));
    let observed = Rc::clone(&phases);
    let start = Instant::now();
    let measurement = with_observer(
        Rc::new(move |event| observed.borrow_mut().record(event)),
        workload,
    )?;
    let elapsed_ns = start.elapsed().as_nanos();
    let phases = phases.borrow();
    assert!(phases.stack.is_empty() && !phases.invalid);
    for phase in [
        Phase::ComparisonPreflight,
        Phase::Declarations,
        Phase::Elaborate,
        Phase::TemporalGraph,
        Phase::TemporalSuffix,
        Phase::TemporalScc,
        Phase::TemporalWitness,
        Phase::Replay,
    ] {
        assert!(
            phases.totals.contains_key(&phase),
            "missing phase {phase:?}"
        );
    }
    assert_eq!(
        phases.totals[&Phase::Declarations].0,
        phases.totals[&Phase::ComparisonPreflight].0 + phases.totals[&Phase::Replay].0,
        "each comparison and replay should read declarations once"
    );
    let rows: BTreeMap<_, _> = phases.totals.iter().map(|(phase, (calls, inclusive, exclusive))| {
        (
            format!("{phase:?}"),
            json!({"calls": calls, "inclusive_ns": inclusive.to_string(), "exclusive_ns": exclusive.to_string()}),
        )
    }).collect();
    println!(
        "P05_FAIRNESS_PHASES {}",
        json!({
            "model": name, "elapsed_ns": elapsed_ns.to_string(), "measurement": measurement, "phases": rows,
        })
    );
    Ok(())
}
