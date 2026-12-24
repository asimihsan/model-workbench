use model_workbench::{
    DiagnosticKind, Outcome, SOURCE_BYTE_LIMIT, TRACE_BYTE_LIMIT, check, describe, encode_trace,
    prepare, replay,
};

const LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
const ROLLBACK: &str = include_str!("../../../examples/rollback/rollback.model");
const PACKAGES: &str = include_str!("../../../examples/archive/legacy/packages.model");

#[test]
fn in_memory_checks_match_fixed_scenarios_and_replay_every_witness() {
    use Outcome::*;
    let lock = prepare(LOCK).unwrap();
    let rollback = prepare(ROLLBACK).unwrap();
    let packages = prepare(PACKAGES).unwrap();
    for (document, scenario, property, outcome, states, steps) in [
        (&lock, "Weak", "BothWaiting", Found, None, Some(2)),
        (&lock, "Weak", "MutualExclusion", Holds, Some(8), None),
        (&lock, "Strong", "MutualExclusion", Holds, Some(8), None),
        (&rollback, "fifo", "Quiescent", Found, Some(6), Some(4)),
        (
            &rollback,
            "reorderable",
            "Quiescent",
            Found,
            Some(7),
            Some(4),
        ),
        (
            &rollback,
            "fifo",
            "ConvergedWhenQuiescent",
            Holds,
            Some(6),
            None,
        ),
        (
            &rollback,
            "reorderable",
            "ConvergedWhenQuiescent",
            Violation,
            Some(8),
            Some(4),
        ),
        (
            &packages,
            "fixture",
            "InstalledDependencies",
            Violation,
            None,
            Some(2),
        ),
    ] {
        let report = check(document, scenario, property, None)
            .unwrap_or_else(|error| panic!("{scenario}/{property}: {error}"));
        assert_eq!(report.outcome, outcome, "{scenario}/{property}");
        if let Some(states) = states {
            assert_eq!(report.stats.states, states);
        }
        assert_eq!(report.witness.as_ref().map(|path| path.steps.len()), steps);
        if report.witness.is_some() {
            let bytes = encode_trace(&report).unwrap();
            assert_eq!(
                bytes,
                encode_trace(&check(document, scenario, property, None).unwrap()).unwrap()
            );
            let replayed = replay(document, &bytes, None).unwrap();
            assert_eq!(Some(replayed.witness), report.witness);
            assert!(replayed.work > 0);
        }
    }
}

#[test]
fn rollback_inheritance_preserves_every_query_and_replay() {
    let inherited_header = "  scenario reorderable extends fifo {\n";
    let standalone_header =
        "  scenario reorderable {\n    scope Device = {bus}\n    bind target = bus\n";
    assert_eq!(ROLLBACK.matches(inherited_header).count(), 1);
    let standalone = prepare(&ROLLBACK.replacen(inherited_header, standalone_header, 1)).unwrap();
    let inherited = prepare(ROLLBACK).unwrap();
    let description = describe(&standalone).unwrap();
    assert_eq!(description, describe(&inherited).unwrap());
    assert_eq!(description.queries.len(), 4);

    for query in description.queries {
        let check_query =
            |document| check(document, &query.scenario, &query.property, None).unwrap();
        let old = check_query(&standalone);
        let new = check_query(&inherited);
        assert_eq!(old.selection, new.selection);
        assert_eq!(old.outcome, new.outcome);
        assert_eq!(old.stats, new.stats);
        assert_eq!(old.instance, new.instance);
        assert_eq!(old.witness, new.witness);
        assert_eq!(old.lasso, new.lasso);

        for (document, report) in [(&standalone, &old), (&inherited, &new)] {
            if let Some(witness) = &report.witness {
                let trace = encode_trace(report).unwrap();
                assert_eq!(&replay(document, &trace, None).unwrap().witness, witness);
            }
        }
    }
}

