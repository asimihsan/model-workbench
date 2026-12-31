#![cfg(all(
    feature = "behavioral-reduction-study",
    not(feature = "branch-observation-study")
))]

use model_workbench::{
    DiagnosticKind, Outcome, ProjectionOutcome, audit_fixed_safety_dependencies, check,
    encode_trace, prepare, replay, study_fixed_safety_projection,
};

fn authorization(small: bool) -> String {
    let mut source =
        include_str!("../../../examples/authorization-scale/workspace.model.in").to_owned();
    let replacement = if small {
        [
            "U0, U1, U2",
            "space0, space1",
            "channel0, channel1, channel2",
            ", Role2",
            "channel0: space0, channel1: space1, channel2: space0",
            "violation",
        ]
    } else {
        [
            "U0, U1",
            "space0",
            "channel0, channel1",
            "",
            "channel0: space0, channel1: space0",
            "holds",
        ]
    };
    for (marker, value) in [
        "@@USERS@@",
        "@@WORKSPACES@@",
        "@@CHANNELS@@",
        "@@EXTRA_ROLES@@",
        "@@HOME@@",
        "@@CROSS_VERDICT@@",
    ]
    .into_iter()
    .zip(replacement)
    {
        assert_eq!(source.matches(marker).count(), 1);
        source = source.replace(marker, value);
    }
    source
}

#[test]
fn repaired_policy_omits_approvals_that_joint_promotion_needs() {
    let document = prepare(&authorization(true)).unwrap();
    let (repaired, _) =
        audit_fixed_safety_dependencies(&document, "Repaired", "AuthorizationSafe", 65_536)
            .unwrap();
    let repaired = repaired.unwrap();
    assert_eq!(repaired.required_state, ["invitations", "grants"]);
    assert!(
        repaired
            .fixed_disabled_actions
            .iter()
            .any(|action| action == "promote")
    );

    let (joint, _) =
        audit_fixed_safety_dependencies(&document, "JointPromotion", "NoUnexpectedAdmin", 65_536)
            .unwrap();
    let joint = joint.unwrap();
    assert_eq!(
        joint.required_state,
        ["invitations", "grants", "delegated", "reviewed"]
    );
    assert!(
        !joint
            .fixed_disabled_actions
            .iter()
            .any(|action| action == "promote")
    );

    let ordinary = check(
        &document,
        "JointPromotion",
        "NoUnexpectedAdmin",
        Some(50_000_000),
    )
    .unwrap();
    assert_eq!(ordinary.outcome, Outcome::Violation);
    let verified = replay(
        &document,
        &encode_trace(&ordinary).unwrap(),
        Some(1_000_000),
    )
    .unwrap();
    let actions: Vec<_> = verified
        .witness
        .steps
        .iter()
        .map(|step| step.action.as_str())
        .collect();
    assert_eq!(
        actions,
        ["issue", "accept", "delegate", "review", "promote"]
    );
}

#[test]
fn projected_authorization_retains_ordinary_scope_and_concrete_failure() {
    use model_workbench_core::Verdict;

    let tiny = prepare(&authorization(false)).unwrap();
    let ordinary = check(&tiny, "Repaired", "AuthorizationSafe", Some(10_000_000)).unwrap();
    assert_eq!(ordinary.outcome, Outcome::Holds);
    assert_eq!(
        (ordinary.stats.states, ordinary.stats.named_edges),
        (93, 144)
    );
    let experiment =
        study_fixed_safety_projection(&tiny, "Repaired", "AuthorizationSafe", 10_000_000).unwrap();
    assert_eq!(
        experiment.outcome,
        ProjectionOutcome::Checked(Verdict::Holds)
    );
    assert_eq!(
        (experiment.stats.states, experiment.stats.named_edges),
        (13, 32)
    );

    let small = prepare(&authorization(true)).unwrap();
    let experiment =
        study_fixed_safety_projection(&small, "JointPromotion", "NoUnexpectedAdmin", 50_000_000)
            .unwrap();
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = experiment.outcome else {
        panic!("{experiment:?}");
    };
    assert!(experiment.replay_work > 0);
    let actions: Vec<_> = witness
        .edges
        .iter()
        .map(|step| step.name.as_ref())
        .collect();
    assert_eq!(
        actions,
        ["issue", "accept", "delegate", "review", "promote"]
    );
}

