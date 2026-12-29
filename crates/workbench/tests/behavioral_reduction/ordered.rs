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

#[test]
fn ordered_queue_replacement_resolves_the_helpers_caller_bindings() {
    use model_workbench_core::Verdict;

    let source = include_str!("../../../../examples/ordered-request-queue/request_lifecycle.model");
    let document = prepare(source).unwrap();
    let limit = 1_000_000;
    let ordinary = check(&document, "Anonymous", "OneStagePerRequest", Some(limit)).unwrap();
    assert_eq!(ordinary.outcome, Outcome::Holds);
    assert_eq!(
        (ordinary.stats.states, ordinary.stats.named_edges),
        (31, 57)
    );
    let reduced = study_fixed_ordered_safety(
        &document,
        "Anonymous",
        "OneStagePerRequest",
        &["Request"],
        limit,
    )
    .unwrap();
    assert_eq!(reduced.outcome, ProjectionOutcome::Checked(Verdict::Holds));
    assert_eq!((reduced.stats.states, reduced.stats.named_edges), (7, 15));

    let wrong_stage = source.replace(
        "removeFirst(pending, ticket(r, Waiting))",
        "removeFirst(pending, ticket(r, Ready))",
    );
    let wrong_request = source
        .replace("advance(r: Request)", "advance(r: Request, other: Request)")
        .replace(
            "removeFirst(pending, ticket(r, Waiting))",
            "removeFirst(pending, ticket(other, Waiting))",
        );
    let optional_guard = source.replace(
        "when hasStage(r, Waiting)",
        "when hasStage(r, Waiting) or pending == []",
    );
    let eager_unused = source.replace(
        "action advance(r: Request) when hasStage(r, Waiting)",
        "fn canAdvance(r: Request, unused: Ticket): Bool = hasStage(r, Waiting)
           action advance(r: Request) when canAdvance(r, head(pending))",
    );
    let partial = prepare(&eager_unused).unwrap();
    let ordinary_error =
        check(&partial, "Anonymous", "OneStagePerRequest", Some(limit)).unwrap_err();
    assert!(ordinary_error.message.contains("EmptyHead"));
    for mutant in [wrong_stage, wrong_request, optional_guard, eager_unused] {
        let document = prepare(&mutant).unwrap();
        let reduced = study_fixed_ordered_safety(
            &document,
            "Anonymous",
            "OneStagePerRequest",
            &["Request"],
            limit,
        )
        .unwrap();
        assert_eq!(reduced.outcome, ProjectionOutcome::Unsupported);
        assert_eq!(reduced.stats.states, 0);
    }
}