#[test]
fn pre_queue_guard_rollback_trace_replays_at_its_original_budget() {
    // Original source and CLI trace before the queue guard, scenario reorderable.
    let original = prepare(include_str!("fixtures/rollback-v1.model")).unwrap();
    let trace = include_bytes!("fixtures/rollback-v1.json");
    let replayed = replay(&original, trace, Some(728)).unwrap();
    assert_eq!(replayed.work, 728);
    assert_eq!(replayed.witness.steps.len(), 4);
    assert_eq!(
        replay(&original, trace, Some(727)).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
    let migrated = prepare(ROLLBACK).unwrap();
    let error = replay(&migrated, trace, None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    assert!(error.message.contains("source digest"));
}

#[test]
fn changed_source_drives_verdict_and_relational_and_zero_edge_replay() {
    let lock = prepare(LOCK).unwrap();
    let report = check(&lock, "Weak", "BothWaiting", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    let changed = prepare(&format!("{LOCK}\n")).unwrap();
    assert_eq!(
        replay(&changed, &bytes, None).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );

    let changed = LOCK.replace(
        "all c in Client: phase[c] == Waiting",
        "any c in Client: phase[c] == Critical",
    );
    let document = prepare(&changed).unwrap();
    let report = check(&document, "Weak", "BothWaiting", None).unwrap();
    let trace = encode_trace(&report).unwrap();
    let path = replay(&document, &trace, None).unwrap().witness;
    assert_eq!(
        path.steps
            .iter()
            .map(|edge| edge.action.as_str())
            .collect::<Vec<_>>(),
        ["request", "acquire"]
    );

    let changed = LOCK.replace("all c in Client: phase[c] == Waiting", "false");
    assert_eq!(
        check(&prepare(&changed).unwrap(), "Weak", "BothWaiting", None)
            .unwrap()
            .outcome,
        Outcome::Unreachable
    );

    let changed = LOCK.replace("all c in Client: phase[c] == Waiting", "true");
    let document = prepare(&changed).unwrap();
    let report = check(&document, "Weak", "BothWaiting", None).unwrap();
    let trace = encode_trace(&report).unwrap();
    assert!(
        replay(&document, &trace, None)
            .unwrap()
            .witness
            .steps
            .is_empty()
    );
    assert_eq!(
        replay(&document, &trace, Some(0)).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
}

#[test]
fn portable_api_rejects_oversized_and_unsupported_inputs() {
    let oversized = "x".repeat(SOURCE_BYTE_LIMIT + 1);
    assert_eq!(
        prepare(&oversized).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
    let lock = prepare(LOCK).unwrap();
    let oversized = vec![b' '; TRACE_BYTE_LIMIT + 1];
    assert_eq!(
        replay(&lock, &oversized, None).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );
    assert_eq!(
        check(&lock, "Weak", "missing", None).unwrap_err().kind,
        DiagnosticKind::Input
    );
    assert_eq!(
        check(&lock, "Weak", "BothWaiting", Some(0))
            .unwrap()
            .outcome,
        Outcome::Cutoff
    );
}

#[test]
fn absent_instances_and_initial_states_have_distinct_diagnostics() {
    for (declarations, kind) in [
        (
            "fact Impossible = false init { true }",
            DiagnosticKind::NoInstance,
        ),
        ("init { false }", DiagnosticKind::NoInitialState),
    ] {
        let source = format!(
            "model M {{ var x: Bool {declarations} invariant P = true scenario S {{}} check P in S }}"
        );
        assert_eq!(
            check(&prepare(&source).unwrap(), "S", "P", None)
                .unwrap_err()
                .kind,
            kind
        );
    }
}

#[test]
fn portable_domain_limits_apply_to_source_types() {
    let atoms = (0..32)
        .map(|ordinal| format!("n{ordinal}"))
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!(
        "model M {{ sig A var x: Set<A> init {{ true }} invariant P = true scenario S {{ scope A = {{{atoms}}} }} check P in S }}"
    );
    let error = check(&prepare(&source).unwrap(), "S", "P", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Unsupported);
    assert!(error.message.contains("cardinality"));
    let source = "model M { var x: TotalMap<Seq<Bool, 12>, Seq<Bool, 0>> init { true } invariant P = true scenario S {} check P in S }";
    let error = check(&prepare(source).unwrap(), "S", "P", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Cutoff);
    assert!(error.message.contains("materialization"));
}

#[test]
fn nested_record_witnesses_round_trip_at_portable_depth() {
    let source = |depth| {
        let records = (0..depth)
            .map(|i| {
                let field = if i == 0 {
                    "Bool".to_owned()
                } else {
                    format!("R{}", i - 1)
                };
                format!("record R{i} {{ field: {field} }}")
            })
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "model M {{ {records} var x: R{} init {{ true }} predicate P = true scenario S {{}} find reachable P in S }}",
            depth - 1
        )
    };
    let document = prepare(&source(31)).unwrap();
    let report = check(&document, "S", "P", None).unwrap();
    let trace = encode_trace(&report).unwrap();
    assert_eq!(
        Some(replay(&document, &trace, None).unwrap().witness),
        report.witness
    );

    let document = prepare(&source(65)).unwrap();
    let error = check(&document, "S", "P", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Cutoff);
    assert!(error.message.contains("type nesting"));
}

#[test]
fn numeric_limits_are_independent_of_host_word_size() {
    let source = "model M { sig Empty var x: Seq<Empty, 4294967296> init { true } invariant P = true scenario S { scope Empty = {unit} } check P in S }";
    let error = check(&prepare(source).unwrap(), "S", "P", None).unwrap_err();
    assert!(
        error.message.contains("sequence capacity is out of range"),
        "{error}"
    );
    let source =
        "model M { init { true } invariant P = 4294967296 == 0 scenario S {} check P in S }";
    let error = check(&prepare(source).unwrap(), "S", "P", None).unwrap_err();
    assert!(
        error.message.contains("natural literal out of range"),
        "{error}"
    );
}

#[test]
fn long_boolean_chains_cut_off_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(|| {
            for expression in [
                format!("{}true", "not ".repeat(100)),
                format!("true{}", " and true".repeat(100)),
            ] {
                let source = format!(
                    "model M {{ init {{ true }} invariant P = {expression} scenario S {{}} check P in S }}"
                );
                let document = prepare(&source).unwrap();
                let diagnostic = check(&document, "S", "P", None).unwrap_err();
                assert_eq!(diagnostic.kind, DiagnosticKind::Cutoff);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn collection_syntax_is_preserved_in_quantifier_domains_and_calls() {
    let source = |expression| {
        format!(
            "model M {{ sig A fn ok(): Bool = true init {{ true }} invariant P = {expression} scenario S {{ scope A = {{A, b}} }} check P in S }}"
        )
    };
    let document = prepare(&source("any x in {A}: x != A")).unwrap();
    assert_eq!(
        check(&document, "S", "P", None).unwrap().outcome,
        Outcome::Violation
    );
    for expression in ["any x in [A]: x != A", "[ok]()"] {
        let document = prepare(&source(expression)).unwrap();
        assert_eq!(
            check(&document, "S", "P", None).unwrap_err().kind,
            DiagnosticKind::Input
        );
    }
}

#[test]
fn inferred_types_cannot_bypass_type_expansion_limits() {
    let quantifiers = (1..=17)
        .map(|i| format!("all x{i} in {{(x{}, x{})}}: ", i - 1, i - 1))
        .collect::<String>();
    let source = format!(
        "model M {{ init {{ true }} invariant P = all x0 in {{true}}: {quantifiers}true scenario S {{}} check P in S }}"
    );
    let document = prepare(&source).unwrap();
    let error = check(&document, "S", "P", Some(0)).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Cutoff);
    assert!(error.message.contains("type expansion"), "{error}");
}