#[test]
fn durable_inbox_audit_observes_the_selected_property() {
    let original = include_str!("../../../examples/durable-inbox/durable_inbox.model");
    let source = format!(
        "{}\n check AtMostOnce in LostEffect\n check AckedEffect in Split\n check AckedEffect in Forgotten\n}}",
        original.trim_end().strip_suffix('}').unwrap()
    );
    let document = prepare(&source).unwrap();
    for scenario in ["Safe", "Split", "Forgotten", "LostEffect"] {
        for (property, observed) in [
            ("AtMostOnce", &["applications"][..]),
            ("AckedEffect", &["effects", "acknowledged"][..]),
        ] {
            let (audit, _) =
                audit_fixed_safety_dependencies(&document, scenario, property, 65_536).unwrap();
            let audit = audit.unwrap();
            assert_eq!(audit.property_reads, observed, "{scenario}/{property}");
            assert!(
                audit
                    .required_state
                    .iter()
                    .all(|state| state != "duplicateAfterRecovery"),
                "{scenario}/{property}: {audit:?}"
            );
        }
    }
}

#[test]
fn fixed_audit_distinguishes_inconsistent_facts_free_inputs_and_cutoff() {
    use model_workbench::{PrefixCutoff, study_fixed_safety_prefix};
    use model_workbench_core::Verdict;

    let source = r#"
model FixedAudit {
  const allowed: Bool
  var active: Bool
  fact Allowed = allowed
  init { active }
  action preserve() when allowed { active := active }
  invariant Safe = active
  predicate Active = active
  scenario Legal { bind allowed = true }
  scenario Impossible { bind allowed = false }
  scenario Free {}
  check Safe in Legal
  check Safe in Impossible
  check Safe in Free
  find reachable Active in Legal
}
"#;
    let document = prepare(source).unwrap();
    let (valid, work) =
        audit_fixed_safety_dependencies(&document, "Legal", "Safe", 65_536).unwrap();
    assert_eq!(valid.unwrap().required_state, ["active"]);
    assert!(
        audit_fixed_safety_dependencies(&document, "Impossible", "Safe", 65_536)
            .unwrap()
            .0
            .is_none()
    );
    assert_eq!(
        model_workbench::study_fixed_projected_counterexample(
            &document,
            "Impossible",
            "Safe",
            &[],
            65_536,
        )
        .unwrap_err()
        .kind,
        DiagnosticKind::NoInstance
    );
    let impossible = study_fixed_safety_prefix(&document, "Impossible", "Safe", 65_536).unwrap();
    assert_eq!(impossible.report.verdict, Verdict::NoInstance);
    assert_eq!(impossible.report.stats.states, 0);
    assert_eq!(impossible.analysis_work, 0);
    let stopped = study_fixed_safety_prefix(&document, "Legal", "Safe", 0).unwrap();
    assert_eq!(stopped.report.verdict, Verdict::Cutoff);
    assert_eq!(stopped.cutoff, Some(PrefixCutoff::Admission));
    for (scenario, property) in [("Free", "Safe"), ("Legal", "Active")] {
        assert_eq!(
            model_workbench::study_fixed_projected_counterexample(
                &document,
                scenario,
                property,
                &[],
                65_536,
            )
            .unwrap_err()
            .kind,
            DiagnosticKind::Unsupported
        );
        assert_eq!(
            audit_fixed_safety_dependencies(&document, scenario, property, 65_536)
                .unwrap_err()
                .kind,
            DiagnosticKind::Unsupported,
        );
        assert_eq!(
            study_fixed_safety_prefix(&document, scenario, property, 65_536)
                .unwrap_err()
                .kind,
            DiagnosticKind::Unsupported,
        );
    }
    assert_eq!(
        audit_fixed_safety_dependencies(&document, "Legal", "Safe", work - 1)
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff,
    );
    assert_eq!(
        audit_fixed_safety_dependencies(&document, "Legal", "Safe", work)
            .unwrap()
            .1,
        work,
    );
}

