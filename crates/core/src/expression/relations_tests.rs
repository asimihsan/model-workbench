use super::*;
use crate::{Expr, Meter, Read, StorageMode, expression::StorageContext};
use proptest::prelude::*;
fn atom(name: &str, ordinal: usize) -> Value {
    Value::Atom(name.into(), ordinal)
}
fn edge(from: Value, to: Value) -> Value {
    Value::Record(vec![from, to])
}
fn execute(
    expression: &Expr,
    constants: &[Value],
    mode: StorageMode,
    limit: Option<u64>,
) -> (Result<Value, Diagnostic>, u64) {
    let storage = StorageContext::candidate(mode);
    let meter = Meter::new(limit);
    let mut cx = Context {
        constants,
        current: crate::expression::Current::Slice(&[]),
        next: &[],
        bindings: vec![],
        scope: Default::default(),
        meter: Some(&meter),
        typing: None,
        runtime: Default::default(),
        storage: Some(&storage),
    };
    (expression.eval(&mut cx), meter.work())
}
fn compare(edges: BTreeSet<Value>, start: Value) {
    let constants = [Value::Set(edges), start];
    let read = || Box::new(Expr::Read(Read::Constant(0)));
    for expression in [
        Expr::Acyclic(read()),
        Expr::Reachable(read(), Box::new(Expr::Read(Read::Constant(1)))),
    ] {
        let generic = execute(&expression, &constants, StorageMode::Generic, None);
        assert_eq!(
            execute(&expression, &constants, StorageMode::Auto, None),
            generic
        );
        assert!(generic.1 < 1000);
        for budget in 0..=generic.1 {
            assert_eq!(
                execute(&expression, &constants, StorageMode::Auto, Some(budget)),
                execute(&expression, &constants, StorageMode::Generic, Some(budget)),
                "budget {budget} on {expression:?}"
            );
        }
    }
}
#[test]
fn sparse_nonconsecutive_vertices_cycles_foreign_sorts_and_large_relations_are_supported() {
    let sparse = [
        edge(atom("A", 0), atom("A", usize::MAX - 1)),
        edge(atom("A", usize::MAX - 1), atom("B", usize::MAX - 1)),
        edge(atom("B", usize::MAX - 1), atom("A", 0)),
    ]
    .into();
    compare(sparse, atom("Missing", usize::MAX));
    compare(BTreeSet::new(), atom("Missing", usize::MAX));
    // 65 vertices exceed a machine word, but remain a compact observed graph.
    let edges: BTreeSet<_> = (0..64)
        .map(|i| edge(atom("Wide", i * 100_003), atom("Wide", (i + 1) * 100_003)))
        .collect();
    compare(edges.clone(), atom("Wide", 0));
    let constants = [Value::Set(edges), atom("Wide", 0)];
    let expression = Expr::Reachable(
        Box::new(Expr::Read(Read::Constant(0))),
        Box::new(Expr::Read(Read::Constant(1))),
    );
    assert_eq!(
        execute(&expression, &constants, StorageMode::Auto, None),
        execute(&expression, &constants, StorageMode::Generic, None)
    );
    let value = execute(&expression, &constants, StorageMode::Auto, None)
        .0
        .unwrap();
    let ValueRef::Set(result) = value.kind() else {
        panic!("set");
    };
    assert_eq!(result.len(), 64);
}
#[test]
fn compound_or_malformed_vertices_fall_back_with_original_competing_errors() {
    let compound = Value::Record(vec![Value::Bool(false)]);
    compare([edge(compound.clone(), compound.clone())].into(), compound);
    for bad in [
        Value::Bool(false),
        Value::Record(vec![]),
        Value::Record(vec![atom("A", 0)]),
    ] {
        compare([edge(atom("A", 0), atom("A", 1)), bad].into(), atom("A", 0));
    }
    compare(
        [edge(atom("A", 0), Value::Bool(false))].into(),
        Value::Bool(false),
    );
}
proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0xc04a_4e1a), ..ProptestConfig::default() })]
    #[test]
    fn seeded_atom_graphs_preserve_strict_reachability_cycles_and_all_budget_prefixes(
        count in 1usize..=5, bits in any::<u32>(), foreign_bits in any::<u8>(), start in 0usize..7,
        wide in any::<bool>(), malformed in 0u8..5,
    ) {
        let vertex = |i| atom(if foreign_bits & (1u8 << (i % 8)) == 0 {"A"} else {"B"},
            if wide {usize::MAX - i * 100_003} else {i});
        let mut edges: BTreeSet<_> = (0..count * count).filter(|bit| bits & (1 << bit) != 0)
            .map(|bit| edge(vertex(bit / count), vertex(bit % count))).collect();
        if malformed == 1 { edges.insert(Value::Bool(false)); }
        if malformed == 2 { edges.insert(Value::Record(vec![vertex(0)])); }
        if malformed == 3 { edges.insert(edge(vertex(0), Value::Record(vec![Value::Bool(true)]))); }
        let start = if malformed == 4 { Value::Bool(false) } else { vertex(start) };
        compare(edges, start);
    }
}
