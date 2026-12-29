#![cfg(all(
    feature = "behavioral-reduction-study",
    feature = "owned-structural-solver",
    not(feature = "branch-observation-study"),
))]

use model_workbench::satisfiability::{
    InductionEvidence, InductionOutcome, check_induction, verify_induction,
};
use model_workbench::{DiagnosticKind, Outcome, check, prepare};
use proptest::prelude::*;

#[path = "checked_induction/quorum.rs"]
mod quorum;

const LIMIT: u64 = 1_000_000;
const INTERLOCK: &str = r#"
model Interlock {
  const permit: Bool
  var armed: Bool
  var bad: Bool
  fact Permitted = permit
  init { not armed and not bad }
  action idle() when true { armed := armed }
  action fire() when armed { bad := true }
  invariant Safe = not bad
  invariant Strengthened = not bad and not armed
  scenario Legal { bind permit = true }
  scenario Impossible { bind permit = false }
  check Safe in Legal
  check Strengthened in Legal
  check Strengthened in Impossible
}
"#;

#[test]
fn one_step_refutation_is_distinct_from_reachability() {
    let document = prepare(INTERLOCK).unwrap();
    assert_eq!(
        check(&document, "Legal", "Safe", Some(LIMIT))
            .unwrap()
            .outcome,
        Outcome::Holds
    );
    let report = check_induction(&document, "Legal", "Safe", LIMIT).unwrap();
    let InductionOutcome::NonInductive {
        action,
        source,
        arguments,
        target,
    } = report.outcome
    else {
        panic!("{report:?}");
    };
    assert_eq!(action, 1);
    assert_eq!(source, [true, false]);
    assert!(arguments.is_empty());
    assert_eq!(target, [true, true]);
}