#[test]
fn public_prefix_study_preserves_labeled_counts_and_replays_joint_promotion() {
    use model_workbench::{PrefixCutoff, study_fixed_safety_prefix};
    use model_workbench_core::Verdict;

    let tiny = prepare(&authorization(false)).unwrap();
    let prefix =
        study_fixed_safety_prefix(&tiny, "Repaired", "AuthorizationSafe", 10_000_000).unwrap();
    assert_eq!(prefix.report.verdict, Verdict::Holds);
    assert_eq!(
        (prefix.report.stats.states, prefix.report.stats.named_edges),
        (93, 144)
    );
    assert!(prefix.report.states.is_empty());
    assert!(prefix.prefix_rejections > 0);

    let small = prepare(&authorization(true)).unwrap();
    let ordinary = check(
        &small,
        "JointPromotion",
        "NoUnexpectedAdmin",
        Some(50_000_000),
    )
    .unwrap();
    let prefix =
        study_fixed_safety_prefix(&small, "JointPromotion", "NoUnexpectedAdmin", 50_000_000)
            .unwrap();
    let Verdict::Violation(witness) = &prefix.report.verdict else {
        panic!("{prefix:?}");
    };
    assert_eq!(prefix.report.stats.states as u64, ordinary.stats.states);
    assert_eq!(prefix.report.stats.named_edges, ordinary.stats.named_edges);
    assert_eq!(
        witness
            .edges
            .iter()
            .map(|edge| edge.name.as_ref())
            .collect::<Vec<_>>(),
        ["issue", "accept", "delegate", "review", "promote"]
    );
    assert!(prefix.replay_work > 0);
    let cutoff = study_fixed_safety_prefix(
        &small,
        "JointPromotion",
        "NoUnexpectedAdmin",
        prefix.report.stats.work - 1,
    )
    .unwrap();
    assert_eq!(cutoff.report.verdict, Verdict::Cutoff);
    assert_eq!(cutoff.cutoff, Some(PrefixCutoff::Replay));
}

#[test]
fn reuse_census_counts_only_complete_action_groups_without_changing_search() {
    use model_workbench::study_fixed_transition_reuse;
    use model_workbench_core::Verdict;

    let source = r#"
model GroupReuse {
  var active: Bool
  var queue: Seq<Bool,1>
  init { not active }
  action disabled() when false { active := true }
  action activate(choice: Bool) when not active { active := true }
  invariant Safe = active or not active
  invariant Unstarted = not active
  action invariant UnchangedQueue = queue == queue'
  scenario Control {}
  check Safe in Control
  check Unstarted in Control
  check UnchangedQueue in Control
}
"#;
    let document = prepare(source).unwrap();
    for property in ["Safe", "UnchangedQueue"] {
        let limit = 10_000;
        let full = check(&document, "Control", property, Some(limit)).unwrap();
        let study = study_fixed_transition_reuse(&document, "Control", property, limit).unwrap();
        assert_eq!(study.reference.verdict, Verdict::Holds);
        assert_eq!(full.outcome, Outcome::Holds);
        assert_eq!((full.stats.states, full.stats.named_edges), (6, 6));
        assert_eq!(study.reference.stats.work, full.stats.work);
        assert_eq!(study.retained_keys, 3);
        assert_eq!(study.retained_ordinals, 2);
        let disabled = study.actions[0].as_ref().unwrap();
        assert_eq!(
            (disabled.completed, disabled.empty, disabled.repeated),
            (6, 6, 5)
        );
        let active = study.actions[1].as_ref().unwrap();
        assert_eq!((active.completed, active.empty, active.repeated), (6, 3, 4));
        assert_eq!(active.named_edges, 6);
        assert_eq!(
            (
                disabled.repeated_nonempty,
                disabled.repeated_named_edges,
                disabled.repeated_nonempty_generation_work
            ),
            (0, 0, 0),
        );
        assert_eq!(
            (active.repeated_nonempty, active.repeated_named_edges),
            (2, 4)
        );
        assert!(active.repeated_nonempty_generation_work > 0);
        assert!(active.repeated_nonempty_generation_work < active.repeated_generation_work);
        assert!(active.generation_work > active.repeated_generation_work);
        for budget in [0, full.stats.work - 1, full.stats.work, full.stats.work + 1] {
            let expected = check(&document, "Control", property, Some(budget)).unwrap();
            let measured =
                study_fixed_transition_reuse(&document, "Control", property, budget).unwrap();
            assert_eq!(measured.reference.stats.work, expected.stats.work);
            assert_eq!(
                measured.reference.stats.states as u64,
                expected.stats.states
            );
            assert_eq!(
                measured.reference.stats.named_edges,
                expected.stats.named_edges
            );
            assert_eq!(
                measured.reference.verdict == Verdict::Cutoff,
                expected.outcome == Outcome::Cutoff,
            );
        }
    }
    let early = study_fixed_transition_reuse(&document, "Control", "Unstarted", 10_000).unwrap();
    let Verdict::Violation(witness) = &early.reference.verdict else {
        panic!("{early:?}");
    };
    assert_eq!(witness.edges.len(), 1);
    assert_eq!(witness.edges[0].name.as_ref(), "activate");
    let ordinary = check(&document, "Control", "Unstarted", Some(10_000)).unwrap();
    let verified = replay(&document, &encode_trace(&ordinary).unwrap(), Some(10_000)).unwrap();
    assert_eq!(verified.witness.steps.len(), 1);
    assert_eq!(verified.witness.steps[0].action, "activate");
    assert_eq!(early.actions[0].as_ref().unwrap().empty, 1);
    let interrupted = early.actions[1].as_ref().unwrap();
    assert_eq!((interrupted.completed, interrupted.empty), (0, 0));
    assert_eq!(
        (
            interrupted.repeated_nonempty,
            interrupted.repeated_named_edges,
            interrupted.repeated_nonempty_generation_work
        ),
        (0, 0, 0),
    );
    assert_eq!(early.reference.stats.named_edges, 1);
}

