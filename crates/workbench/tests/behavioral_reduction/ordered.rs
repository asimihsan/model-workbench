use model_workbench::{
    DiagnosticKind, Outcome, ProjectionOutcome, check, prepare, study_fixed_ordered_safety,
};

#[test]
fn ordered_request_queue_preserves_the_fifo_graph_and_duplicate_failure() {
    use model_workbench_core::Verdict;

    let document = prepare(include_str!(
        "../../../../examples/ordered-request-queue/ordered_request_queue.model"
    ))
    .unwrap();
    let scope = &["Request"];
    let limit = 1_000_000;
    for (scenario, property, full_counts, reduced_counts) in [
        ("Open", "WithinCapacity", (13, 24), (4, 9)),
        ("Deduplicated", "NoDuplicates", (10, 18), (3, 7)),
        ("Paused", "NoDuplicates", (1, 0), (1, 0)),
    ] {
        let ordinary = check(&document, scenario, property, Some(limit)).unwrap();
        assert_eq!(ordinary.outcome, Outcome::Holds);
        assert_eq!(
            (ordinary.stats.states, ordinary.stats.named_edges),
            full_counts
        );
        let reduced =
            study_fixed_ordered_safety(&document, scenario, property, scope, limit).unwrap();
        assert_eq!(reduced.outcome, ProjectionOutcome::Checked(Verdict::Holds));
        assert_eq!(
            (reduced.stats.states, reduced.stats.named_edges),
            reduced_counts
        );
    }
    let reduced =
        study_fixed_ordered_safety(&document, "Open", "NoDuplicates", scope, limit).unwrap();
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = reduced.outcome else {
        panic!("{reduced:?}");
    };
    assert!(reduced.replay_work > 0);
    assert_eq!(witness.edges.len(), 2);
    assert!(
        witness
            .edges
            .iter()
            .all(|edge| edge.name.as_ref() == "submit")
    );
    assert_eq!(witness.edges[0].bindings, witness.edges[1].bindings);

    for (scenario, scopes) in [
        ("Named", &["Request"][..]),
        ("Open", &["Request", "Request"][..]),
        ("Open", &["Missing"][..]),
        ("Open", &[][..]),
    ] {
        let error =
            study_fixed_ordered_safety(&document, scenario, "WithinCapacity", scopes, limit)
                .unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Unsupported);
    }
}

#[test]
fn ordered_removal_cannot_use_a_guard_about_a_different_binding() {
    let source =
        include_str!("../../../../examples/ordered-request-queue/ordered_request_queue.model")
            .replace("deliver(r: Request)", "deliver(r: Request, other: Request)")
            .replace("removeFirst(pending, r)", "removeFirst(pending, other)");
    let document = prepare(&source).unwrap();
    let inspected =
        study_fixed_ordered_safety(&document, "Open", "WithinCapacity", &["Request"], 1_000_000)
            .unwrap();
    assert_eq!(inspected.outcome, ProjectionOutcome::Unsupported);
}
