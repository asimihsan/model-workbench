// SPDX-License-Identifier: MPL-2.0

#[path = "fixtures/teaching_graph.rs"]
pub mod oracle;

use std::fmt::Write;

use model_workbench::{
    BehaviorPath, CheckReport, ContrastAssessment, ContrastStatus, DiagnosticKind, Document,
    Outcome, assess_behavior_contrast, check, check_instance, decode_instance, encode_instance,
    encode_trace, prepare, replay,
};
use oracle::{Edge, edge};

const SOURCE: &str = include_str!("../../../examples/role-enrollment/role_enrollment.model");
const ROLES: [&str; 4] = ["Guest", "Editor", "Reviewer", "Admin"];
const GUEST: u8 = 1;
const EDITOR: u8 = 1 << 1;
const REVIEWER: u8 = 1 << 2;
const ADMIN: u8 = 1 << 3;
const OPEN_SETTINGS: [(u8, &str); 4] = [
    (0, "{}"),
    (EDITOR, "{Editor}"),
    (REVIEWER, "{Reviewer}"),
    (EDITOR | REVIEWER, "{Editor, Reviewer}"),
];

#[derive(Clone, Copy)]
enum Rule {
    EditorOnly,
    ApprovedOnly,
    Disabled,
    WithoutGuest,
}

#[derive(Clone, Copy)]
struct Policy {
    rule: Rule,
    trusted: bool,
    open: u8,
    may_discard: bool,
}

impl Policy {
    fn initial(self) -> u8 {
        if self.trusted { EDITOR } else { GUEST }
    }

    fn successors(self, roles: u8) -> Vec<Edge<u8>> {
        let mut next = Vec::new();
        for (ordinal, role) in [(1u8, EDITOR), (2, REVIEWER)] {
            if self.open & role != 0 && roles & role == 0 {
                next.push(edge("join", &[ordinal], roles | role));
            }
        }
        if self.may_discard && roles & (GUEST | EDITOR) == (GUEST | EDITOR) {
            next.push(edge("dropGuest", &[], roles & !GUEST));
        }
        let promotion_allowed = match self.rule {
            Rule::EditorOnly => true,
            Rule::ApprovedOnly => self.trusted,
            Rule::Disabled => false,
            Rule::WithoutGuest => roles & GUEST == 0,
        };
        if roles & EDITOR != 0 && roles & ADMIN == 0 && promotion_allowed {
            next.push(edge("promote", &[], roles | ADMIN));
        }
        next
    }
}

fn role_mask(value: &model_workbench::Value) -> u8 {
    oracle::mask(value, &ROLES)
}

fn open_roles(report: &CheckReport) -> u8 {
    role_mask(oracle::value(
        &report.instance.as_ref().unwrap().bindings,
        "openRoles",
    ))
}

fn validate_witness(document: &Document, report: &CheckReport, policy: Policy) -> u8 {
    let witness = report.witness.as_ref().unwrap();
    let trace = encode_trace(report).unwrap();
    assert_eq!(replay(document, &trace, None).unwrap().witness, *witness);
    oracle::validate(
        witness,
        policy.initial(),
        |state| role_mask(oracle::value(state, "members")),
        |arg| oracle::ordinal(arg, &ROLES),
        |roles| policy.successors(*roles),
    )
}

fn verify_query(document: &Document, report: &CheckReport, policy: Policy) {
    let (states, named_edges) = oracle::graph(policy.initial(), |roles| policy.successors(*roles));
    let minimum = states
        .iter()
        .filter(|(roles, _)| *roles & ADMIN != 0)
        .map(|(_, depth)| *depth)
        .min();
    let expected = match (policy.trusted, minimum) {
        (true, Some(_)) => Outcome::Found,
        (false, Some(_)) => Outcome::Violation,
        (true, None) => Outcome::Unreachable,
        (false, None) => Outcome::Holds,
    };
    assert_eq!(report.outcome, expected);
    if let Some(distance) = minimum {
        assert_eq!(open_roles(report), policy.open);
        assert_eq!(report.witness.as_ref().unwrap().steps.len(), distance);
        assert!(validate_witness(document, report, policy) & ADMIN != 0);
    } else {
        assert!(report.witness.is_none());
        assert_eq!(
            (report.stats.states, report.stats.named_edges),
            (states.len() as u64, named_edges)
        );
    }
}

