//! `expect` clauses on queries: what they parse to, what they reject, and that
//! declaring one changes only the judgement, never the verdict.

use model_workbench::{
    DiagnosticKind, Expectation, Judgement, Outcome, QueryKind, check, describe, prepare,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

/// A counter that climbs to `bound` and stops. `length(x) == k` is reachable exactly when
/// `k <= bound`, so the verdict of each query depends on the generated numbers.
fn counter(bound: u32, k: u32, clauses: [&str; 3]) -> String {
    let [reach, invariant, instance] = clauses;
    format!(
        "model Counter {{
          const limit: Seq<Bool, 3>
          var x: Seq<Bool, 4>
          init {{ x == [] }}
          action up() when length(x) < {bound} {{ x := append(x, true) }}
          predicate Hits = length(x) == {k}
          invariant Misses = not (length(x) == {k})
          predicate Fits = length(limit) == {k}
          scenario S {{}}
          find reachable Hits in S{reach}
          check Misses in S{invariant}
          find instance Fits in S{instance}
        }}"
    )
}

fn clause(expectation: Option<Expectation>) -> String {
    expectation.map_or_else(String::new, |e| format!(" expect {}", e.word()))
}

#[test]
fn described_queries_carry_their_expectations() {
    let source = counter(2, 1, [" expect found", "", " expect not_found"]);
    let description = describe(&prepare(&source).unwrap()).unwrap();
    let expectations: Vec<_> = description.queries.iter().map(|q| q.expectation).collect();
    assert_eq!(
        expectations,
        [
            Some(Expectation::Found),
            None,
            Some(Expectation::InstanceNotFound)
        ]
    );
    let json = serde_json::to_value(&description).unwrap();
    assert_eq!(json["queries"][0]["expectation"], "found");
    assert_eq!(json["queries"][2]["expectation"], "instance_not_found");
    assert!(
        json["queries"][1].get("expectation").is_none(),
        "an undeclared expectation is omitted from the wire"
    );
}

#[test]
fn a_word_of_another_kind_names_the_two_that_fit() {
    for (clauses, message) in [
        (
            [" expect holds", "", ""],
            "find reachable can expect found or unreachable, not holds",
        ),
        (
            ["", " expect found", ""],
            "check can expect holds or violation, not found",
        ),
        (
            ["", "", " expect unreachable"],
            "find instance can expect found or not_found, not unreachable",
        ),
        (
            ["", " expect violated", ""],
            "check can expect holds or violation, not violated",
        ),
    ] {
        let source = counter(2, 1, clauses);
        let document = prepare(&source).unwrap();
        let error = describe(&document).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input);
        assert_eq!(error.message, message);
        let span = error.span.expect("the word is located");
        let bad = message.rsplit(' ').next().unwrap();
        assert_eq!(&source[span], bad);
    }
}

#[test]
fn a_bad_clause_on_any_query_rejects_the_model() {
    // Checking a well-annotated query still reports the bad clause on another.
    let source = counter(2, 1, [" expect found", " expect found", ""]);
    let error = check(&prepare(&source).unwrap(), "S", "Hits", None).unwrap_err();
    assert_eq!(
        error.message,
        "check can expect holds or violation, not found"
    );
}

#[test]
fn a_mis_kinded_query_is_reported_only_when_selected() {
    // `Hits` is a predicate, so `check Hits` is the wrong kind of query.
    let source = counter(2, 1, ["", "", ""]).replace(
        "find instance Fits in S",
        "find instance Fits in S\n          scenario T {}\n          check Hits in T",
    );
    let document = prepare(&source).unwrap();
    check(&document, "S", "Misses", None).unwrap();
    let error = check(&document, "T", "Hits", None).unwrap_err();
    assert_eq!(
        error.message,
        "query kind does not match the property declaration"
    );
}

#[test]
fn a_pinned_configuration_is_not_judged() {
    let document = prepare(&counter(3, 1, ["", "", " expect found"])).unwrap();
    let found = check(&document, "S", "Fits", None).unwrap();
    assert_eq!(found.judgement(), Some(Judgement::Met));
    let instance = found.instance.clone().unwrap();
    let pinned = model_workbench::check_instance(&document, "S", "Fits", &instance, None).unwrap();
    assert_eq!(pinned.expectation, None);
    assert_eq!(pinned.judgement(), None);
}

#[test]
fn expect_is_a_keyword_and_takes_exactly_one_word() {
    // The positive control: the same declaration with another name parses.
    prepare("model M { const e: Bool scenario S {} }").unwrap();
    for source in [
        counter(2, 1, [" expect", "", ""]),
        counter(2, 1, [" expect found found", "", ""]),
        "model M { const expect: Bool scenario S {} }".to_owned(),
    ] {
        let error = prepare(&source).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input, "{source}");
    }
}

