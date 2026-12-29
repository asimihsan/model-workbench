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
    let impossible = study_fixed_safety_prefix(&document, "Impossible", "Safe", 65_536).unwrap();
    assert_eq!(impossible.report.verdict, Verdict::NoInstance);
    assert_eq!(impossible.report.stats.states, 0);
    assert_eq!(impossible.analysis_work, 0);
    let stopped = study_fixed_safety_prefix(&document, "Legal", "Safe", 0).unwrap();
    assert_eq!(stopped.report.verdict, Verdict::Cutoff);
    assert_eq!(stopped.cutoff, Some(PrefixCutoff::Admission));
    for (scenario, property) in [("Free", "Safe"), ("Legal", "Active")] {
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
