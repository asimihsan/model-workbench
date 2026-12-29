use model_workbench::{Judgement, Outcome, Value, check, encode_trace, prepare, replay};

const REFERENCE: &str = include_str!("../../../site/docs/built-in-functions.md");

fn example(name: &str) -> &str {
    let header = format!("model {name} {{");
    REFERENCE
        .split("```text\n")
        .skip(1)
        .filter_map(|block| block.split_once("\n```").map(|(model, _)| model))
        .find(|model| model.starts_with(header.as_str()))
        .unwrap_or_else(|| panic!("missing {name} model in the built-in reference"))
}

#[test]
fn the_packaging_reference_examples_check_their_declared_controls() {
    let document = prepare(example("PackageIdentity")).unwrap();
    for (scenario, property, expected) in [
        ("Example", "ValidIdentity", Outcome::InstanceFound),
        (
            "DuplicateVersion",
            "ValidIdentity",
            Outcome::InstanceNotFound,
        ),
        ("Cycle", "ValidIdentity", Outcome::InstanceNotFound),
        ("Example", "RootIsReachable", Outcome::InstanceNotFound),
        ("Cycle", "RootIsReachable", Outcome::InstanceFound),
        (
            "Example",
            "UpdatePreservesOtherPackages",
            Outcome::InstanceFound,
        ),
    ] {
        let report = check(&document, scenario, property, None).unwrap();
        assert_eq!(report.outcome, expected, "{scenario} / {property}");
        assert_eq!(report.judgement(), Some(Judgement::Met));
    }
}

#[test]
fn the_queue_reference_distinguishes_order_and_progress() {
    let document = prepare(example("JobQueue")).unwrap();
    for (scenario, property, expected) in [
        ("FIFO", "FirstIsAtFront", Outcome::Found),
        ("FIFO", "InOrder", Outcome::Holds),
        ("FIFO", "EventuallyServed", Outcome::Violation),
        ("Scheduled", "EventuallyServed", Outcome::Holds),
        ("StronglyScheduled", "EventuallyServed", Outcome::Holds),
    ] {
        let report = check(&document, scenario, property, None).unwrap();
        assert_eq!(report.outcome, expected, "{scenario} / {property}");
        assert_eq!(report.judgement(), Some(Judgement::Met));
    }
    let report = check(&document, "Reorderable", "InOrder", None).unwrap();
    assert_eq!(report.outcome, Outcome::Violation);
    assert_eq!(report.judgement(), Some(Judgement::Met));
    let verified = replay(&document, &encode_trace(&report).unwrap(), None).unwrap();
    let [submit, take] = verified.witness.steps.as_slice() else {
        panic!("expected the two-action out-of-order witness");
    };
    assert_eq!(submit.action, "submitSecond");
    assert_eq!(take.action, "take");
    assert!(matches!(
        take.arguments.as_slice(),
        [argument] if matches!(&argument.value, Value::Atom(atom) if atom.name == "Second")
    ));
}

#[test]
fn the_quorum_reference_counts_sets_on_both_sides_of_the_threshold() {
    let document = prepare(example("QuorumSize")).unwrap();
    for (scenario, expected) in [
        ("Enough", Outcome::InstanceFound),
        ("Waiting", Outcome::InstanceNotFound),
        ("Empty", Outcome::InstanceNotFound),
    ] {
        let report = check(&document, scenario, "Ready", None).unwrap();
        assert_eq!(report.outcome, expected, "{scenario}");
        assert_eq!(report.judgement(), Some(Judgement::Met));
    }
}
