use model_workbench::{
    CanonicalRows, CheckOptions, DiagnosticKind, GenerationEngine, GenerationMode, Outcome,
    check_with_options, prepare,
};
fn options(mode: GenerationMode) -> CheckOptions {
    CheckOptions {
        generation: mode,
        ..Default::default()
    }
}
fn source(facts: &str, query: &str, scope: &str) -> String {
    format!(
        "model G {{ sig V enum Color {{A,B,C}} const label: TotalMap<V,Color> const edges: Rel<V,V> {facts} predicate Pick = {query} scenario S {{scope V = {scope}}} find instance Pick in S }}"
    )
}
#[test]
fn modes_preserve_first_instance_and_report_the_selected_engine() {
    let source = source(
        "fact Keys = allDistinct(label) fact Dag = acyclic(edges)",
        "true",
        "exactly 3",
    );
    let document = prepare(&source).unwrap();
    let generic =
        check_with_options(&document, "S", "Pick", &options(GenerationMode::Generic)).unwrap();
    for mode in [GenerationMode::Auto, GenerationMode::Structured] {
        let result = check_with_options(&document, "S", "Pick", &options(mode)).unwrap();
        assert_eq!(result.instance, generic.instance);
        assert_eq!(result.engine, GenerationEngine::Structured);
    }
    assert_eq!(generic.engine, GenerationEngine::Generic);
}
#[test]
fn helpers_and_earlier_eager_errors_prevent_structured_pruning() {
    for facts in [
        "const empty: Seq<Bool,0> fn ignore(x: Bool): Bool = true fact Error = ignore(head(empty)) fact Dag = acyclic(edges)",
        "fn acyclic(r: Rel<V,V>): Bool = true fact Shadow = acyclic(edges)",
    ] {
        let mut source = source(facts, "true", "exactly 2");
        if facts.contains("empty") {
            source = source.replace("scenario S {", "scenario S {bind empty = [] ");
        }
        let document = prepare(&source).unwrap();
        let required =
            check_with_options(&document, "S", "Pick", &options(GenerationMode::Structured))
                .unwrap_err();
        assert_eq!(required.kind, DiagnosticKind::Unsupported);
        assert!(required.span.is_some());
        let automatic = check_with_options(&document, "S", "Pick", &options(GenerationMode::Auto));
        if facts.contains("empty") {
            let error = automatic.unwrap_err();
            assert_eq!(error.kind, DiagnosticKind::Evaluation);
            assert!(error.message.contains("EmptyHead"));
        } else {
            let report = automatic.unwrap();
            assert_eq!(report.engine, GenerationEngine::Generic);
            assert_eq!(report.outcome, Outcome::InstanceFound);
        }
    }
}
#[test]
fn portable_relation_axis_boundary_is_never_truncated() {
    let document = prepare(&source("fact Dag = acyclic(edges)", "true", "exactly 6")).unwrap();
    for mode in [
        GenerationMode::Generic,
        GenerationMode::Auto,
        GenerationMode::Structured,
    ] {
        assert_eq!(
            check_with_options(&document, "S", "Pick", &options(mode))
                .unwrap_err()
                .kind,
            DiagnosticKind::Unsupported
        );
    }
}
fn symmetry(
    source: &str,
    keys: &[&str],
) -> Result<model_workbench::CheckReport, model_workbench::Diagnostic> {
    let document = prepare(source).unwrap();
    check_with_options(
        &document,
        "S",
        "Pick",
        &CheckOptions {
            symmetry: Some(CanonicalRows {
                keys: keys.iter().map(|s| s.to_string()).collect(),
            }),
            ..Default::default()
        },
    )
}
#[test]
fn canonical_rows_reject_distinguishing_partial_and_nonunique_requests() {
    let named = source(
        "fact Keys = allDistinct(label) fact Dag = acyclic(edges)",
        "label[x] == A",
        "{x,y}",
    );
    assert_eq!(
        symmetry(&named, &["label"]).unwrap_err().kind,
        DiagnosticKind::Unsupported
    );
    let superset = source(
        "const extra: TotalMap<V,Color> fact Keys = allDistinct(label,extra) fact Dag = acyclic(edges)",
        "true",
        "exactly 2",
    );
    assert_eq!(
        symmetry(&superset, &["label"]).unwrap_err().kind,
        DiagnosticKind::Unsupported
    );
    let normal = source(
        "fact Keys = allDistinct(label) fact Dag = acyclic(edges)",
        "true",
        "exactly 2",
    );
    assert_eq!(
        symmetry(&normal, &["label", "label"]).unwrap_err().kind,
        DiagnosticKind::Unsupported
    );
    let partial=source("const empty: Seq<Bool,0> fn ignore(x: Bool): Bool = true fact Keys = allDistinct(label) fact Dag = acyclic(edges)","ignore(head(empty))","exactly 2").replace("scenario S {","scenario S {bind empty = [] ");
    assert_eq!(
        symmetry(&partial, &["label"]).unwrap_err().kind,
        DiagnosticKind::Unsupported
    );
}

#[test]
fn empty_product_before_or_after_a_relation_never_builds_or_addresses_its_axes() {
    for relation_size in [2, 6] {
        for declarations in [
            "const edges: Rel<W,W> const x: V",
            "const x: V const edges: Rel<W,W>",
        ] {
            let source = format!(
                "model Empty {{sig W sig V {declarations} fact Dag = acyclic(edges) predicate Pick = true scenario S {{scope W = exactly {relation_size} scope V = exactly 0}} find instance Pick in S}}"
            );
            let document = prepare(&source).unwrap();
            for mode in [
                GenerationMode::Generic,
                GenerationMode::Auto,
                GenerationMode::Structured,
            ] {
                assert_eq!(
                    check_with_options(&document, "S", "Pick", &options(mode))
                        .unwrap_err()
                        .kind,
                    DiagnosticKind::NoInstance,
                    "size={relation_size} declarations={declarations} mode={mode:?}"
                );
            }
        }
    }
}
