use model_workbench::{DiagnosticKind, Outcome, check, inspect_property, prepare};
use model_workbench_protocol::property_observations::Observation;
use proptest::prelude::*;

const ANY_HINT: &str = "Use `any x in T: ...` for an existential quantifier.";

fn source(expr: &str) -> String {
    format!("model Diagnostics {{ predicate P = {expr} scenario S {{}} find instance P in S }}")
}

fn parentheses(expression: &str, pairs: usize) -> String {
    format!("{}{expression}{}", "(".repeat(pairs), ")".repeat(pairs))
}

#[test]
fn valid_exists_identifiers_and_unrelated_syntax_keep_their_meanings() {
    let valid = "model M {
        const exists: Bool
        predicate P = any x in Bool: x and exists
        scenario S {}
        find instance P in S
    }";
    let document = prepare(valid).unwrap();
    assert_eq!(
        check(&document, "S", "P", None).unwrap().outcome,
        Outcome::InstanceFound
    );

    let commented = source("exists // binder in a comment\n binder in Bool: binder");
    let problem = prepare(&commented).unwrap_err();
    let binder = commented.rfind("binder in ").unwrap();
    assert_eq!(problem.span, Some(binder..binder + "binder".len()));
    assert!(problem.message.contains(ANY_HINT));

    for source in [
        "model M { const exists x in Bool: x scenario S {} }",
        "model M { predicate P = exists x in Bool: x scenario S { bind value = } }",
        "model M { predicate Broken = ) predicate P = exists x in Bool: x }",
        "model M { predicate P = true // exists x in Bool: x\n scenario S { bind value = } }",
        "model M { predicate P = exists x in Bool }",
    ] {
        let error = prepare(source).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input, "{source}");
        assert!(!error.message.contains(ANY_HINT), "{source}: {error}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn suggested_repair_keeps_the_offending_binder_span(
        comment in "[a-z]{0,24}",
        trivia in prop::sample::select(vec![" ", "\t", "\u{2003}", "\r\n"]),
        domain in prop::sample::select(vec!["Bool", "{true}", "({false, true})"]),
    ) {
        let expression = format!("exists // λ {comment}\r\n{trivia}binder in {domain}: binder");
        let input = source(&expression);
        let error = prepare(&input).unwrap_err();
        let start = input.rfind("binder in ").unwrap();
        prop_assert_eq!(error.span, Some(start..start + "binder".len()));
        prop_assert_eq!(error.kind, DiagnosticKind::Input);
        prop_assert!(error.message.contains(ANY_HINT), "{}", error.message);
        let corrected = input.replacen("exists", "any", 1);
        let report = check(&prepare(&corrected).unwrap(), "S", "P", None).unwrap();
        prop_assert_eq!(report.outcome, Outcome::InstanceFound);
    }
}

#[test]
fn adjacent_depth_and_frame_limits_keep_distinct_diagnostics() {
    let depth = "expression elaboration nesting depth limit exceeded";
    let frames = "expression elaboration active-frame limit exceeded";
    let frame_boundary = format!("{}true", "not ".repeat(31));
    let deeper_frame = format!("not {frame_boundary}");
    for (passing, failing, message) in [
        (
            parentheses("not not true", 13),
            parentheses("not not not true", 13),
            depth,
        ),
        (frame_boundary, deeper_frame, frames),
    ] {
        let before = prepare(&source(&passing)).unwrap();
        assert!(check(&before, "S", "P", None).is_ok(), "{passing}");
        let after_source = source(&failing);
        let after = prepare(&after_source).unwrap();
        let error = check(&after, "S", "P", None).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Cutoff);
        assert_eq!(error.message, message);
        let span = error.span.unwrap();
        assert!(!span.is_empty() && after_source.get(span).is_some());
    }
}

#[test]
fn exact_work_carries_a_distinct_cutoff_message_and_preserves_short_circuiting() {
    let input = "model M {
        fn wrapped(x: Bool): Bool = not x
        var queue: Seq<Bool, 1>
        init { queue == [] }
        invariant Safe = (false and wrapped(wrapped(head(queue)))) implies true
        scenario S {}
        check Safe in S
    }";
    let document = prepare(input).unwrap();
    let reference = check(&document, "S", "Safe", None).unwrap();
    assert_eq!(reference.outcome, Outcome::Holds);

    let full = inspect_property(&document, "S", "Safe", 100_000).unwrap();
    let exact = full.expression_work.0;
    assert!(exact > 0);
    for limit in [0, exact - 1] {
        let stopped = inspect_property(&document, "S", "Safe", limit).unwrap();
        assert_eq!(stopped.expression_work.0, limit);
        assert!(matches!(
            &stopped.sections[0].observation,
            Observation::Unknown { diagnostic: DiagnosticKind::Cutoff, message }
                if message == "expression elaboration work limit exceeded"
        ));
    }
    for limit in [exact, exact + 1] {
        let completed = inspect_property(&document, "S", "Safe", limit).unwrap();
        assert!(
            matches!(&completed.sections[0].observation, Observation::Known { reads } if reads.len() == 1 && reads[0].name == "queue")
        );
        assert_eq!(completed.expression_work.0, exact);
    }
}

#[test]
fn repeated_existential_spellings_and_other_contextual_errors() {
    let repeated = source("(exists x in Bool: x) and (exists y in Bool: y)");
    let problem = prepare(&repeated).unwrap_err();
    let start = repeated.find("x in").unwrap();
    assert_eq!(problem.span, Some(start..start + 1));
    assert!(problem.message.contains(ANY_HINT));
    let doc = prepare(&repeated.replace("exists", "any")).unwrap();
    assert_eq!(
        check(&doc, "S", "P", None).unwrap().outcome,
        Outcome::InstanceFound
    );

    let unrelated = repeated.replace("scenario S {}", "scenario S { bind b = }");
    assert!(!prepare(&unrelated).unwrap_err().message.contains(ANY_HINT));
    for (input, token, hint) in [
        (
            "model M { const when: Bool }",
            "when",
            "This word is reserved.",
        ),
        (
            "model M { var ready: Bool action set() { ready := true } }",
            "{ ready",
            "Use `when true`",
        ),
    ] {
        let error = prepare(input).unwrap_err();
        let start = input.find(token).unwrap();
        assert_eq!(error.span.as_ref().unwrap().start, start);
        assert!(error.message.contains(hint), "{error:?}");
    }
}
