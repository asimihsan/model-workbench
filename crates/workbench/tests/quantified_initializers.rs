use model_workbench::{
    CheckOptions, DiagnosticKind, ExecutionMode, Outcome, check, check_with_options, prepare,
};
use proptest::prelude::*;

fn enumerate(work_limit: Option<u64>) -> CheckOptions {
    CheckOptions {
        execution: ExecutionMode::Enumerate,
        work_limit,
        ..Default::default()
    }
}

#[test]
fn two_six_key_maps_finish_with_the_combined_or_separate_initializers() {
    let source = include_str!("fixtures/start_states.model");
    let separate = source.replace(
        "all k in Key: (one[k] == P and two[k] == P)",
        "(all k in Key: one[k] == P) and (all k in Key: two[k] == P)",
    );
    let budget = 1_000_000;
    for source in [source, &separate] {
        let document = prepare(source).unwrap();
        let check = check(&document, "Only", "NeverU", Some(budget)).unwrap();
        assert_eq!(check.outcome, Outcome::Holds);
        assert!(check.execution.direct_initialization);
        assert_eq!((check.stats.states, check.stats.named_edges), (64, 192));
        let reference =
            check_with_options(&document, "Only", "NeverU", &enumerate(Some(budget))).unwrap();
        assert_eq!(reference.outcome, Outcome::Cutoff);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn quantified_conjunction_matches_enumeration_including_fallbacks(
        size in 0u8..=2,
        other_value in any::<bool>(),
        reversed in any::<bool>(),
        case in 0u8..5,
    ) {
        let second = if reversed {
            format!("{other_value} == right[k]")
        } else {
            format!("right[k] == {other_value}")
        };
        let body = match case {
            1 => format!("left[k] == kFlag(k) and ({second} and left[k] == kFlag(k))"),
            2 => format!("left[k] == kFlag(k) and ({second} and left[k] != kFlag(k))"),
            3 => format!("left[k] == kFlag(k) and ({second} and head(empty))"),
            4 => "left[k] == kFlag(k) and left[k] == right[k]".to_owned(),
            _ => format!("left[k] == kFlag(k) and ({second} and true)"),
        };
        let source = format!(r"
model Maps {{
    sig Key
    const empty: Seq<Bool, 0>
    var left: TotalMap<Key, Bool>
    var right: TotalMap<Key, Bool>
    fn kFlag(k: Key): Bool = k == k
    init {{ all k in Key: ({body}) }}
    invariant Safe = all k in Key: left[k] == right[k] or left[k]
    scenario S {{ scope Key = exactly {size} bind empty = [] }}
    check Safe in S
}}");
        let document = prepare(&source).unwrap();
        let automatic = check(&document, "S", "Safe", None);
        let reference = check_with_options(&document, "S", "Safe", &enumerate(None));
        match (automatic, reference) {
            (Ok(actual), Ok(expected)) => {
                prop_assert_eq!(actual.outcome, Outcome::Holds);
                prop_assert_eq!(actual.outcome, expected.outcome);
                prop_assert_eq!(actual.stats.states, 1);
                prop_assert_eq!(actual.stats.states, expected.stats.states);
                prop_assert_eq!(actual.stats.named_edges, expected.stats.named_edges);
                if case == 0 {
                    prop_assert!(actual.execution.direct_initialization);
                } else if matches!(case, 1 | 4) {
                    prop_assert!(!actual.execution.direct_initialization);
                }
            }
            (Err(actual), Err(expected)) => {
                prop_assert_eq!(actual.kind, expected.kind);
                prop_assert_eq!(actual.span, expected.span);
                if case == 3 {
                    prop_assert!(actual.message.contains("EmptyHead"));
                    prop_assert!(expected.message.contains("EmptyHead"));
                }
                prop_assert_eq!(actual.kind, if case == 3 { DiagnosticKind::Evaluation } else { DiagnosticKind::NoInitialState });
            }
            (actual, expected) => prop_assert!(false, "auto {actual:?}, enumerated {expected:?}"),
        }
    }
}

#[test]
fn key_dependent_values_keep_their_binding_in_the_replayed_initial_state() {
    use model_workbench::{Value, encode_trace, replay};

    let document = prepare(
        r"
model Keyed {
    enum Key { A, B }
    var left: TotalMap<Key, Bool>
    var right: TotalMap<Key, Bool>
    init { all k in Key: ((k == A) == left[k] and right[k] == (k == B)) }
    invariant Reversed = not left[A]
    scenario S {}
    check Reversed in S
}",
    )
    .unwrap();
    let observed = check(&document, "S", "Reversed", None).unwrap();
    let enumerated = check_with_options(&document, "S", "Reversed", &enumerate(None)).unwrap();
    assert!(observed.execution.direct_initialization);
    assert_eq!(observed.outcome, Outcome::Violation);
    assert_eq!(observed.witness, enumerated.witness);
    let trace = encode_trace(&observed).unwrap();
    let replayed = replay(&document, &trace, None).unwrap();
    for binding in replayed.witness.initial {
        let Value::Map(entries) = binding.value else {
            panic!("expected a map");
        };
        for (key, value) in entries {
            let Value::Atom(key) = key else {
                panic!("expected an enumeration key");
            };
            let expected = matches!(
                (binding.name.as_str(), key.name.as_str()),
                ("left", "A") | ("right", "B")
            );
            assert_eq!(value, Value::Bool(expected));
        }
    }
}

#[test]
fn fallbacks_distinguish_policy_totality_and_unique_definitions() {
    use model_workbench::InitializationFallback::*;

    let source = r"
model Fallback {
    sig Key
    const empty: Seq<Bool, 0>
    var entries: TotalMap<Key, Bool>
    init { all k in Key: entries[k] == false }
    invariant Safe = true
    scenario S { scope Key = exactly 0 bind empty = [] }
    check Safe in S
}";
    for (body, expected) in [
        ("entries[k] == false", None),
        ("entries[k] == head(empty)", Some(UnprovenTotality)),
        (
            "(entries[k] == false and entries[k] == false)",
            Some(UncertifiedDefinitions),
        ),
    ] {
        let source = source.replace("entries[k] == false", body);
        let document = prepare(&source).unwrap();
        let result = check(&document, "S", "Safe", None).unwrap();
        assert_eq!(result.outcome, Outcome::Holds);
        assert_eq!(result.initialization_fallback, expected);
        let reference = check_with_options(&document, "S", "Safe", &enumerate(None)).unwrap();
        assert_eq!(reference.outcome, Outcome::Holds);
        assert_eq!(
            reference.initialization_fallback,
            Some(RequestedEnumeration)
        );
    }
}
