//! Profile state retention in a completed safety search and a temporal replay.

use model_workbench::{Diagnostic, Document, Outcome, check, encode_trace, prepare, replay};

const REPEATS: u64 = 8;
const TWO_PHASE: &str = include_str!("../../../examples/two-phase-commit/two_phase_commit.model");
const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

#[inline(never)]
fn exercise(safety: &Document, temporal: &Document) -> Result<(), Diagnostic> {
    let report = check(safety, "Safe", "Consistent", None)?;
    assert_eq!(report.outcome, Outcome::Holds);
    assert_eq!(
        (report.stats.states, report.stats.named_edges),
        (1_568, 7_393)
    );

    let report = check(temporal, "Weak", "NoStarvation", None)?;
    assert_eq!(report.outcome, Outcome::Violation);
    assert_eq!((report.stats.states, report.stats.named_edges), (8, 14));
    let trace = encode_trace(&report)?;
    let replayed = replay(temporal, &trace, None)?;
    assert_eq!(report.witness.as_ref(), Some(&replayed.witness));
    Ok(())
}

fn main() -> Result<(), Diagnostic> {
    let safety = prepare(&TWO_PHASE.replace("exactly 2", "exactly 4"))?;
    let temporal = prepare(FAIR_LOCK)?;
    for _ in 0..REPEATS {
        exercise(&safety, &temporal)?;
    }
    println!(
        "{{\"workload\":\"visited-state-checks-v1\",\"repeats\":{REPEATS},\"safety_states\":1568,\"safety_edges\":7393,\"temporal_states\":8,\"temporal_edges\":14,\"temporal_replay\":true}}"
    );
    Ok(())
}