#[test]
fn proof_inventory_is_bound_to_source_selection_and_clauses() {
    let document = prepare(INTERLOCK).unwrap();
    let report = check_induction(&document, "Legal", "Strengthened", LIMIT).unwrap();
    assert!(matches!(
        check_induction(&document, "Legal", "Strengthened", report.work)
            .unwrap()
            .outcome,
        InductionOutcome::Holds(_),
    ));
    assert_eq!(
        check_induction(&document, "Legal", "Strengthened", report.work - 1)
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff,
    );
    let InductionOutcome::Holds(mut evidence) = report.outcome else {
        panic!("{report:?}")
    };
    assert_eq!(evidence.seed.as_deref(), Some([false, false].as_slice()));
    assert_eq!(evidence.proofs.len(), 3);

    let verify = |evidence: &InductionEvidence, budget| {
        verify_induction(&document, "Legal", "Strengthened", evidence, budget)
    };
    let work = verify(&evidence, LIMIT).unwrap();
    assert_eq!(verify(&evidence, work).unwrap(), work);
    assert_eq!(
        verify(&evidence, work - 1).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
    assert_eq!(
        verify_induction(&document, "Legal", "Safe", &evidence, LIMIT)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay
    );
    let changed = prepare(&format!("{INTERLOCK}\n")).unwrap();
    assert_eq!(
        verify_induction(&changed, "Legal", "Strengthened", &evidence, LIMIT)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay
    );
    let seed = evidence.seed.replace(Vec::new());
    assert_eq!(
        verify(&evidence, LIMIT).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );
    evidence.seed = seed;
    evidence.seed.as_mut().unwrap()[0] = true;
    assert_eq!(
        verify(&evidence, LIMIT).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );
    evidence.seed.as_mut().unwrap()[0] = false;
    let valid_clauses = std::mem::take(&mut evidence.proofs[0].clauses);
    assert_eq!(
        verify(&evidence, LIMIT).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );
    evidence.proofs[0].clauses = valid_clauses;
    evidence.proofs.swap(0, 1);
    assert_eq!(
        verify(&evidence, LIMIT).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );
    evidence.proofs.swap(0, 1);
    let last = evidence.proofs.pop().unwrap();
    assert_eq!(
        verify(&evidence, LIMIT).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );
    evidence.proofs.push(last);
    evidence.proofs[0].formula_sha256 = "0".repeat(64);
    assert_eq!(
        verify(&evidence, LIMIT).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );
}

#[test]
fn bad_seed_empty_initial_states_and_inconsistent_facts_are_distinct() {
    let bad_seed =
        prepare(&INTERLOCK.replace("not armed and not bad }", "not armed and bad }")).unwrap();
    assert!(matches!(
        check_induction(&bad_seed, "Legal", "Safe", LIMIT).unwrap().outcome,
        InductionOutcome::InitialViolation(state) if state == [false, true],
    ));
    let empty = prepare(&INTERLOCK.replace("not armed and not bad }", "false }")).unwrap();
    let report = check_induction(&empty, "Legal", "Safe", LIMIT).unwrap();
    let InductionOutcome::NoInitialState(proof) = report.outcome else {
        panic!("{report:?}");
    };
    assert!(proof.seed.is_none());
    assert!(verify_induction(&empty, "Legal", "Safe", &proof, LIMIT).is_ok());
    assert_eq!(
        verify_induction(&empty, "Legal", "Strengthened", &proof, LIMIT)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay,
    );
    let original = prepare(INTERLOCK).unwrap();
    assert!(matches!(
        check_induction(&original, "Impossible", "Strengthened", LIMIT)
            .unwrap()
            .outcome,
        InductionOutcome::NoInstance,
    ));
    assert_eq!(
        check_induction(&original, "Legal", "Safe", 0)
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff
    );
}

#[test]
fn source_quantifier_slots_are_separate_from_grounded_action_arguments() {
    for (guard, quantified, expected) in [
        ("not flag", "any b in Bool: b", false),
        ("flag", "not (all b in Bool: b)", true),
    ] {
        let model = format!(
            r#"
model QuantifiedStep {{
  var bad: Bool
  init {{ not bad }}
  action spoil(flag: Bool) when {guard} {{ bad := true }}
  invariant Safe = not bad and ({quantified})
  scenario Control {{}}
  check Safe in Control
}}
"#
        );
        let document = prepare(&model).unwrap();
        let ordinary = check(&document, "Control", "Safe", Some(LIMIT)).unwrap();
        assert_eq!(ordinary.outcome, Outcome::Violation);
        let report = check_induction(&document, "Control", "Safe", LIMIT).unwrap();
        let InductionOutcome::NonInductive {
            action,
            source,
            arguments,
            target,
        } = report.outcome
        else {
            panic!("{report:?}");
        };
        assert_eq!(action, 0);
        assert_eq!(source, [false]);
        assert_eq!(arguments, [expected]);
        assert_eq!(target, [true]);
    }
}

#[test]
fn unreachable_partial_guard_is_not_certified() {
    let source = r#"
model PartialGuard {
  var armed: Bool
  init { not armed }
  fn empty(): Seq<Bool,1> = []
  action unsupported() when armed and head(empty()) { armed := true }
  invariant Safe = not armed
  scenario Control {}
  check Safe in Control
}
"#;
    let document = prepare(source).unwrap();
    assert_eq!(
        check(&document, "Control", "Safe", Some(LIMIT))
            .unwrap()
            .outcome,
        Outcome::Holds
    );
    assert_eq!(
        check_induction(&document, "Control", "Safe", LIMIT)
            .unwrap_err()
            .kind,
        DiagnosticKind::Unsupported,
    );
}

fn truth_table(mask: u8) -> String {
    let terms: Vec<_> = [
        "not left and not right",
        "left and not right",
        "not left and right",
        "left and right",
    ]
    .into_iter()
    .enumerate()
    .filter(|(i, _)| mask & (1 << i) != 0)
    .map(|(_, term)| format!("({term})"))
    .collect();
    if terms.is_empty() {
        "false".into()
    } else {
        terms.join(" or ")
    }
}

proptest! {
    #[test]
    fn induction_matches_independent_boolean_table(
        initial in 0u8..16,
        property in 0u8..16,
        guard in 0u8..16,
        update_left in 0u8..16,
        update_right in 0u8..16,
    ) {
        let source = format!(r#"
model BooleanControl {{
  var left: Bool
  var right: Bool
  init {{ {} }}
  action move() when {} {{ left := {} right := {} }}
  invariant Safe = {}
  scenario Control {{}}
  check Safe in Control
}}
"#,
            truth_table(initial), truth_table(guard), truth_table(update_left),
            truth_table(update_right), truth_table(property),
        );
        let document = prepare(&source).unwrap();
        let report = check_induction(&document, "Control", "Safe", LIMIT).unwrap();
        let enabled = |mask, state| (mask & (1u8 << state)) != 0;
        let decode = |bits: &[bool]| usize::from(bits[0]) + 2 * usize::from(bits[1]);
        let target = |state| usize::from(enabled(update_left, state)) + 2 * usize::from(enabled(update_right, state));
        match report.outcome {
            InductionOutcome::NoInitialState(_) => prop_assert_eq!(initial, 0),
            InductionOutcome::InitialViolation(bits) => {
                let index = decode(&bits);
                prop_assert!(enabled(initial, index) && !enabled(property, index));
            }
            InductionOutcome::NonInductive { source, target: bits, .. } => {
                prop_assert_ne!(initial, 0);
                prop_assert_eq!(initial & !property, 0);
                let index = decode(&source);
                prop_assert!(enabled(property, index) && enabled(guard, index));
                prop_assert_eq!(decode(&bits), target(index));
                prop_assert!(!enabled(property, target(index)));
            }
            InductionOutcome::Holds(_) => {
                prop_assert_ne!(initial, 0);
                prop_assert_eq!(initial & !property, 0);
                let preserves_property = (0..4).all(|index| {
                    !enabled(property, index) || !enabled(guard, index) || enabled(property, target(index))
                });
                prop_assert!(preserves_property);
            }
            InductionOutcome::NoInstance => prop_assert!(false, "no static facts"),
        }
    }
}
