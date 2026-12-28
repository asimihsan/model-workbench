#![cfg(feature = "branch-observation-study")]

use std::ops::Range;

use model_workbench::{
    BranchKind, CheckOptions, DiagnosticKind, InvariantBranchCoverage, Outcome,
    check_with_branch_coverage, check_with_options, observe_invariant_branches, prepare,
};
use proptest::prelude::*;

#[path = "invariant_branch_observation/device_log.rs"]
mod device_log;
#[path = "invariant_branch_observation/discovery.rs"]
mod discovery;
mod implication;

fn range(source: &str, expression: &str) -> Range<usize> {
    let start = source.find(expression).unwrap();
    start..start + expression.len()
}

fn ordinary(work_limit: Option<u64>) -> CheckOptions {
    CheckOptions {
        work_limit,
        ..Default::default()
    }
}

const CONDITIONAL: &str = "if flag then true else not head(q)";
const BRANCHES: &str = r"
model Branches {
    var flag: Bool
    var q: Seq<Bool, 1>
    init { flag == true and q == [] }
    invariant Safe = if flag then true else not head(q)
    scenario S {}
    check Safe in S
}";

#[test]
fn unvisited_partial_arm_and_exact_budget_match_ordinary_check() {
    let document = prepare(BRANCHES).unwrap();
    let site = range(BRANCHES, CONDITIONAL);
    let full = observe_invariant_branches(&document, "S", "Safe", site.clone(), None).unwrap();
    assert_eq!(full.span, site);
    assert_eq!(full.arms, 2);
    assert_eq!(full.entered, 1);
    assert!(full.exhaustive);
    let work = full.check.stats.work;
    for budget in [0, work - 1, work, work + 1] {
        let baseline = check_with_options(&document, "S", "Safe", &ordinary(Some(budget))).unwrap();
        let measured =
            observe_invariant_branches(&document, "S", "Safe", site.clone(), Some(budget)).unwrap();
        assert_eq!(measured.check.outcome, baseline.outcome);
        assert_eq!(measured.check.stats.work, baseline.stats.work);
        assert_eq!(measured.exhaustive, budget >= work);
    }
    let active = BRANCHES.replace("flag == true", "flag == false");
    let document = prepare(&active).unwrap();
    let baseline = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap_err();
    let measured =
        observe_invariant_branches(&document, "S", "Safe", range(&active, CONDITIONAL), None)
            .unwrap_err();
    assert_eq!(measured.kind, baseline.kind);
    assert_eq!(measured.message, baseline.message);
    assert_eq!(measured.span, baseline.span);
}

#[test]
fn a_completed_check_records_both_conditional_arms() {
    let expression = "if flag then true else true";
    let source = format!(
        "model Branches {{
            var flag: Bool
            init {{ flag == false }}
            action flip() when true {{ flag := not flag }}
            invariant Safe = {expression}
            scenario S {{}}
            check Safe in S
        }}"
    );
    let document = prepare(&source).unwrap();
    let observed =
        observe_invariant_branches(&document, "S", "Safe", range(&source, expression), None)
            .unwrap();
    assert_eq!(observed.check.outcome, Outcome::Holds);
    assert!(observed.exhaustive);
    assert_eq!(observed.entered, 3);
}

#[test]
fn match_groups_payload_ordinals_by_source_arm_even_when_reordered() {
    let expression = "match item { Data(b) => (b or not b), Idle => false }";
    let source = format!(
        "model Branches {{
            enum Message {{ Idle, Data(Bool) }}
            var item: Message
            init {{ item == Data(false) }}
            action change() when item == Data(false) {{ item := Data(true) }}
            invariant Safe = {expression}
            scenario S {{}}
            check Safe in S
        }}"
    );
    let document = prepare(&source).unwrap();
    let baseline = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap();
    let report =
        observe_invariant_branches(&document, "S", "Safe", range(&source, expression), None)
            .unwrap();
    assert_eq!(report.check.stats.work, baseline.stats.work);
    assert_eq!(report.check.stats.states, 2);
    assert_eq!(report.check.outcome, Outcome::Holds);
    assert_eq!(report.arms, 2);
    assert_eq!(report.entered, 1);
    assert!(report.exhaustive);

    for payload in [false, true] {
        let single = source
            .replace(
                "init { item == Data(false) }",
                &format!("init {{ item == Data({payload}) }}"),
            )
            .replace("when item == Data(false)", "when false");
        let document = prepare(&single).unwrap();
        let report =
            observe_invariant_branches(&document, "S", "Safe", range(&single, expression), None)
                .unwrap();
        assert_eq!(report.check.stats.states, 1);
        assert_eq!(
            report.entered, 1,
            "the source arm must cover payload {payload}"
        );
        assert!(report.exhaustive);
    }
}

