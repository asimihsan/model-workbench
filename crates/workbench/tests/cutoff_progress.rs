use model_workbench::{CheckOptions, Outcome, check_with_options, check_with_progress, prepare};

const TWO_PHASE_COMMIT: &str =
    include_str!("../../../examples/two-phase-commit/two_phase_commit.model");
const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

fn limit(work: u64) -> CheckOptions {
    CheckOptions {
        work_limit: Some(work),
        ..CheckOptions::default()
    }
}

#[test]
fn invariant_cutoff_exposes_known_progress_without_changing_the_report() {
    let document = prepare(TWO_PHASE_COMMIT).unwrap();
    let complete = check_with_options(&document, "Safe", "Consistent", &CheckOptions::default())
        .expect("complete safety check");
    assert_eq!(complete.outcome, Outcome::Holds);

    let options = limit(complete.stats.work / 2);
    let observed = check_with_progress(&document, "Safe", "Consistent", None, &options);
    let result = observed.result.unwrap();
    let ordinary = check_with_options(&document, "Safe", "Consistent", &options).unwrap();
    assert_eq!(result.outcome, Outcome::Cutoff);
    assert_eq!(result.outcome, ordinary.outcome);
    assert_eq!(result.stats, ordinary.stats);
    assert_eq!(result.witness, ordinary.witness);
    let snapshot = observed.progress.unwrap();
    assert_eq!(snapshot.completed_instances, 0);
    let active = snapshot.active.unwrap();
    assert!(active.initial_states_complete);
    assert_eq!(active.discovered, result.stats.states);
    assert_eq!(
        active.discovered,
        active.fully_expanded + active.waiting + u64::from(active.partial_source.is_some())
    );
    assert!(!active.recent_checked_layers.is_empty());

    let observed = check_with_progress(
        &document,
        "Safe",
        "Consistent",
        None,
        &CheckOptions::default(),
    );
    assert_eq!(observed.result.unwrap().outcome, Outcome::Holds);
    assert!(observed.progress.is_none());
}

#[test]
fn temporal_cutoff_and_selection_error_do_not_claim_invariant_progress() {
    let document = prepare(FAIR_LOCK).unwrap();
    let options = limit(1);
    let observed = check_with_progress(&document, "Weak", "NoStarvation", None, &options);
    let result = observed.result.unwrap();
    let ordinary = check_with_options(&document, "Weak", "NoStarvation", &options).unwrap();
    assert_eq!(result.outcome, Outcome::Cutoff);
    assert_eq!(result.stats, ordinary.stats);
    assert!(observed.progress.is_none());

    let observed = check_with_progress(&document, "Missing", "NoStarvation", None, &options);
    assert_eq!(
        observed.result.unwrap_err(),
        check_with_options(&document, "Missing", "NoStarvation", &options).unwrap_err()
    );
    assert!(observed.progress.is_none());
}

#[test]
fn temporal_phase_is_separate_from_the_invariant_snapshot() {
    use model_workbench::{CutoffProgress, TemporalCutoffPhase, check_with_cutoff_progress};

    let document = prepare(FAIR_LOCK).unwrap();
    let complete =
        check_with_options(&document, "Weak", "NoStarvation", &CheckOptions::default()).unwrap();
    assert_eq!(complete.outcome, Outcome::Violation);

    let options = limit(complete.stats.work - 1);
    let observed = check_with_cutoff_progress(&document, "Weak", "NoStarvation", None, &options);
    let ordinary = check_with_options(&document, "Weak", "NoStarvation", &options).unwrap();
    let actual = observed.result.unwrap();
    assert_eq!(actual.outcome, Outcome::Cutoff);
    assert_eq!(actual.stats, ordinary.stats);
    assert_eq!(actual.witness, ordinary.witness);
    assert_eq!(
        observed.progress,
        Some(CutoffProgress::Temporal(TemporalCutoffPhase::Witness))
    );
    assert!(
        check_with_progress(&document, "Weak", "NoStarvation", None, &options)
            .progress
            .is_none()
    );

    let observed = check_with_cutoff_progress(&document, "Weak", "NoStarvation", None, &limit(1));
    assert_eq!(observed.result.unwrap().outcome, Outcome::Cutoff);
    assert!(observed.progress.is_none());
}
