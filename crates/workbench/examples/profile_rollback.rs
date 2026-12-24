//! Profile a fixed check and replay of the public-facing Rollback model.

use model_workbench::{Diagnostic, Outcome, check, encode_trace, prepare, replay};

const REPEATS: u64 = 256;
const PROPERTY: &str = "ConvergedWhenQuiescent";
const MODEL: &str = include_str!("../../../examples/rollback/rollback.model");

#[inline(never)]
fn check_and_replay() -> Result<(u64, u64), Diagnostic> {
    let document = prepare(MODEL)?;
    let report = check(&document, "reorderable", PROPERTY, None)?;
    assert_eq!(report.outcome, Outcome::Violation);
    let witness = report.witness.as_ref().expect("a violation has a witness");
    assert_eq!(witness.steps.len(), 4);
    let trace = encode_trace(&report)?;
    let replayed = replay(&document, &trace, None)?;
    assert_eq!(replayed.witness, *witness);
    Ok((report.stats.work, replayed.work))
}

fn main() -> Result<(), Diagnostic> {
    let expected = check_and_replay()?;
    for _ in 1..REPEATS {
        assert_eq!(check_and_replay()?, expected);
    }
    let (check_work, replay_work) = expected;
    println!(
        "{{\"workload\":\"rollback-check-replay-v1\",\"repeats\":{REPEATS},\"check_work\":{check_work},\"replay_work\":{replay_work}}}"
    );
    Ok(())
}