#[test]
fn singleton_match_preserves_partial_scrutinee_error() {
    let expression = "match head(q) { Empty => true }";
    let source = format!(
        "model Branches {{
            enum Message {{ Empty }}
            var q: Seq<Message, 1>
            init {{ q == [] }}
            invariant Safe = {expression}
            scenario S {{}}
            check Safe in S
        }}"
    );
    let document = prepare(&source).unwrap();
    let baseline = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap_err();
    let error =
        observe_invariant_branches(&document, "S", "Safe", range(&source, expression), None)
            .unwrap_err();
    assert_eq!(error.kind, baseline.kind);
    assert_eq!(error.message, baseline.message);
    assert_eq!(error.span, baseline.span);
    assert_eq!(
        observe_invariant_branches(&document, "S", "Safe", range(&source, "head(q)"), None)
            .unwrap_err()
            .kind,
        DiagnosticKind::Unsupported
    );
}

#[test]
fn nested_match_observes_only_the_entered_source_arm() {
    let expression = "match item { Data(b) => (b or not b), Idle => false }";
    let source = format!(
        "model Branches {{
            enum Message {{ Idle, Data(Bool) }}
            var item: Message
            init {{ item == Data(false) }}
            action change() when item == Data(false) {{ item := Data(true) }}
            invariant Safe = true and ({expression})
            scenario S {{}}
            check Safe in S
        }}"
    );
    let document = prepare(&source).unwrap();
    let ordinary = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap();
    let observed =
        observe_invariant_branches(&document, "S", "Safe", range(&source, expression), None)
            .unwrap();
    assert_eq!(observed.check.stats, ordinary.stats);
    assert_eq!(observed.entered, 1);
    assert!(observed.exhaustive);
}

#[test]
fn a_nested_partial_operation_stays_unevaluated_when_short_circuited() {
    let source = BRANCHES
        .replace("flag == true", "flag == false")
        .replace(CONDITIONAL, &format!("true or ({CONDITIONAL})"));
    let document = prepare(&source).unwrap();
    let observed =
        observe_invariant_branches(&document, "S", "Safe", range(&source, CONDITIONAL), None)
            .unwrap();
    let baseline = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap();
    assert_eq!(observed.check.stats, baseline.stats);
    assert_eq!(observed.entered, 0);
    assert!(observed.exhaustive);

    let active = source.replace("true or", "false or");
    let document = prepare(&active).unwrap();
    let baseline = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap_err();
    let error =
        observe_invariant_branches(&document, "S", "Safe", range(&active, CONDITIONAL), None)
            .unwrap_err();
    assert_eq!(error.kind, baseline.kind);
    assert_eq!(error.message, baseline.message);
    assert_eq!(error.span, baseline.span);
}

