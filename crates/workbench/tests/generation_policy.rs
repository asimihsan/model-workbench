use model_workbench::{
    CanonicalRows, CheckOptions, DiagnosticKind, GenerationEngine, GenerationMode, Outcome,
    check_instance_with_options, check_with_options, prepare,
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
        GenerationMode::Projected,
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
                GenerationMode::Projected,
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

#[test]
fn wire_distinguishes_projection_from_the_generator_that_runs() {
    for (facts, engine, coverage) in [
        ("", "generic", "projected"),
        ("fact Dag = acyclic(edges)", "structured", "projected"),
        (
            "fact Keys = allDistinct(label) fact Dag = acyclic(edges)",
            "structured",
            "labeled",
        ),
    ] {
        let source = source(facts, "true", "exactly 2");
        let request = serde_json::json!({
            "operation": "check",
            "source": source,
            "scenario": "S",
            "property": "Pick",
            "options": {"generation": "projected"},
        });
        let actual: serde_json::Value =
            serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string()))
                .unwrap();
        assert_eq!(actual["ok"], true, "{actual}");
        assert_eq!(actual["report"]["engine"], engine, "{actual}");
        assert_eq!(actual["report"]["coverage"], coverage, "{actual}");
    }
}

#[test]
fn projected_generation_rejects_behavior_and_canonical_keys() {
    let behavior = prepare(
        r"
        model B {
          var state: Bool
          init { not state }
          action jump() when not state { state := true }
          invariant Safe = true
          temporal Progress = always(not state implies eventually(state))
          scenario S {}
          check Safe in S
          check Progress in S
        }
        ",
    )
    .unwrap();
    for property in ["Safe", "Progress"] {
        assert_eq!(
            check_with_options(
                &behavior,
                "S",
                property,
                &options(GenerationMode::Projected)
            )
            .unwrap_err()
            .kind,
            DiagnosticKind::Unsupported
        );
    }
    let structural = prepare(&source(
        "fact Keys = allDistinct(label) fact Dag = acyclic(edges)",
        "true",
        "exactly 2",
    ))
    .unwrap();
    let combined = CheckOptions {
        symmetry: Some(CanonicalRows {
            keys: vec!["label".into()],
        }),
        ..options(GenerationMode::Projected)
    };
    assert_eq!(
        check_with_options(&structural, "S", "Pick", &combined)
            .unwrap_err()
            .kind,
        DiagnosticKind::Unsupported
    );
}

#[test]
fn the_limit_identifies_the_free_constant_and_does_not_reject_pins() {
    let document = prepare(
        r"
        model LargeRelation {
          sig Person
          sig Channel
          const boxed: Bool
          const flag: Bool
          const unused: Rel<Person, Channel>
          predicate Pick = boxed and flag
          scenario Free {
            scope Person = exactly 4
            scope Channel = exactly 8
            bind boxed = true
          }
          scenario Fixed extends Free { bind unused = {} }
          find instance Pick in Free
          find instance Pick in Fixed
        }
        ",
    )
    .unwrap();
    for mode in [
        GenerationMode::Auto,
        GenerationMode::Projected,
        GenerationMode::Structured,
    ] {
        let error = check_with_options(&document, "Free", "Pick", &options(mode)).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Unsupported);
        assert!(error.message.contains("free constant 'unused'"), "{error}");
        assert!(error.message.contains("4,294,967,295"), "{error}");
    }

    let fixed = check_with_options(&document, "Fixed", "Pick", &CheckOptions::default()).unwrap();
    let pinned = check_instance_with_options(
        &document,
        "Free",
        "Pick",
        &fixed.instance.unwrap(),
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(pinned.outcome, Outcome::InstanceFound);
}

#[test]
fn a_free_relation_with_31_tuples_can_supply_its_first_value() {
    let document = prepare(
        r"
        model SmallEnough {
          sig Person
          sig Channel
          const guests: Rel<Person, Channel>
          predicate Pick = true
          scenario S {
            scope Person = exactly 1
            scope Channel = exactly 31
          }
          find instance Pick in S
        }
        ",
    )
    .unwrap();
    for generation in [GenerationMode::Generic, GenerationMode::Projected] {
        let report = check_with_options(
            &document,
            "S",
            "Pick",
            &CheckOptions {
                generation,
                work_limit: Some(1_000),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(report.outcome, Outcome::InstanceFound);
        assert_eq!(report.stats.candidates_started, 1);
        let bindings = report.instance.unwrap().bindings;
        assert_eq!(bindings[0].name, "guests");
        assert_eq!(bindings[0].value, model_workbench::Value::Set(Vec::new()));
    }
}

#[test]
fn materialization_limits_keep_their_diagnostic_in_every_generation_mode() {
    let document = prepare(
        r"
        model LargeValue {
          sig Key
          enum Singleton { One }
          const table: TotalMap<Key, Singleton>
          predicate Pick = true
          scenario S { scope Key = exactly 2048 }
          find instance Pick in S
        }
        ",
    )
    .unwrap();
    for generation in [
        GenerationMode::Auto,
        GenerationMode::Generic,
        GenerationMode::Structured,
        GenerationMode::Projected,
    ] {
        let limit = check_with_options(&document, "S", "Pick", &options(generation)).unwrap_err();
        assert_eq!(limit.kind, DiagnosticKind::Cutoff);
        assert!(limit.message.contains("free constant 'table'"), "{limit}");
        assert!(limit.message.contains("4096 nodes"), "{limit}");

        let zero = CheckOptions {
            generation,
            work_limit: Some(0),
            ..Default::default()
        };
        let cutoff = check_with_options(&document, "S", "Pick", &zero).unwrap();
        assert_eq!(cutoff.outcome, Outcome::Cutoff);
        assert_eq!(cutoff.stats.work, 0);
    }
}
