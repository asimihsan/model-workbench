#![cfg(feature = "branch-observation-study")]

use std::ops::Range;

use model_workbench::{
    CheckOptions, DiagnosticKind, ExecutionMode, GenerationMode, Outcome, check_with_options,
    observe_invariant_branches, prepare,
};
use proptest::prelude::*;

fn range(source: &str, expression: &str) -> Range<usize> {
    let start = source.find(expression).unwrap();
    start..start + expression.len()
}

fn ordinary(work_limit: Option<u64>) -> CheckOptions {
    CheckOptions {
        work_limit,
        execution: ExecutionMode::Enumerate,
        generation: GenerationMode::Generic,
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
        limited in any::<bool>(), budget in 0u64..90,
    ) {
        let expression = if early { "if flag then true else false" } else { "if flag then true else true" };
        let source = format!(
            "model Branches {{
                var flag: Bool
                init {{ flag == {initial} }}
                action flip() when {can_flip} {{ flag := not flag }}
                invariant Safe = {expression}
                scenario S {{}}
                check Safe in S
            }}"
        );
        let document = prepare(&source).unwrap();
        let budget = limited.then_some(budget);
        let baseline = check_with_options(&document, "S", "Safe", &ordinary(budget)).unwrap();
        let report = observe_invariant_branches(&document, "S", "Safe", range(&source, expression), budget).unwrap();
        prop_assert_eq!(report.check.outcome, baseline.outcome);
        prop_assert_eq!(report.check.stats.work, baseline.stats.work);
        prop_assert_eq!(report.check.stats.states, baseline.stats.states);
        prop_assert_eq!(report.check.stats.named_edges, baseline.stats.named_edges);
        prop_assert_eq!(report.check.witness.as_ref(), baseline.witness.as_ref());
        prop_assert_eq!(report.exhaustive, baseline.outcome == Outcome::Holds);
        if report.exhaustive {
            prop_assert_eq!(report.entered, if can_flip { 3 } else if initial { 1 } else { 2 });
        }
    }
}