#[test]
fn folded_literal_operands_cannot_create_observed_runtime_work() {
    for (inner, invariant) in [
        (
            "match Tag { Tag => true }",
            "Wrapped((match Tag { Tag => true })) == Wrapped(true)",
        ),
        (
            "match Tag { Tag => Tag }",
            "match (match Tag { Tag => Tag }) { Tag => true }",
        ),
    ] {
        let source = format!(
            "model Branches {{
                enum Marker {{ Tag }}
                enum Container {{ Wrapped(Bool) }}
                init {{ true }}
                invariant Safe = {invariant}
                scenario S {{}}
                check Safe in S
            }}"
        );
        let document = prepare(&source).unwrap();
        let ordinary = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap();
        assert_eq!(ordinary.outcome, Outcome::Holds);
        let error = observe_invariant_branches(&document, "S", "Safe", range(&source, inner), None)
            .unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Unsupported);
        assert_eq!(
            error.message,
            "branch study cannot observe a folded operand"
        );
        let (checked, coverage) =
            check_with_branch_coverage(&document, "S", "Safe", &CheckOptions::default());
        let checked = checked.unwrap();
        assert_eq!(checked.outcome, ordinary.outcome);
        assert_eq!(checked.stats, ordinary.stats);
        assert!(matches!(coverage, InvariantBranchCoverage::Unsupported(_)));
    }
}

#[test]
fn marked_singleton_matches_keep_borrowed_record_map_and_set_reads() {
    let source = r"
model Borrowed {
    enum Marker { Tag }
    record Payload { ready: Bool }
    var item: Payload
    var flags: TotalMap<Bool, Bool>
    var seen: Set<Bool>
    init { item == Payload { ready: true } and flags == (map key in Bool: key) and seen == {true} }
    invariant FieldSafe = (match Tag { Tag => item }).ready
    invariant MapSafe = (match Tag { Tag => flags })[true]
    invariant SetSafe = true in (match Tag { Tag => seen })
    scenario S {}
    check FieldSafe in S
    check MapSafe in S
    check SetSafe in S
}";
    let document = prepare(source).unwrap();
    for (property, operand) in [
        ("FieldSafe", "item"),
        ("MapSafe", "flags"),
        ("SetSafe", "seen"),
    ] {
        let span = range(source, &format!("match Tag {{ Tag => {operand} }}"));
        let complete = check_with_options(&document, "S", property, &ordinary(None)).unwrap();
        assert_eq!(complete.outcome, Outcome::Holds);
        for limit in [complete.stats.work - 1, complete.stats.work] {
            let options = ordinary(Some(limit));
            let baseline = check_with_options(&document, "S", property, &options).unwrap();
            let report =
                observe_invariant_branches(&document, "S", property, span.clone(), Some(limit))
                    .unwrap();
            assert_eq!(report.check.outcome, baseline.outcome);
            assert_eq!(report.check.stats, baseline.stats);
            assert_eq!(report.exhaustive, limit == complete.stats.work);
            if report.exhaustive {
                assert_eq!(report.entered, 1);
            }
        }
    }
}

#[test]
fn a_constructor_with_a_dynamic_field_does_not_fold_a_marked_literal() {
    let source = r"
model Branches {
    enum Marker { Tag }
    enum Container { Pair(Bool, Bool) }
    var flag: Bool
    init { flag == false }
    action flip() when true { flag := not flag }
    invariant Safe = Pair((match Tag { Tag => true }), flag) == Pair(true, flag)
    scenario S {}
    check Safe in S
}";
    let document = prepare(source).unwrap();
    let baseline = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap();
    let report = observe_invariant_branches(
        &document,
        "S",
        "Safe",
        range(source, "match Tag { Tag => true }"),
        None,
    )
    .unwrap();
    assert_eq!(report.check.stats, baseline.stats);
    assert_eq!(report.entered, 1);
    assert!(report.exhaustive);
}

#[test]
fn identical_nested_sites_are_selected_by_byte_range() {
    let condition = "if flag then true else true";
    let source = BRANCHES.replace(CONDITIONAL, &format!("({condition}) or ({condition})"));
    let document = prepare(&source).unwrap();
    let last = source.rfind(condition).unwrap();
    for (site, entered) in [
        (range(&source, condition), 1),
        (last..last + condition.len(), 0),
    ] {
        let report = observe_invariant_branches(&document, "S", "Safe", site, None).unwrap();
        assert_eq!(report.entered, entered);
        assert!(report.exhaustive);
    }
}

