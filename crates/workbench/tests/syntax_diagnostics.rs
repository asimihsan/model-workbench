use model_workbench::{DiagnosticKind, Outcome, check, prepare};

const SAMPLE: &str = include_str!("fixtures/syntax_error_place.model");

#[test]
fn points_to_the_unparenthesized_quantifier() {
    let source = SAMPLE
        .replace("and any", "and\n    \u{2003}any")
        .replace("model SyntaxErrorPlace", "// λ\nmodel SyntaxErrorPlace");
    let start = source.find("any e").unwrap();
    let line = source[..start].bytes().filter(|&b| b == b'\n').count() + 1;
    let invalid = prepare(&source).unwrap_err();
    assert_eq!(invalid.kind, DiagnosticKind::Input);
    assert_eq!(invalid.span, Some(start..start + 3));
    assert!(
        invalid.message.contains(&format!("line {line}, column 6")),
        "{}",
        invalid.message
    );
    assert!(invalid.message.contains("any e in Entry: e == First"));

    let corrected = source.replace("any e in Entry: e == First", "(any e in Entry: e == First)");
    let document = prepare(&corrected).unwrap();
    assert_eq!(
        check(&document, "One", "Fine", None).unwrap().outcome,
        Outcome::Violation
    );

    let nearby = corrected.replace("e == First)", "e == First]");
    let start = nearby.find("First]").unwrap() + "First".len();
    assert_eq!(prepare(&nearby).unwrap_err().span, Some(start..start + 1));
}