#[test]
fn reuse_census_preserves_fixed_fact_generation_and_rhs_dependencies() {
    use model_workbench::study_fixed_transition_reuse;
    use model_workbench_core::Verdict;

    let source = r#"
model FixedGraphGroups {
  sig Node
  const edges: Rel<Node, Node>
  fact Acyclic = acyclic(edges)
  var active: Bool
  var queued: Bool
  init { not active }
  action copy() when true { active := queued }
  invariant Safe = active or not active
  scenario Control {
    scope Node = {First}
    bind edges = {}
  }
  check Safe in Control
}
"#;
    let document = prepare(source).unwrap();
    let original = check(&document, "Control", "Safe", Some(10_000)).unwrap();
    assert_eq!(original.outcome, Outcome::Holds);
    let budget = original.stats.work;
    let exact = study_fixed_transition_reuse(&document, "Control", "Safe", budget).unwrap();
    assert_eq!(exact.reference.verdict, Verdict::Holds);
    assert_eq!(exact.reference.stats.work, budget);
    assert_eq!(exact.retained_keys, 2);
    assert_eq!(exact.retained_ordinals, 2);
    let one_below = study_fixed_transition_reuse(&document, "Control", "Safe", budget - 1).unwrap();
    assert_eq!(one_below.reference.verdict, Verdict::Cutoff);
    let zero = study_fixed_transition_reuse(&document, "Control", "Safe", 0).unwrap();
    assert_eq!(zero.reference.verdict, Verdict::Cutoff);
    assert!(zero.actions.is_empty());
    assert_eq!(zero.reference.stats.work, 0);
}