#[test]
fn the_highest_arm_bit_is_reported_and_more_arms_are_rejected() {
    for width in [64, 65] {
        let variants = (0..width)
            .map(|index| format!("A{index}"))
            .collect::<Vec<_>>();
        let cases = variants
            .iter()
            .map(|name| format!("{name} => true"))
            .collect::<Vec<_>>();
        let expression = format!("match chosen {{ {} }}", cases.join(", "));
        let source = format!(
            "model Branches {{
                enum Choice {{ {} }}
                var chosen: Choice
                init {{ chosen == A63 }}
                invariant Safe = {expression}
                scenario S {{}}
                check Safe in S
            }}",
            variants.join(", "),
        );
        let document = prepare(&source).unwrap();
        let result =
            observe_invariant_branches(&document, "S", "Safe", range(&source, &expression), None);
        if width == 64 {
            let report = result.unwrap();
            assert_eq!(report.entered, 1 << 63);
            assert!(report.exhaustive);
        } else {
            assert_eq!(result.unwrap_err().kind, DiagnosticKind::Unsupported);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn branch_entry_and_cutoff_follow_the_unmarked_finite_check(
        initial in any::<bool>(), can_flip in any::<bool>(), early in any::<bool>(),
        limited in any::<bool>(), budget in 0u64..90, wrapper in 0u8..3,
        certify_init in any::<bool>(), relational in any::<bool>(), quantified in any::<bool>(),
    ) {
        let expression = if early { "if flag then true else false" } else { "if flag then true else true" };
        let predicate = match wrapper {
            1 => format!("false or ({expression})"),
            2 => format!("true or ({expression})"),
            _ => expression.to_owned(),
        };
        let predicate = if quantified {
            format!("all ignored in Bool: ({predicate})")
        } else {
            predicate
        };
        let initialization = if certify_init {
            format!("flag == {initial}")
        } else {
            format!("flag == {initial} and flag == {initial}")
        };
        let action = if relational {
            format!("where {{ flag' == not flag and {can_flip} }}")
        } else {
            format!("when {can_flip} {{ flag := not flag }}")
        };
        let source = format!(
            "model Branches {{
                var flag: Bool
                init {{ {initialization} }}
                action flip() {action}
                invariant Safe = {predicate}
                scenario S {{}}
                check Safe in S
            }}"
        );
        let document = prepare(&source).unwrap();
        let budget = limited.then_some(budget);
        let baseline = check_with_options(&document, "S", "Safe", &ordinary(budget)).unwrap();
        let span = range(&source, expression);
        let report = observe_invariant_branches(&document, "S", "Safe", span.clone(), budget).unwrap();
        let (checked, coverage) = check_with_branch_coverage(&document, "S", "Safe", &ordinary(budget));
        let checked = checked.unwrap();
        prop_assert_eq!(checked.stats, baseline.stats);
        prop_assert_eq!(checked.outcome, baseline.outcome);
        prop_assert_eq!(checked.execution, baseline.execution);
        prop_assert_eq!(checked.witness.as_ref(), baseline.witness.as_ref());
        let InvariantBranchCoverage::Observed { branches, exhaustive } = coverage else {
            return Err(TestCaseError::fail("missing branch observations"));
        };
        prop_assert_eq!(branches.len(), 1);
        prop_assert_eq!(&branches[0].span, &span);
        prop_assert_eq!(branches[0].kind, BranchKind::Conditional);
        prop_assert_eq!(branches[0].entered, report.entered);
        prop_assert_eq!(exhaustive, report.exhaustive);
        prop_assert_eq!(report.check.outcome, baseline.outcome);
        prop_assert_eq!(report.check.stats, baseline.stats);
        prop_assert_eq!(report.check.execution, baseline.execution);
        prop_assert_eq!(report.check.coverage, baseline.coverage);
        prop_assert_eq!(report.check.witness.as_ref(), baseline.witness.as_ref());
        prop_assert_eq!(report.exhaustive, baseline.outcome == Outcome::Holds);
        if report.exhaustive {
            prop_assert_eq!(report.entered, if wrapper == 2 { 0 } else if can_flip { 3 } else if initial { 1 } else { 2 });
        }
    }
}
