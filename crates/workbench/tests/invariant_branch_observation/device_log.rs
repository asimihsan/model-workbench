use model_workbench::{
    CheckOptions, Coverage, ExecutionMode, GenerationMode, Outcome, check_with_options,
    observe_invariant_branches, prepare,
};

use super::{ordinary, range};

pub(super) const DEVICE_LOG: &str = include_str!("../fixtures/device_log.model");
pub(super) const IMPLICATION: &str =
    "(not below(position, number(e)) and write == Idle) implies e in stored";

#[test]
fn branch_probe_preserves_certified_initialization_within_a_practical_budget() {
    let document = prepare(DEVICE_LOG).unwrap();
    let span = range(DEVICE_LOG, IMPLICATION);
    let budget = 1_000_000;
    let ordinary = |limit| {
        check_with_options(&document, "Proposed", "NothingSkipped", &ordinary(limit)).unwrap()
    };
    let enumerated = |limit| {
        check_with_options(
            &document,
            "Proposed",
            "NothingSkipped",
            &CheckOptions {
                work_limit: limit,
                execution: ExecutionMode::Enumerate,
                generation: GenerationMode::Generic,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let complete = ordinary(Some(budget));
    assert_eq!(complete.outcome, Outcome::Holds);
    assert!(complete.execution.direct_initialization);
    assert_eq!(complete.coverage, Coverage::Labeled);

    let observed = observe_invariant_branches(
        &document,
        "Proposed",
        "NothingSkipped",
        span.clone(),
        Some(budget),
    )
    .unwrap();
    assert!(observed.exhaustive);
    assert_eq!(observed.check.stats, complete.stats);

    let work = complete.stats.work;
    for limit in [work - 1, work, work + 1] {
        let baseline = ordinary(Some(limit));
        let observed = observe_invariant_branches(
            &document,
            "Proposed",
            "NothingSkipped",
            span.clone(),
            Some(limit),
        )
        .unwrap();
        assert_eq!(observed.check.outcome, baseline.outcome);
        assert_eq!(observed.check.execution, baseline.execution);
        assert_eq!(observed.check.stats, baseline.stats);
        assert_eq!(observed.check.coverage, baseline.coverage);
        assert_eq!(observed.check.engine, baseline.engine);
        assert_eq!(observed.exhaustive, limit >= work);
        if observed.exhaustive {
            assert_eq!(observed.entered, 0b11);
        }
    }

    assert_eq!(enumerated(Some(budget)).outcome, Outcome::Cutoff);
    let reference = enumerated(None);
    assert_eq!(reference.outcome, complete.outcome);
    assert_eq!(reference.coverage, complete.coverage);
    assert_eq!(reference.stats.states, complete.stats.states);
    assert_eq!(reference.stats.named_edges, complete.stats.named_edges);
    assert!(reference.stats.work > budget);
}