#[test]
fn projected_prefix_keeps_representatives_and_replays_the_same_failure() {
    use model_workbench::{ProjectionCutoff, study_fixed_safety_projected_prefix};
    use model_workbench_core::Verdict;

    for (small, scenario, property, limit) in [
        (false, "Repaired", "AuthorizationSafe", 10_000_000),
        (true, "JointPromotion", "NoUnexpectedAdmin", 50_000_000),
    ] {
        let document = prepare(&authorization(small)).unwrap();
        let projected =
            study_fixed_safety_projection(&document, scenario, property, limit).unwrap();
        let combined =
            study_fixed_safety_projected_prefix(&document, scenario, property, limit).unwrap();
        assert_eq!(combined.outcome, projected.outcome);
        assert_eq!(combined.stats.states, projected.stats.states);
        assert_eq!(combined.stats.named_edges, projected.stats.named_edges);
        assert!(combined.analysis_work > projected.analysis_work);
        assert!(projected.binding_counts.is_none());
        let counts = combined.binding_counts.unwrap();
        assert!(counts.candidates > 0 && counts.rejections > 0);
        if small {
            let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &combined.outcome else {
                panic!("{combined:?}");
            };
            assert_eq!(witness.edges.len(), 5);
            assert!(combined.replay_work > 0);
        } else {
            assert_eq!(combined.outcome, ProjectionOutcome::Checked(Verdict::Holds));
            assert_eq!(
                (combined.stats.states, combined.stats.named_edges),
                (13, 32)
            );
        }
        let exact = combined.stats.work;
        let before =
            study_fixed_safety_projected_prefix(&document, scenario, property, exact - 1).unwrap();
        assert_eq!(before.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
        assert_eq!(
            before.cutoff,
            Some(if small {
                ProjectionCutoff::Replay
            } else {
                ProjectionCutoff::Traversal
            })
        );
        for budget in [exact, exact + 1] {
            let result =
                study_fixed_safety_projected_prefix(&document, scenario, property, budget).unwrap();
            assert_eq!(result.outcome, combined.outcome);
            assert_eq!(result.stats, combined.stats);
            assert_eq!(result.binding_counts, combined.binding_counts);
        }
    }
}

#[path = "behavioral_reduction/ordered.rs"]
mod ordered;

#[cfg(feature = "shared-safety-study")]
#[test]
fn authorization_batches_share_only_equal_certified_projections() {
    use model_workbench::{
        ProjectionOutcome, ProjectionVerdict, study_fixed_projected_safety_batch,
    };

    let source = authorization(true);
    let model = source.trim_end().strip_suffix('}').unwrap();
    let source = format!(
        "{model}  check NoUnexpectedAdmin in Repaired expect holds\n  \
         check NoRevokedAcceptance in Repaired expect holds\n  \
         check AccessIsLocal in Repaired expect holds\n}}"
    );
    let document = model_workbench::prepare(&source).unwrap();
    let requests = [
        ("NoUnexpectedAdmin", 100_000_000),
        ("NoRevokedAcceptance", 100_000_000),
        ("AccessIsLocal", 100_000_000),
        ("AuthorizationSafe", 100_000_000),
    ];
    let shared =
        study_fixed_projected_safety_batch(&document, "Repaired", &requests, true).unwrap();
    let isolated =
        study_fixed_projected_safety_batch(&document, "Repaired", &requests, false).unwrap();
    assert_eq!(shared.traversals.len(), 1);
    assert_eq!(shared.traversals[0].requests, [0, 1, 2, 3]);
    for (property, limit) in requests {
        let (audit, _) = model_workbench::audit_fixed_safety_dependencies(
            &document, "Repaired", property, limit,
        )
        .unwrap();
        assert_eq!(audit.unwrap().required_state, ["invitations", "grants"]);
    }
    assert!(isolated.traversals.is_empty());
    for (shared, isolated) in shared.rows.into_iter().zip(isolated.rows) {
        let shared = shared.unwrap();
        let isolated = isolated.unwrap();
        assert_eq!(
            shared.outcome,
            ProjectionOutcome::Checked(ProjectionVerdict::Holds)
        );
        assert_eq!(shared.outcome, isolated.outcome);
        assert_eq!(shared.stats.work, isolated.stats.work);
        assert_eq!(shared.stats.states, isolated.stats.states);
        assert_eq!(shared.stats.named_edges, isolated.stats.named_edges);
        assert_eq!(shared.analysis_work, isolated.analysis_work);
    }
}

#[path = "behavioral_reduction/empty_cache.rs"]
mod empty_cache;

#[test]
fn projected_counterexample_uses_the_ordinary_source_bound_trace() {
    use model_workbench::{
        check_reduced_safety, study_fixed_projected_counterexample,
        study_fixed_projected_payload_classes,
    };
    use model_workbench_core::Verdict;

    let source = authorization(true);
    let document = prepare(&source).unwrap();
    let changed_document = prepare(&format!("{source}\n")).unwrap();
    let scenario = "JointPromotion";
    let property = "NoUnexpectedAdmin";
    let role_class = [("Role", &["Viewer", "Role2"][..])];
    let ordinary = check(&document, scenario, property, Some(50_000_000)).unwrap();
    let expected = replay(
        &document,
        &encode_trace(&ordinary).unwrap(),
        Some(50_000_000),
    )
    .unwrap();

    for groups in [&[][..], &role_class] {
        let with_trace =
            check_reduced_safety(&document, scenario, property, groups, 50_000_000, true).unwrap();
        let without_trace =
            check_reduced_safety(&document, scenario, property, groups, 50_000_000, false).unwrap();
        assert!(without_trace.trace.is_none());
        assert_eq!(with_trace.projection.stats, without_trace.projection.stats);
        assert_eq!(
            with_trace.projection.outcome,
            without_trace.projection.outcome
        );
        assert!(with_trace.projection.replay_work > 0);
        let bytes = with_trace.trace.unwrap().unwrap();
        let verified = replay(&document, &bytes, Some(50_000_000)).unwrap();
        assert_eq!(verified.selection, expected.selection);
        assert_eq!(verified.instance, expected.instance);
        assert_eq!(verified.witness, expected.witness);
        assert_eq!(
            replay(&changed_document, &bytes, Some(50_000_000))
                .unwrap_err()
                .kind,
            DiagnosticKind::InvalidReplay
        );
    }

    let classes = |limit| {
        study_fixed_projected_payload_classes(&document, scenario, property, &role_class, limit)
            .unwrap()
    };
    let checked = classes(50_000_000);
    assert!(checked.replay_work > 0);
    assert!(matches!(
        checked.outcome,
        ProjectionOutcome::Checked(Verdict::Violation(_))
    ));
    let planning =
        check_reduced_safety(&document, scenario, property, &role_class, 0, true).unwrap();
    assert_eq!(
        planning.projection.cutoff,
        Some(model_workbench::ProjectionCutoff::Planning)
    );
    assert!(planning.trace.is_none());
    let limit = checked.stats.work - 1;
    let cut = classes(limit);
    assert_eq!(cut.cutoff, Some(model_workbench::ProjectionCutoff::Replay));
    let before_replay =
        check_reduced_safety(&document, scenario, property, &role_class, limit, true).unwrap();
    assert_eq!(
        before_replay.projection.outcome,
        ProjectionOutcome::Checked(Verdict::Cutoff)
    );
    assert_eq!(before_replay.projection.cutoff, cut.cutoff);
    assert!(before_replay.trace.is_none());
    assert_eq!(
        study_fixed_projected_counterexample(&document, scenario, property, &role_class, limit)
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff
    );
    assert!(
        study_fixed_projected_counterexample(&document, scenario, property, &role_class, limit + 1)
            .unwrap()
            .is_some()
    );
    assert!(
        study_fixed_projected_counterexample(
            &document,
            "Repaired",
            "AuthorizationSafe",
            &role_class,
            50_000_000,
        )
        .unwrap()
        .is_none()
    );
}

#[test]
fn reduced_check_preserves_source_cutoff_with_or_without_classes() {
    let source = format!(
        "model Nested {{ enum E {{ A, B }} init {{ true }} invariant Safe = {}true{} scenario Fixed {{}} check Safe in Fixed }}",
        "(".repeat(100),
        ")".repeat(100),
    );
    let document = prepare(&source).unwrap();
    let class = [("E", &["A", "B"][..])];
    for groups in [&[][..], &class] {
        let error =
            model_workbench::check_reduced_safety(&document, "Fixed", "Safe", groups, 1_000, true)
                .unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Cutoff);
        assert!(error.message.contains("expression elaboration"));
        assert!(error.span.is_some());
    }
}

#[path = "behavioral_reduction/discovery.rs"]
mod discovery;

#[path = "behavioral_reduction/selection.rs"]
mod selection;

#[path = "behavioral_reduction/layout.rs"]
mod layout;

#[path = "behavioral_reduction/small.rs"]
mod small;

#[path = "behavioral_reduction/queues.rs"]
mod queues;
