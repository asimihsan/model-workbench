use model_workbench::{
    CheckOptions, DEFAULT_WORK_LIMIT, DiagnosticKind, ExecutionMode, InitializationFallback,
    Outcome, Value, check, check_with_options, encode_trace, prepare, replay,
};
use proptest::prelude::*;

const LARGE: &str = include_str!("../../../examples/map-initialization/map_initialization.model");

fn enumerate() -> CheckOptions {
    CheckOptions {
        execution: ExecutionMode::Enumerate,
        ..Default::default()
    }
}

#[test]
fn ten_key_literal_finishes_within_the_default_and_respects_exact_cutoffs() {
    let quantified = LARGE.replace(
        "status == {J: Closed, A: Ready, I: Closed, B: Closed, H: Closed,\n               C: Busy, G: Closed, D: Closed, F: Closed, E: Closed}",
        "all k in Section: status[k] == (if k == A then Ready else if k == C then Busy else Closed)",
    );
    assert_ne!(LARGE, quantified);
    let document = prepare(LARGE).unwrap();
    let reference = check(&prepare(&quantified).unwrap(), "Initial", "ReadyA", None).unwrap();
    let literal = check(&document, "Initial", "ReadyA", None).unwrap();
    assert_eq!(reference.outcome, Outcome::Holds);
    assert_eq!(literal.outcome, reference.outcome);
    assert!(literal.execution.direct_initialization);
    assert_eq!(literal.initialization_fallback, None);
    assert_eq!((literal.stats.states, literal.stats.named_edges), (1, 0));
    assert_eq!(
        (literal.stats.states, literal.stats.named_edges),
        (reference.stats.states, reference.stats.named_edges),
    );
    let generic = check_with_options(&document, "Initial", "ReadyA", &enumerate()).unwrap();
    assert_eq!(generic.outcome, Outcome::Cutoff);
    assert_eq!(generic.stats.work, DEFAULT_WORK_LIMIT);
    assert!(literal.stats.work < DEFAULT_WORK_LIMIT);
    for (allowance, expected) in [
        (0, Outcome::Cutoff),
        (literal.stats.work - 1, Outcome::Cutoff),
        (literal.stats.work, Outcome::Holds),
        (literal.stats.work + 1, Outcome::Holds),
    ] {
        let observed = check(&document, "Initial", "ReadyA", Some(allowance)).unwrap();
        assert_eq!(observed.outcome, expected, "work limit {allowance}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn permuted_literals_preserve_the_initial_state_and_witness(
        size in 1usize..=3,
        flags in prop::array::uniform3(any::<bool>()),
        reversed in any::<bool>(),
    ) {
        let keys = &["A", "B", "C"][..size];
        let mut fields: Vec<_> = keys.iter().zip(flags).map(|(key, flag)| {
            format!("{key}: {flag}")
        }).collect();
        if reversed {
            fields.reverse();
        }
        let source = format!(r"
model Maps {{
    enum Key {{ {keys} }}
    var entries: TotalMap<Key, Bool>
    init {{ entries == {{ {entries} }} }}
    invariant Fail = false
    scenario S {{}}
    check Fail in S
}}", keys = keys.join(", "), entries = fields.join(", "));
        let document = prepare(&source).unwrap();
        let direct = check(&document, "S", "Fail", None).unwrap();
        let exhaustive = check_with_options(&document, "S", "Fail", &enumerate()).unwrap();
        prop_assert!(direct.execution.direct_initialization);
        prop_assert_eq!(direct.outcome, Outcome::Violation);
        prop_assert_eq!(direct.outcome, exhaustive.outcome);
        prop_assert_eq!(&direct.witness, &exhaustive.witness);

        let trace = encode_trace(&direct).unwrap();
        let replayed = replay(&document, &trace, None).unwrap();
        let initial = &replayed.witness.initial;
        prop_assert_eq!(initial.len(), 1);
        prop_assert_eq!(&initial[0].name, "entries");
        for (key, flag) in keys.iter().zip(flags) {
            let atom = Value::atom("Key", *key);
            prop_assert_eq!(initial[0].value.map_entry(&atom), Some(&Value::Bool(flag)));
        }
    }
}

#[test]
fn certification_preserves_errors_on_other_initial_valuations() {
    let template = r"
model Partial {
    enum Key { A, B }
    const empty: Seq<Bool, 0>
    var gate: Bool
    var entries: TotalMap<Key, Bool>
    init {
        (gate implies entries == {A: true, A: false})
        and not gate and entries == {A: false, B: true}
    }
    invariant Safe = true
    scenario S { bind empty = [] }
    check Safe in S
}";
    for (replacement, diagnostic) in [
        ("{A: true, A: false}", "DuplicateKey"),
        ("{A: head(empty), B: true}", "EmptyHead"),
    ] {
        let source = template.replace("{A: true, A: false}", replacement);
        let document = prepare(&source).unwrap();
        let automatic = check(&document, "S", "Safe", None).unwrap_err();
        let reference = check_with_options(&document, "S", "Safe", &enumerate()).unwrap_err();
        assert_eq!(automatic.kind, DiagnosticKind::Evaluation);
        assert_eq!(automatic.kind, reference.kind);
        assert_eq!(automatic.span, reference.span);
        assert!(automatic.message.contains(diagnostic), "{automatic:?}");
    }

    let missing = template.replace("{A: true, A: false}", "{A: true}");
    let document = prepare(&missing).unwrap();
    let automatic = check(&document, "S", "Safe", None).unwrap_err();
    let reference = check_with_options(&document, "S", "Safe", &enumerate()).unwrap_err();
    assert_eq!(
        (automatic.kind, automatic.span),
        (reference.kind, reference.span)
    );
}

#[test]
fn certification_leaves_the_original_predicate_and_action_policy_in_place() {
    let source = r"
model Maps {
    enum Key { A, B }
    var entries: TotalMap<Key, TotalMap<Key, Bool>>
    var active: Bool
    init { entries == {B: {B: false, A: true}, A: {A: false, B: true}} and not active }
    action setActive() where {
        active' == true and entries' == {B: {A: true, B: false}, A: {B: false, A: true}}
    }
    invariant Safe = not active
    scenario S {}
    check Safe in S
}";
    let document = prepare(source).unwrap();
    let automatic = check(&document, "S", "Safe", None).unwrap();
    let reference = check_with_options(&document, "S", "Safe", &enumerate()).unwrap();
    assert!(automatic.execution.direct_initialization);
    assert_eq!(automatic.execution.direct_actions, 0);
    assert_eq!(automatic.outcome, Outcome::Violation);
    assert_eq!(automatic.witness, reference.witness);

    let contradiction = source.replace(
        "and not active }",
        "and not active and entries[A][B] == false }",
    );
    assert_ne!(source, contradiction);
    let document = prepare(&contradiction).unwrap();
    let automatic = check(&document, "S", "Safe", None).unwrap_err();
    let reference = check_with_options(&document, "S", "Safe", &enumerate()).unwrap_err();
    assert_eq!(automatic.kind, DiagnosticKind::NoInitialState);
    assert_eq!(automatic.kind, reference.kind);
}

#[test]
fn dynamic_keys_use_the_existing_fallback() {
    let source = r"
model Keys {
    enum Key { A, B }
    const chosen: Key
    var entries: TotalMap<Key, Bool>
    init { entries == {chosen: true, B: false} }
    invariant Safe = entries[A]
    scenario S { bind chosen = A }
    check Safe in S
}";
    let document = prepare(source).unwrap();
    let observed = check(&document, "S", "Safe", None).unwrap();
    assert_eq!(observed.outcome, Outcome::Holds);
    assert!(!observed.execution.direct_initialization);
    assert_eq!(
        observed.initialization_fallback,
        Some(InitializationFallback::UnprovenTotality)
    );
}

#[test]
fn state_dependent_values_cannot_define_a_unique_initial_candidate() {
    let source = r"
model Dependent {
    enum Key { A, B }
    var flag: Bool
    var entries: TotalMap<Key, Bool>
    var summary: TotalMap<Key, Bool>
    init { flag and entries == {A: flag, B: false} and summary == {A: false, B: true} }
    invariant Fail = not flag
    scenario S {}
    check Fail in S
}";
    let document = prepare(source).unwrap();
    let observed = check(&document, "S", "Fail", None).unwrap();
    let reference = check_with_options(&document, "S", "Fail", &enumerate()).unwrap();
    assert_eq!(observed.outcome, Outcome::Violation);
    assert_eq!(observed.witness, reference.witness);
    assert_eq!(
        observed.initialization_fallback,
        Some(InitializationFallback::UncertifiedDefinitions)
    );

    let independent = source.replace("{A: flag, B: false}", "{A: true, B: false}");
    assert_ne!(source, independent);
    let direct = check(&prepare(&independent).unwrap(), "S", "Fail", None).unwrap();
    assert!(direct.execution.direct_initialization);
    assert_eq!(direct.witness, reference.witness);
}