fn source_with_pins() -> String {
    let mut source = SOURCE.trim_end().strip_suffix('}').unwrap().to_owned();
    writeln!(source, "  invariant WholeGraph = true").unwrap();
    for (index, (_, roles)) in OPEN_SETTINGS.iter().enumerate() {
        writeln!(source, "  predicate Pin{index} = openRoles == {roles}").unwrap();
    }
    for scenario in [
        "WeakVisitor",
        "ApprovedVisitor",
        "DisabledVisitor",
        "WeakStaff",
        "ApprovedStaff",
        "DisabledStaff",
    ] {
        writeln!(source, "  check WholeGraph in {scenario}").unwrap();
        for index in 0..OPEN_SETTINGS.len() {
            writeln!(source, "  find instance Pin{index} in {scenario}").unwrap();
        }
    }
    source.push('}');
    source
}

#[test]
fn every_legal_setting_matches_the_independent_graph_and_policy_intent() {
    let document = prepare(&source_with_pins()).unwrap();
    for (group, rule_name, rule) in [
        ("Weak", "EditorOnly", Rule::EditorOnly),
        ("Approved", "ApprovedOnly", Rule::ApprovedOnly),
        ("Disabled", "NoPromotion", Rule::Disabled),
    ] {
        for (role, property) in [("Visitor", "VisitorSafe"), ("Staff", "AdminReached")] {
            let trusted = role == "Staff";
            let scenario = format!("{group}{role}");
            let mut expected_states = 0;
            let mut expected_edges = 0;
            let mut witness_settings = Vec::new();
            for (index, (open, _)) in OPEN_SETTINGS.iter().copied().enumerate() {
                let policy = Policy {
                    rule,
                    trusted,
                    open,
                    may_discard: false,
                };
                let configuration =
                    check(&document, &scenario, &format!("Pin{index}"), None).unwrap();
                assert_eq!(configuration.outcome, Outcome::InstanceFound);
                assert_eq!(open_roles(&configuration), open);
                let instance =
                    decode_instance(&document, &encode_instance(&configuration).unwrap()).unwrap();
                assert_eq!(oracle::boolean(&instance.bindings, "trusted"), trusted);
                assert_eq!(
                    oracle::ordinal(oracle::value(&instance.bindings, "rule"), &[rule_name]),
                    0
                );
                let report =
                    check_instance(&document, &scenario, property, &instance, None).unwrap();
                verify_query(&document, &report, policy);
                if report.witness.is_some() {
                    witness_settings.push(open);
                }

                let (states, edges) =
                    oracle::graph(policy.initial(), |roles| policy.successors(*roles));
                let full =
                    check_instance(&document, &scenario, "WholeGraph", &instance, None).unwrap();
                assert_eq!(full.outcome, Outcome::Holds);
                assert_eq!(
                    (full.stats.states, full.stats.named_edges),
                    (states.len() as u64, edges)
                );
                expected_states += states.len() as u64;
                expected_edges += edges;
            }
            let report = check(&document, &scenario, property, None).unwrap();
            let expected_settings: Vec<_> = match (rule, trusted) {
                (Rule::EditorOnly, false) => vec![EDITOR, EDITOR | REVIEWER],
                (Rule::EditorOnly | Rule::ApprovedOnly, true) => {
                    OPEN_SETTINGS.iter().map(|item| item.0).collect()
                }
                _ => Vec::new(),
            };
            assert_eq!(witness_settings, expected_settings, "{scenario}");
            if expected_settings.is_empty() {
                assert_eq!(
                    report.outcome,
                    if trusted {
                        Outcome::Unreachable
                    } else {
                        Outcome::Holds
                    }
                );
                assert_eq!(report.stats.admissible_instances, 4);
                assert_eq!(
                    (report.stats.states, report.stats.named_edges),
                    (expected_states, expected_edges)
                );
            } else {
                let open = open_roles(&report);
                assert!(expected_settings.contains(&open));
                verify_query(
                    &document,
                    &report,
                    Policy {
                        rule,
                        trusted,
                        open,
                        may_discard: false,
                    },
                );
            }
        }
    }
}