#[test]
fn payload_transposition_follows_nested_constructor_fields() {
    use model_workbench::{OrderedEquivariance, audit_fixed_payload_transposition};

    let source = include_str!("../../../../examples/approval-recording/approval_recording.model");
    let document = prepare(source).unwrap();
    let limit = 1_000_000;
    let holds = "RecordedMatchesEndorsement";
    let ordinary = check(&document, "Review", holds, Some(limit)).unwrap();
    assert_eq!(ordinary.outcome, Outcome::Holds);
    assert_eq!((ordinary.stats.states, ordinary.stats.named_edges), (9, 8));
    let audit = |property, sort, variants, limit| {
        audit_fixed_payload_transposition(&document, "Review", property, sort, variants, limit)
    };
    let pair = ["FirstReviewer", "SecondReviewer"];
    let (agrees, work) = audit(holds, "Reviewer", pair, limit).unwrap();
    assert!(work > 0 && work < limit);
    assert_eq!(
        agrees,
        OrderedEquivariance::Agrees {
            states: 9,
            generators: 1
        }
    );
    assert_eq!(
        audit("NeverFirst", "Reviewer", pair, limit).unwrap().0,
        OrderedEquivariance::PropertyMismatch
    );
    assert_eq!(
        audit(holds, "Reviewer", ["Author", "FirstReviewer"], limit)
            .unwrap()
            .0,
        OrderedEquivariance::TransitionMismatch
    );
    assert_eq!(
        audit(holds, "Endorsement", ["Pending", "Endorsed"], limit)
            .unwrap_err()
            .kind,
        DiagnosticKind::Unsupported
    );
    assert_eq!(
        audit(holds, "Reviewer", pair, 1).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
    assert_eq!(
        audit(holds, "Reviewer", pair, work - 1).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
    assert_eq!(
        audit(holds, "Reviewer", pair, work).unwrap(),
        (agrees, work)
    );

    let payload = ["Bool"; 12].join(", ");
    let unused = (0..4)
        .map(|index| format!("enum Spare{index} {{ Extra{index}({payload}) }}"))
        .collect::<Vec<_>>()
        .join("\n");
    let expanded = source.replace("  var endorsement", &format!("{unused}\n  var endorsement"));
    let document = prepare(&expanded).unwrap();
    let (result, _) =
        audit_fixed_payload_transposition(&document, "Review", holds, "Reviewer", pair, limit)
            .unwrap();
    assert_eq!(result, agrees);
}

#[test]
fn audited_payload_representatives_keep_the_concrete_failure() {
    use model_workbench::{OrderedEquivariance, ProjectionCutoff, study_fixed_payload_safety};
    use model_workbench_core::Verdict;

    let document = prepare(include_str!(
        "../../../../examples/approval-recording/approval_recording.model"
    ))
    .unwrap();
    let study = |property, work| {
        study_fixed_payload_safety(
            &document,
            "Review",
            property,
            "Reviewer",
            ["FirstReviewer", "SecondReviewer"],
            work,
        )
        .unwrap()
    };
    let audit = |property| {
        model_workbench::audit_fixed_payload_transposition(
            &document,
            "Review",
            property,
            "Reviewer",
            ["FirstReviewer", "SecondReviewer"],
            1_000_000,
        )
        .unwrap()
    };
    let (holds, completed_work) = study("RecordedMatchesEndorsement", 1_000_000);
    assert_eq!(
        (holds.audit, holds.audit_work),
        audit("RecordedMatchesEndorsement")
    );
    assert!(completed_work > holds.audit_work);
    for budget in holds.audit_work..holds.audit_work + 4 {
        let (checked, _) = study("RecordedMatchesEndorsement", budget);
        assert_eq!(checked.audit, holds.audit);
        assert_eq!(checked.audit_work, holds.audit_work);
        let stopped = checked.reduced.unwrap();
        assert_eq!(stopped.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
        assert_eq!(stopped.cutoff, Some(ProjectionCutoff::Planning));
        assert_eq!(stopped.stats.states, 0);
    }
    assert_eq!(
        holds.audit,
        OrderedEquivariance::Agrees {
            states: 9,
            generators: 1
        }
    );
    let reduced = holds.reduced.unwrap();
    assert_eq!(reduced.outcome, ProjectionOutcome::Checked(Verdict::Holds));
    assert_eq!((reduced.stats.states, reduced.stats.named_edges), (5, 6));

    let (rejected, rejected_work) = study("NeverFirst", 1_000_000);
    assert_eq!(rejected.audit, OrderedEquivariance::PropertyMismatch);
    assert_eq!((rejected.audit, rejected.audit_work), audit("NeverFirst"));
    assert_eq!(rejected_work, rejected.audit_work);
    assert!(rejected.reduced.is_none());

    let (failure, exact) = study("NoReceipt", 1_000_000);
    assert_eq!((failure.audit, failure.audit_work), audit("NoReceipt"));
    let reduced = failure.reduced.unwrap();
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &reduced.outcome else {
        panic!("{reduced:?}");
    };
    assert_eq!(witness.edges.len(), 2);
    assert_eq!(witness.edges[0].name.as_ref(), "endorse");
    assert_eq!(witness.edges[1].name.as_ref(), "saveReceipt");
    assert!(reduced.replay_work > 0);
    let (interrupted, _) = study("NoReceipt", exact - 1);
    let interrupted = interrupted.reduced.unwrap();
    assert_eq!(
        interrupted.outcome,
        ProjectionOutcome::Checked(Verdict::Cutoff)
    );
    assert_eq!(interrupted.cutoff, Some(ProjectionCutoff::Replay));
    let (at_boundary, _) = study("NoReceipt", exact);
    assert_eq!(at_boundary.reduced.unwrap().outcome, reduced.outcome);
}

#[test]
fn typed_payload_certificate_matches_the_full_graph_reference() {
    use model_workbench::{study_fixed_certified_payload_safety, study_fixed_payload_safety};
    use model_workbench_core::Verdict;

    let document = prepare(include_str!(
        "../../../../examples/approval-recording/approval_recording.model"
    ))
    .unwrap();
    let pair = ["FirstReviewer", "SecondReviewer"];
    for property in ["RecordedMatchesEndorsement", "NoReceipt"] {
        let trial = study_fixed_certified_payload_safety(
            &document, "Review", property, "Reviewer", pair, 1_000_000,
        )
        .unwrap();
        let (reference, _) =
            study_fixed_payload_safety(&document, "Review", property, "Reviewer", pair, 1_000_000)
                .unwrap();
        let reference = reference.reduced.unwrap();
        assert_eq!(trial.outcome, reference.outcome);
        assert_eq!(trial.stats.states, reference.stats.states);
        assert_eq!(trial.stats.named_edges, reference.stats.named_edges);
        assert_eq!(trial.replay_work, reference.replay_work);
        assert!(trial.analysis_work > 0);
    }

    for (property, swap) in [
        ("NeverFirst", pair),
        ("RecordedMatchesEndorsement", ["Author", "FirstReviewer"]),
    ] {
        let refused = study_fixed_certified_payload_safety(
            &document, "Review", property, "Reviewer", swap, 1_000_000,
        )
        .unwrap();
        assert_eq!(refused.outcome, ProjectionOutcome::Unsupported);
        assert_eq!(refused.stats.states, 0);
    }
    let proof = study_fixed_certified_payload_safety(
        &document,
        "Review",
        "NoReceipt",
        "Reviewer",
        pair,
        1_000_000,
    )
    .unwrap();
    let stopped = study_fixed_certified_payload_safety(
        &document,
        "Review",
        "NoReceipt",
        "Reviewer",
        pair,
        proof.stats.work - 1,
    )
    .unwrap();
    assert_eq!(stopped.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
    assert_eq!(
        stopped.cutoff,
        Some(model_workbench::ProjectionCutoff::Replay)
    );
    let exact = study_fixed_certified_payload_safety(
        &document,
        "Review",
        "NoReceipt",
        "Reviewer",
        pair,
        proof.stats.work,
    )
    .unwrap();
    assert_eq!(exact.outcome, proof.outcome);
}

#[test]
fn typed_certificate_refuses_an_asymmetric_write_hidden_by_its_guard() {
    use model_workbench::{
        OrderedEquivariance, audit_fixed_payload_transposition,
        study_fixed_certified_payload_safety,
    };

    let source = include_str!("../../../../examples/approval-recording/approval_recording.model");
    let original = "receipt := Recorded(endorsement, true)";
    let changed = "receipt := if endorsement == Pending then Recorded(Endorsed(FirstReviewer, Overview), true) else Recorded(endorsement, true)";
    let mutant = source.replace(original, changed);
    assert_ne!(mutant, source);
    let document = prepare(&mutant).unwrap();
    let pair = ["FirstReviewer", "SecondReviewer"];
    let property = "RecordedMatchesEndorsement";
    let (reference, _) = audit_fixed_payload_transposition(
        &document, "Review", property, "Reviewer", pair, 1_000_000,
    )
    .unwrap();
    assert_eq!(
        reference,
        OrderedEquivariance::Agrees {
            states: 9,
            generators: 1
        }
    );
    let certificate = study_fixed_certified_payload_safety(
        &document, "Review", property, "Reviewer", pair, 1_000_000,
    )
    .unwrap();
    assert_eq!(certificate.outcome, ProjectionOutcome::Unsupported);
    assert_eq!(certificate.stats.states, 0);
}

#[test]
fn certified_symmetry_preserves_workspace_authorization_with_two_ordinary_roles() {
    use model_workbench::study_fixed_certified_payload_safety;
    use model_workbench_core::Verdict;

    let source = super::authorization(false).replace(
        "enum Role { Viewer, Administrator }",
        "enum Role { Viewer, Administrator, Auditor }",
    );
    assert!(source.contains("Administrator, Auditor"));
    let document = prepare(&source).unwrap();
    let property = "AuthorizationSafe";
    let ordinary = check(&document, "Repaired", property, Some(10_000_000)).unwrap();
    assert_eq!(ordinary.outcome, Outcome::Holds);
    assert_eq!(
        (ordinary.stats.states, ordinary.stats.named_edges),
        (309, 504)
    );
    let certificate = study_fixed_certified_payload_safety(
        &document,
        "Repaired",
        property,
        "Role",
        ["Viewer", "Auditor"],
        10_000_000,
    )
    .unwrap();
    assert_eq!(
        certificate.outcome,
        ProjectionOutcome::Checked(Verdict::Holds)
    );
    assert_eq!(
        (certificate.stats.states, certificate.stats.named_edges),
        (165, 282)
    );
}

#[test]
fn projected_symmetry_preserves_authorization_and_the_joint_promotion_failure() {
    use model_workbench::study_fixed_projected_payload_safety;
    use model_workbench_core::Verdict;

    let document = prepare(&super::authorization(true)).unwrap();
    let scope = ["Viewer", "Role2"];
    let allowance = 50_000_000;
    let reduced = study_fixed_projected_payload_safety(
        &document,
        "Repaired",
        "AuthorizationSafe",
        "Role",
        scope,
        allowance,
    )
    .unwrap();
    assert_eq!(reduced.outcome, ProjectionOutcome::Checked(Verdict::Holds));
    assert_eq!(
        (reduced.stats.states, reduced.stats.named_edges),
        (1573, 6862)
    );

    let interrupted = study_fixed_projected_payload_safety(
        &document,
        "Repaired",
        "AuthorizationSafe",
        "Role",
        scope,
        reduced.analysis_work - 1,
    )
    .unwrap();
    assert_eq!(
        interrupted.cutoff,
        Some(model_workbench::ProjectionCutoff::Planning)
    );
    assert_eq!(interrupted.stats.states, 0);
    assert_eq!(interrupted.stats.named_edges, 0);
    assert_eq!(interrupted.replay_work, 0);

    let failure = |limit| {
        study_fixed_projected_payload_safety(
            &document,
            "JointPromotion",
            "NoUnexpectedAdmin",
            "Role",
            scope,
            limit,
        )
        .unwrap()
    };
    let violation = failure(allowance);
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &violation.outcome else {
        panic!("{violation:?}");
    };
    assert_eq!(
        witness
            .edges
            .iter()
            .map(|edge| edge.name.as_ref())
            .collect::<Vec<_>>(),
        ["issue", "accept", "delegate", "review", "promote"]
    );
    assert!(violation.replay_work > 0);
    let before = failure(violation.stats.work - 1);
    assert_eq!(before.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
    assert_eq!(
        before.cutoff,
        Some(model_workbench::ProjectionCutoff::Replay)
    );
    assert_eq!(failure(violation.stats.work).outcome, violation.outcome);
}

#[test]
fn projected_authorization_classes_combine_and_preserve_the_joint_control() {
    use model_workbench::study_fixed_projected_payload_classes;
    use model_workbench_core::Verdict;

    let source = super::authorization(true)
        .replace("U0, U1, U2", "U0, U1, U2, U3")
        .replace("space0, space1", "space0, space1, space2")
        .replace(
            "channel0, channel1, channel2",
            "channel0, channel1, channel2, channel3",
        )
        .replace("Administrator, Role2", "Administrator, Role2, Role3")
        .replace("channel2: space0", "channel2: space2, channel3: space0");
    let document = prepare(&source).unwrap();
    let users = ("User", &["U3", "U2"][..]);
    let roles = ("Role", &["Role3", "Role2"][..]);
    let all_ordinary = ("Role", &["Viewer", "Role3", "Role2"][..]);
    let limit = 2_000_000_000;
    for (groups, counts) in [
        ([users, roles], (9_389, 40_675)),
        ([all_ordinary, users], (4_145, 18_695)),
    ] {
        let report = study_fixed_projected_payload_classes(
            &document,
            "Repaired",
            "AuthorizationSafe",
            &groups,
            limit,
        )
        .unwrap();
        assert_eq!(report.outcome, ProjectionOutcome::Checked(Verdict::Holds));
        assert_eq!((report.stats.states, report.stats.named_edges), counts);
    }

    // JointPromotion retains the flattened endorsements. The User swap's
    // lift is then visible on a sort outside the first-occurrence key.
    let unsupported = study_fixed_projected_payload_classes(
        &document,
        "JointPromotion",
        "NoUnexpectedAdmin",
        &[users, roles],
        limit,
    )
    .unwrap();
    assert_eq!(unsupported.outcome, ProjectionOutcome::Unsupported);
    assert_eq!(unsupported.stats.states, 0);
    let violation = study_fixed_projected_payload_classes(
        &document,
        "JointPromotion",
        "NoUnexpectedAdmin",
        &[roles],
        limit,
    )
    .unwrap();
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = violation.outcome else {
        panic!("{violation:?}");
    };
    assert_eq!(witness.edges.len(), 5);
    assert!(violation.replay_work > 0);
}

#[test]
fn projected_transition_reuse_preserves_the_small_graph_and_joint_replay() {
    use model_workbench::{
        study_fixed_projected_payload_classes, study_fixed_projected_payload_reuse,
    };
    use model_workbench_core::Verdict;

    let document = prepare(&super::authorization(true)).unwrap();
    let groups = &[("Role", &["Viewer", "Role2"][..])];
    let limit = 50_000_000;
    let study = study_fixed_projected_payload_reuse(
        &document,
        "Repaired",
        "AuthorizationSafe",
        groups,
        limit,
    )
    .unwrap();
    assert_eq!(
        study.reference.outcome,
        ProjectionOutcome::Checked(Verdict::Holds)
    );
    assert_eq!(
        (
            study.reference.stats.states,
            study.reference.stats.named_edges
        ),
        (1_573, 6_862)
    );
    let counts = study.counts.unwrap();
    assert_eq!(
        (counts.retained_keys, counts.retained_ordinals),
        (4_682, 11_392)
    );
    assert_eq!(
        counts
            .actions
            .iter()
            .flatten()
            .map(|row| row.repeated)
            .sum::<u64>(),
        11_048,
    );
    assert!(
        counts
            .actions
            .iter()
            .flatten()
            .all(|row| row.untracked == 0)
    );
    let keys = counts
        .actions
        .iter()
        .flatten()
        .map(|row| {
            assert!(
                row.empty <= row.completed && row.repeated_generation_work <= row.generation_work
            );
            row.completed - row.repeated - row.untracked
        })
        .sum::<u64>();
    assert_eq!(keys, counts.retained_keys as u64);
    assert!(counts.actions.iter().flatten().any(|row| row.repeated > 0));
    assert_eq!(
        counts
            .actions
            .iter()
            .flatten()
            .map(|row| row.named_edges)
            .sum::<u64>(),
        study.reference.stats.named_edges,
    );

    let run = |limit| {
        study_fixed_projected_payload_classes(
            &document,
            "JointPromotion",
            "NoUnexpectedAdmin",
            groups,
            limit,
        )
        .unwrap()
    };
    let completed = run(limit);
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &completed.outcome else {
        panic!("{completed:?}");
    };
    assert_eq!(
        witness
            .edges
            .iter()
            .map(|edge| edge.name.as_ref())
            .collect::<Vec<_>>(),
        ["issue", "accept", "delegate", "review", "promote"],
    );
    let interrupted = completed.stats.work - 1;
    assert_eq!(
        run(interrupted).cutoff,
        Some(model_workbench::ProjectionCutoff::Replay)
    );
    for work in [interrupted, interrupted + 1] {
        let reference = run(work);
        let observed = study_fixed_projected_payload_reuse(
            &document,
            "JointPromotion",
            "NoUnexpectedAdmin",
            groups,
            work,
        )
        .unwrap();
        assert_eq!(observed.reference.outcome, reference.outcome);
        assert_eq!(observed.reference.cutoff, reference.cutoff);
        assert_eq!(observed.reference.stats.work, reference.stats.work);
        assert_eq!(observed.reference.replay_work, reference.replay_work);
        assert!(observed.counts.is_some());
    }
}

#[test]
fn empty_group_cache_preserves_joint_promotion_and_its_replay_budget() {
    use model_workbench::{
        ProjectionCutoff, study_fixed_projected_payload_classes,
        study_fixed_projected_payload_empty_cache,
    };
    use model_workbench_core::Verdict;

    let document = prepare(&super::authorization(true)).unwrap();
    let groups: &[(&str, &[&str])] = &[("Role", &["Viewer", "Role2"])];
    let check = |budget| {
        study_fixed_projected_payload_classes(
            &document,
            "JointPromotion",
            "NoUnexpectedAdmin",
            groups,
            budget,
        )
        .unwrap()
    };
    let cached = |budget| {
        study_fixed_projected_payload_empty_cache(
            &document,
            "JointPromotion",
            "NoUnexpectedAdmin",
            groups,
            budget,
        )
        .unwrap()
    };
    let expected = check(5_000_000);
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &expected.outcome else {
        panic!("expected a checked JointPromotion failure");
    };
    let names: Vec<_> = witness
        .edges
        .iter()
        .map(|edge| edge.name.as_ref())
        .collect();
    assert_eq!(names, ["issue", "accept", "delegate", "review", "promote"]);
    assert!(expected.replay_work > 0);

    let limit = expected.stats.work;
    let exact = cached(limit);
    assert!(exact.cache.unwrap().hits > 0);
    assert_eq!(exact.reference.outcome, expected.outcome);
    assert_eq!(exact.reference.stats, expected.stats);
    assert_eq!(exact.reference.replay_work, expected.replay_work);

    let short = cached(limit - 1);
    assert!(short.cache.unwrap().hits > 0);
    assert_eq!(short.reference.cutoff, Some(ProjectionCutoff::Replay));
    assert_eq!(
        short.reference.outcome,
        ProjectionOutcome::Checked(Verdict::Cutoff)
    );
    let ordinary = check(limit - 1);
    assert_eq!(short.reference.stats, ordinary.stats);
    assert_eq!(short.reference.replay_work, ordinary.replay_work);
}
