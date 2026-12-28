use model_workbench::{
    BundleSource, DiagnosticKind, Outcome, bundle_model, check, encode_trace, prepare, replay,
};

const DECLARATION: &str = "enum Release { V1, V2 }";

fn part(id: &str, source: &str, requires: &[&str]) -> BundleSource {
    BundleSource {
        id: id.to_owned(),
        source: source.to_owned(),
        requires: requires.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[test]
fn changing_an_enum_rechecks_two_consumers_and_invalidates_the_old_trace() {
    let deployment = r#"model Deployment {
        var running: Release
        init { running == V1 }
        action upgrade() when running == V1 { running := V2 }
        invariant StaysAtV1 = running == V1
        scenario Small {}
        check StaysAtV1 in Small
    }"#;
    let rollback = r#"model Rollback {
        var running: Release
        init { running == V2 }
        action rollBack() when running == V2 { running := V1 }
        invariant StaysAtV2 = running == V2
        scenario Small {}
        check StaysAtV2 in Small
    }"#;
    let mut sources = [
        part(
            "shared",
            &format!("model Versions {{ {DECLARATION} }}"),
            &[],
        ),
        part("deployment", deployment, &["shared"]),
        part("rollback", rollback, &["shared"]),
    ];

    let scenarios = [
        ("deployment", "StaysAtV1", deployment),
        ("rollback", "StaysAtV2", rollback),
    ];
    let runs = scenarios.map(|(entry, property, source)| {
        let expanded = bundle_model(entry, &sources).unwrap();
        let prepared = prepare(expanded.source()).unwrap();
        let report = check(&prepared, "Small", property, None).unwrap();
        let standalone = prepare(&source.replacen('{', &format!("{{ {DECLARATION}"), 1)).unwrap();
        let ordinary = check(&standalone, "Small", property, None).unwrap();
        assert_eq!(report.outcome, Outcome::Violation);
        assert_eq!(report.outcome, ordinary.outcome);
        assert_eq!(report.witness, ordinary.witness);
        let trace = encode_trace(&report).unwrap();
        replay(&prepared, &trace, None).unwrap();
        let start = expanded.source().find(DECLARATION).unwrap();
        let original = sources[0].source.find(DECLARATION).unwrap();
        assert_eq!(
            expanded.origin(start..start + DECLARATION.len()),
            Some(("shared", original..original + DECLARATION.len())),
        );
        (trace, prepared.source_sha256().to_owned())
    });

    sources[0].source = "model Versions { enum Release { V1, V2, V3 } }".into();
    for ((entry, property, _), (old_trace, old_digest)) in scenarios.into_iter().zip(runs) {
        let expanded = bundle_model(entry, &sources).unwrap();
        let prepared = prepare(expanded.source()).unwrap();
        assert_ne!(prepared.source_sha256(), old_digest);
        assert_eq!(
            replay(&prepared, &old_trace, None).err().unwrap().kind,
            DiagnosticKind::InvalidReplay,
        );
        let report = check(&prepared, "Small", property, None).unwrap();
        assert_eq!(report.outcome, Outcome::Violation);
        replay(&prepared, &encode_trace(&report).unwrap(), None).unwrap();
    }
}

#[test]
fn a_diamond_inserts_its_shared_enum_once_and_is_order_independent() {
    let mut sources = [
        part("consumer", "model Consumer {}", &["right", "left"]),
        part("left", "model Left {}", &["common"]),
        part("right", "model Right {}", &["common"]),
        part("common", &format!("model Common {{ {DECLARATION} }}"), &[]),
        part("unrelated", "model Unrelated {}", &[]),
    ];
    let expanded = bundle_model("consumer", &sources).unwrap();
    assert_eq!(expanded.source().matches(DECLARATION).count(), 1);
    sources[0].requires.reverse();
    sources.reverse();
    assert_eq!(
        expanded.source(),
        bundle_model("consumer", &sources).unwrap().source(),
    );
    sources[0].source.push_str(" // Unrelated edit");
    assert_eq!(
        expanded.source(),
        bundle_model("consumer", &sources).unwrap().source(),
    );

    // A manifest edge or shared comment can change without changing the model body.
    sources[2].requires.clear();
    let changed_graph = bundle_model("consumer", &sources).unwrap();
    let body = |model: &str| model.split_once('\n').unwrap().1.to_owned();
    assert_eq!(body(expanded.source()), body(changed_graph.source()));
    assert_ne!(expanded.source(), changed_graph.source());

    sources[1].source.push_str(" // Shared edit");
    let changed_text = bundle_model("consumer", &sources).unwrap();
    assert_eq!(body(changed_graph.source()), body(changed_text.source()));
    assert_ne!(changed_graph.source(), changed_text.source());
}

#[test]
fn malformed_dependencies_have_diagnostics_from_the_relevant_source() {
    let mut sources = [
        part(
            "consumer",
            "model Consumer { enum Release { V1 } }",
            &["shared"],
        ),
        part("shared", &format!("model Shared {{ {DECLARATION} }}"), &[]),
    ];
    let duplicate = bundle_model("consumer", &sources).unwrap_err();
    let span = duplicate.span.unwrap();
    assert!(duplicate.message.contains("shared: duplicate"));
    assert_eq!(&sources[1].source[span], "Release");

    sources[1].requires.push("consumer".into());
    assert!(
        bundle_model("consumer", &sources)
            .unwrap_err()
            .message
            .contains("cycle")
    );

    sources[1].requires.clear();
    sources[1].source = "model Shared { var running: Bool }".into();
    let unsupported = bundle_model("consumer", &sources).unwrap_err();
    let span = unsupported.span.unwrap();
    assert_eq!(&sources[1].source[span], "var running: Bool");

    sources[1].source = "model Shared { enum Event { Seen(Release) } }".into();
    let unsupported = bundle_model("consumer", &sources).unwrap_err();
    assert!(unsupported.message.contains("cannot have payloads"));
    assert_eq!(
        &sources[1].source[unsupported.span.unwrap()],
        "Seen(Release)"
    );

    sources[0].requires = vec!["missing".into()];
    assert!(
        bundle_model("consumer", &sources)
            .unwrap_err()
            .message
            .contains("unknown")
    );
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]

    #[test]
    fn source_and_dependency_order_do_not_change_a_bundle(
        edges in proptest::array::uniform10(proptest::prelude::any::<bool>()),
    ) {
        let mut sources = vec![part("entry", "model Consumer {}", &["a", "b", "c", "d", "e"])];
        let mut edge = edges.into_iter();
        for (i, id) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
            let parents: Vec<_> = ["a", "b", "c", "d", "e"][..i]
                .iter()
                .copied()
                .filter(|_| edge.next().unwrap())
                .collect();
            sources.push(part(id, &format!("model Shared {{ enum E{i} {{ V{i} }} }}"), &parents));
        }
        let expected = bundle_model("entry", &sources).unwrap();
        sources.reverse();
        for source in &mut sources {
            source.requires.reverse();
        }
        let actual = bundle_model("entry", &sources).unwrap();
        proptest::prop_assert_eq!(expected.source(), actual.source());
        for i in 0..5 {
            proptest::prop_assert_eq!(actual.source().matches(&format!("enum E{i} ")).count(), 1);
        }
    }
}