#[test]
fn fixed_setting_contrast_blocks_promotion_after_the_same_join() {
    let document = prepare(SOURCE).unwrap();
    let report = assess_behavior_contrast(
        &document,
        "VisitorSafe",
        "WeakEditorOpen",
        "ApprovedEditorOpen",
        &Default::default(),
    )
    .unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    assert_eq!(
        report.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Holds
    );
    let Some(ContrastAssessment::Behavior(assessment)) = report.assessment else {
        panic!("expected the visitor schedule to be checked under the new policy");
    };
    assert_eq!(assessment.completed_steps, 1);
    assert!(assessment.first_difference.is_none());
    let BehaviorPath::Blocked(blocked) = assessment.path else {
        panic!("the repaired policy must block the promotion");
    };
    assert_eq!(
        (blocked.call, blocked.source_state, blocked.action.as_str()),
        (2, 1, "promote")
    );
    assert!(blocked.arguments.is_empty());
    let baseline = report.baseline.trace.unwrap();
    let verified = replay(&document, baseline.bytes(), None).unwrap();
    assert_eq!(verified.witness.steps[0].action, "join");
    assert_eq!(
        oracle::ordinal(&verified.witness.steps[0].arguments[0].value, &ROLES),
        1
    );
}

#[test]
fn dropping_guest_membership_does_not_change_approval() {
    let mut source = SOURCE.replace(
        "  invariant VisitorSafe",
        "  action dropGuest() when (Guest in members) and (Editor in members) {\n    members := {r in members | r != Guest}\n  }\n  predicate DroppedGuest = Editor in members and not (Guest in members) and not (Admin in members)\n  invariant VisitorSafe",
    );
    source = source.replace(
        "  check VisitorSafe in ApprovedVisitor expect holds",
        "  check VisitorSafe in ApprovedVisitor\n  find reachable DroppedGuest in ApprovedVisitor",
    );
    for (guard, rule, verdict) in [
        ("trusted", Rule::ApprovedOnly, Outcome::Holds),
        (
            "not (Guest in members)",
            Rule::WithoutGuest,
            Outcome::Violation,
        ),
    ] {
        let model = source.replace(
            "rule == ApprovedOnly and trusted",
            &format!("rule == ApprovedOnly and {guard}"),
        );
        let document = prepare(&model).unwrap();
        let activated = check(&document, "ApprovedVisitor", "DroppedGuest", None).unwrap();
        assert_eq!(activated.outcome, Outcome::Found);
        let reached = validate_witness(
            &document,
            &activated,
            Policy {
                rule,
                trusted: false,
                open: open_roles(&activated),
                may_discard: true,
            },
        );
        assert_eq!(reached & (GUEST | EDITOR | ADMIN), EDITOR);
        let checked = check(&document, "ApprovedVisitor", "VisitorSafe", None).unwrap();
        assert_eq!(checked.outcome, verdict);
        if verdict == Outcome::Violation {
            assert_eq!(checked.witness.as_ref().unwrap().steps.len(), 3);
            verify_query(
                &document,
                &checked,
                Policy {
                    rule,
                    trusted: false,
                    open: open_roles(&checked),
                    may_discard: true,
                },
            );
        } else {
            assert_eq!(checked.stats.admissible_instances, 4);
            assert_eq!((checked.stats.states, checked.stats.named_edges), (12, 10));
        }
    }
}

#[test]
fn a_bad_path_and_a_too_small_budget_cannot_establish_the_visitor_guarantee() {
    let document = prepare(SOURCE).unwrap();
    let full = check(&document, "ApprovedVisitor", "VisitorSafe", None).unwrap();
    assert_eq!(full.outcome, Outcome::Holds);
    let work = full.stats.work;
    for (limit, outcome) in [
        (work - 1, Outcome::Cutoff),
        (work, Outcome::Holds),
        (work + 1, Outcome::Holds),
    ] {
        let bounded = check(&document, "ApprovedVisitor", "VisitorSafe", Some(limit)).unwrap();
        assert_eq!(bounded.outcome, outcome, "work limit {limit}");
        assert!(bounded.witness.is_none());
        assert!(bounded.stats.work <= limit);
    }
    let mut broken = check(&document, "WeakVisitor", "VisitorSafe", None).unwrap();
    let witness = broken.witness.as_mut().unwrap();
    witness.steps[1].destination = witness.initial.clone();
    let error = replay(&document, &encode_trace(&broken).unwrap(), None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    assert_eq!(error.message, "invalid witness edge 2");
}
