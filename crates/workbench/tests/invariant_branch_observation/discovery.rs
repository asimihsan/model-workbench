use super::*;

#[test]
fn identical_implications_in_separate_arms_have_separate_observations() {
    let implication = "flag implies true";
    let source = format!(
        "model Branches {{
            var flag: Bool
            init {{ flag == false }}
            invariant Safe = if flag then ({implication}) else ({implication})
            scenario S {{}}
            check Safe in S
        }}"
    );
    let document = prepare(&source).unwrap();
    let options = CheckOptions::default();
    let baseline = check_with_options(&document, "S", "Safe", &options).unwrap();
    let (checked, coverage) = check_with_branch_coverage(&document, "S", "Safe", &options);
    let checked = checked.unwrap();
    assert_eq!(checked.outcome, Outcome::Holds);
    assert_eq!(checked.stats, baseline.stats);
    assert_eq!(checked.execution, baseline.execution);
    let InvariantBranchCoverage::Observed {
        branches,
        exhaustive,
    } = coverage
    else {
        panic!("missing branch observations");
    };
    assert!(exhaustive);
    let [conditional, yes, no] = branches.as_slice() else {
        panic!("expected three sites, received {branches:?}");
    };
    assert_eq!(conditional.kind, BranchKind::Conditional);
    assert_eq!(conditional.entered, 0b10);
    assert_eq!(yes.kind, BranchKind::Implication);
    assert_eq!(no.kind, BranchKind::Implication);
    let spans: Vec<_> = source
        .match_indices(implication)
        .map(|(start, text)| start..start + text.len())
        .collect();
    assert_eq!([yes.span.clone(), no.span.clone()].as_slice(), spans);
    assert_eq!((yes.entered, no.entered), (0, 0b01));
}

#[test]
fn a_match_arm_expanded_for_each_payload_keeps_one_source_site() {
    let source = r"
model Messages {
    enum Message { Idle, Data(Bool) }
    var item: Message
    init { item == Data(false) }
    action flip() when item == Data(false) { item := Data(true) }
    invariant Safe = match item { Data(b) => (if b then true else true), Idle => false }
    scenario S {}
    check Safe in S
}";
    let document = prepare(source).unwrap();
    let options = CheckOptions::default();
    let baseline = check_with_options(&document, "S", "Safe", &options).unwrap();
    let (checked, coverage) = check_with_branch_coverage(&document, "S", "Safe", &options);
    assert_eq!(checked.unwrap().stats, baseline.stats);
    let InvariantBranchCoverage::Observed {
        branches,
        exhaustive,
    } = coverage
    else {
        panic!("missing branch observations");
    };
    assert!(exhaustive);
    let [outer, nested] = branches.as_slice() else {
        panic!("expected two sites, received {branches:?}");
    };
    assert_eq!(outer.kind, BranchKind::Match);
    assert_eq!(outer.entered, 0b01);
    assert_eq!(nested.kind, BranchKind::Conditional);
    assert_eq!(nested.entered, 0b11);
}