/// Catalog entries whose queries declare no outcome, so there is nothing to compare.
/// Every query of every other entry has to declare one.
const WITHOUT_EXPECTATIONS: [&str; 10] = [
    "durable-inbox",
    "fair-lock",
    "fencing",
    "flexible-paxos",
    "packages",
    "rack-failover",
    "retry-ack",
    "rollback",
    "startup",
    "two-phase-commit",
];

/// How many queries the other entries declare together.
const JUDGED_QUERIES: usize = 110;

#[test]
fn bundled_examples_reach_every_outcome_they_declare() {
    let catalog: serde_json::Value =
        serde_json::from_str(include_str!("../../../examples/catalog.json")).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut undeclared = std::collections::BTreeSet::from(WITHOUT_EXPECTATIONS);
    let mut unmet = Vec::new();
    let mut judged = std::collections::BTreeMap::new();
    for entry in catalog["examples"].as_array().unwrap() {
        let id = entry["id"].as_str().unwrap();
        let source = std::fs::read_to_string(root.join(entry["source"].as_str().unwrap())).unwrap();
        let document = prepare(&source).unwrap();
        let queries = describe(&document).unwrap().queries;
        assert!(!queries.is_empty(), "{id} asks no question");
        let skipped = undeclared.remove(id);
        for query in queries {
            let name = format!("{id}: {} in {}", query.property, query.scenario);
            assert_eq!(query.expectation.is_none(), skipped, "{name}");
            if skipped {
                continue;
            }
            *judged.entry(id).or_insert(0) += 1;
            let report = check(&document, &query.scenario, &query.property, None).unwrap();
            if report.judgement() != Some(Judgement::Met) {
                unmet.push(format!("{name} got {:?}", report.outcome));
            }
        }
    }
    assert!(undeclared.is_empty(), "not in the catalog: {undeclared:?}");
    assert!(unmet.is_empty(), "{unmet:#?}");
    assert_eq!(
        judged.values().sum::<usize>(),
        JUDGED_QUERIES,
        "the number of judged queries changed. If you added or removed queries on \
         purpose, set JUDGED_QUERIES to the new number. Otherwise, restore the \
         missing query. Queries by example: {judged:#?}"
    );
}

fn expectation(kind: QueryKind) -> impl Strategy<Value = Option<Expectation>> {
    let [a, b] = Expectation::for_kind(kind);
    prop_oneof![Just(None), Just(Some(a)), Just(Some(b))]
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        cases: 64,
        ..ProptestConfig::default()
    })]

    /// Text to description: each generated clause reads back as the expectation written.
    #[test]
    fn expectations_round_trip_through_source(
        bound in 0u32..4,
        k in 0u32..5,
        reach in expectation(QueryKind::Reachable),
        invariant in expectation(QueryKind::Invariant),
        instance in expectation(QueryKind::Structural),
    ) {
        let source = counter(bound, k, [&clause(reach), &clause(invariant), &clause(instance)]);
        let description = describe(&prepare(&source).unwrap()).unwrap();
        let read: Vec<_> = description.queries.iter().map(|q| q.expectation).collect();
        prop_assert_eq!(read, vec![reach, invariant, instance]);
    }

    /// Declaring an expectation never changes the verdict or the search, and the
    /// judgement is met exactly when the verdict is the one declared.
    #[test]
    fn expectations_judge_the_unannotated_verdict(
        bound in 0u32..4,
        k in 0u32..5,
        reach in expectation(QueryKind::Reachable),
        invariant in expectation(QueryKind::Invariant),
        instance in expectation(QueryKind::Structural),
    ) {
        let plain = prepare(&counter(bound, k, ["", "", ""])).unwrap();
        let annotated =
            prepare(&counter(bound, k, [&clause(reach), &clause(invariant), &clause(instance)]))
                .unwrap();
        for (property, declared) in [("Hits", reach), ("Misses", invariant), ("Fits", instance)] {
            let base = check(&plain, "S", property, None).unwrap();
            let judged = check(&annotated, "S", property, None).unwrap();
            prop_assert_eq!(base.expectation, None);
            prop_assert_eq!(base.judgement(), None);
            prop_assert_eq!(judged.outcome, base.outcome);
            prop_assert_eq!(judged.stats, base.stats);
            prop_assert_eq!(&judged.witness, &base.witness);
            prop_assert_eq!(judged.expectation, declared);
            let want = declared.map(|e| {
                if e.outcome() == base.outcome { Judgement::Met } else { Judgement::Unmet }
            });
            prop_assert_eq!(judged.judgement(), want);
        }
        // The counter's verdicts follow from the numbers alone.
        let hits = check(&plain, "S", "Hits", None).unwrap().outcome;
        prop_assert_eq!(hits, if k <= bound { Outcome::Found } else { Outcome::Unreachable });
    }
}
