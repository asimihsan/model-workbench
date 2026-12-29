use model_workbench::{
    ProjectionCutoff, ProjectionOutcome, ProjectionVerdict, prepare, study_fixed_safety_projection,
    study_fixed_safety_projection_empty_cache,
};

#[test]
fn inbox_projection_preserves_safety_and_strict_replay_with_empty_cache() {
    let source = include_str!("../../../../examples/durable-inbox/durable_inbox.model");
    let document = prepare(source).unwrap();
    for scenario in ["Safe", "Forgotten"] {
        let original =
            study_fixed_safety_projection(&document, scenario, "AtMostOnce", 5_000_000).unwrap();
        if scenario == "Safe" {
            assert_eq!(
                original.outcome,
                ProjectionOutcome::Checked(ProjectionVerdict::Holds)
            );
            assert_eq!(
                (original.stats.states, original.stats.named_edges),
                (27, 72)
            );
        } else {
            assert!(matches!(
                &original.outcome,
                ProjectionOutcome::Checked(ProjectionVerdict::Violation(_))
            ));
            assert!(original.replay_work > 0);
        }
        let exact = study_fixed_safety_projection_empty_cache(
            &document,
            scenario,
            "AtMostOnce",
            original.stats.work,
        )
        .unwrap();
        assert_eq!(exact.reference.outcome, original.outcome, "{scenario}");
        assert_eq!(exact.reference.stats, original.stats, "{scenario}");
        assert_eq!(
            exact.reference.replay_work, original.replay_work,
            "{scenario}"
        );
        assert!(exact.cache.unwrap().hits > 0, "{scenario}");

        let limit = original.stats.work - 1;
        let short =
            study_fixed_safety_projection_empty_cache(&document, scenario, "AtMostOnce", limit)
                .unwrap();
        let uncached =
            study_fixed_safety_projection(&document, scenario, "AtMostOnce", limit).unwrap();
        assert_eq!(
            short.reference.outcome,
            ProjectionOutcome::Checked(ProjectionVerdict::Cutoff)
        );
        assert_eq!(short.reference.cutoff, uncached.cutoff);
        assert_eq!(short.reference.stats, uncached.stats);
        assert_eq!(short.reference.replay_work, uncached.replay_work);
        if scenario == "Forgotten" {
            assert_eq!(short.reference.cutoff, Some(ProjectionCutoff::Replay));
        }
    }
}

#[test]
fn a_unique_guard_projection_retains_an_empty_result_without_counting_a_hit() {
    let source = r#"
model UniqueGuard {
  var ready: Bool
  init { true }
  action finish() when ready { ready := false }
  invariant BooleanState = ready or not ready
  scenario Demo {}
  check BooleanState in Demo
}
"#;
    let document = prepare(source).unwrap();
    let original =
        study_fixed_safety_projection(&document, "Demo", "BooleanState", 5_000_000).unwrap();
    let cached = study_fixed_safety_projection_empty_cache(
        &document,
        "Demo",
        "BooleanState",
        original.stats.work,
    )
    .unwrap();
    assert_eq!(
        original.outcome,
        ProjectionOutcome::Checked(ProjectionVerdict::Holds)
    );
    assert_eq!(cached.reference.outcome, original.outcome);
    assert_eq!(cached.reference.stats, original.stats);
    assert_eq!(
        (
            cached.reference.stats.states,
            cached.reference.stats.named_edges
        ),
        (2, 1)
    );
    let cache = cached.cache.unwrap();
    assert_eq!((cache.hits, cache.charged_work), (0, 0));
    assert_eq!((cache.retained_keys, cache.retained_ordinals), (1, 1));
}
