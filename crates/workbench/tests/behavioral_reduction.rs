#![cfg(all(
    feature = "behavioral-reduction-study",
    not(feature = "branch-observation-study")
))]

use model_workbench::{
    DiagnosticKind, Outcome, audit_fixed_safety_dependencies, check, encode_trace, prepare, replay,
};

fn small_authorization() -> String {
    let mut source =
        include_str!("../../../examples/authorization-scale/workspace.model.in").to_owned();
    for (marker, value) in [
        ("@@USERS@@", "U0, U1, U2"),
        ("@@WORKSPACES@@", "space0, space1"),
        ("@@CHANNELS@@", "channel0, channel1, channel2"),
        ("@@EXTRA_ROLES@@", ", Role2"),
        (
            "@@HOME@@",
            "channel0: space0, channel1: space1, channel2: space0",
        ),
        ("@@CROSS_VERDICT@@", "violation"),
    ] {
        assert_eq!(source.matches(marker).count(), 1);
        source = source.replace(marker, value);
    }
    source
}

#[test]
fn repaired_policy_omits_approvals_that_joint_promotion_needs() {
    let document = prepare(&small_authorization()).unwrap();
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
    for (scenario, property) in [("Free", "Safe"), ("Legal", "Active")] {
        assert_eq!(
            audit_fixed_safety_dependencies(&document, scenario, property, 65_536)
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
