use model_workbench::{DiagnosticKind, Outcome, check, prepare};
use proptest::prelude::*;

fn graph_source(vertices: usize, edges: &[(usize, usize)], expected: bool) -> String {
    let atoms = (0..vertices)
        .map(|i| format!("n{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let scope = if vertices == 0 {
        "exactly 0".into()
    } else {
        format!("{{{atoms}}}")
    };
    let edges = edges
        .iter()
        .map(|(a, b)| format!("(n{a},n{b})"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "model Graph {{ sig Node const edges: Rel<Node,Node>
        init {{ true }}
        invariant Correct = (acyclic(edges) == {expected}) and
          (acyclic(edges) == (all n in Node: not (n in reachable(edges,n))))
        scenario Fixed {{ scope Node = {scope} bind edges = {{{edges}}} }}
        check Correct in Fixed }}"
    )
}

fn matrix_acyclic(vertices: usize, edges: &[(usize, usize)]) -> bool {
    let mut paths = vec![vec![false; vertices]; vertices];
    for &(a, b) in edges {
        paths[a][b] = true;
    }
    for k in 0..vertices {
        for a in 0..vertices {
            for b in 0..vertices {
                paths[a][b] |= paths[a][k] && paths[k][b];
            }
        }
    }
    (0..vertices).all(|i| !paths[i][i])
}

fn holds(source: &str) {
    let report = check(&prepare(source).unwrap(), "Fixed", "Correct", None).unwrap();
    assert_eq!(report.outcome, Outcome::Holds);
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(proptest::test_runner::FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]
    #[test]
    fn sparse_cycle_check_matches_matrix_and_quantified_oracles(
        vertices in 0usize..=6,
        bits in prop::collection::vec(any::<bool>(),36)
    ) {
        let edges = (0..vertices).flat_map(|a| (0..vertices).map(move |b| (a,b)))
            .filter(|&(a,b)| bits[a*vertices+b]).collect::<Vec<_>>();
        holds(&graph_source(vertices, &edges, matrix_acyclic(vertices, &edges)));
    }

    #[test]
    fn combined_rows_match_pairwise_vec_oracle(
        left in prop::collection::vec(any::<bool>(),3),
        right in prop::collection::vec(any::<bool>(),3)
    ) {
        let rows = left.iter().zip(&right).collect::<Vec<_>>();
        let distinct = (0..3).all(|a| (a+1..3).all(|b| rows[a] != rows[b]));
        let single = (0..3).all(|a| (a+1..3).all(|b| left[a] != left[b]));
        let map = |values: &[bool]| format!("{{A:{},B:{},C:{}}}",values[0],values[1],values[2]);
        holds(&format!("model Rows {{ enum K {{ A,B,C }} const l: TotalMap<K,Bool>
            const r: TotalMap<K,Bool> init {{ true }}
            invariant Correct = (allDistinct(l,r) == {distinct}) and
              (allDistinct(l) == {single}) and
              (allDistinct(l,r) == (all a in K: all b in K:
                (l[a] == l[b] and r[a] == r[b]) implies a == b))
            scenario Fixed {{ bind l = {} bind r = {} }} check Correct in Fixed }}",map(&left),map(&right)));
    }
}

#[test]
fn sparse_fixed_relation_is_not_limited_to_sixty_four_vertices() {
    holds(&graph_source(65, &[(0, 64), (64, 1)], true));
    holds(&graph_source(65, &[(0, 64), (64, 0)], false));
}

fn rows_source(declarations: &str, predicate: &str) -> String {
    format!(
        "model Rows {{ enum K {{ A,B }} enum V {{ X,Y }}
        const m: TotalMap<K,Bool> const n: TotalMap<V,Bool>
        const empty: Seq<K,1> {declarations} init {{ true }}
        invariant Correct = {predicate}
        scenario Fixed {{ bind m = {{A:false,B:false}} bind n = {{X:false,Y:false}}
          bind empty = [] }} check Correct in Fixed }}"
    )
}

#[test]
fn type_errors_and_arity_errors_have_source_spans() {
    for predicate in [
        "acyclic(m)",
        "acyclic(true)",
        "acyclic()",
        "acyclic(m,m)",
        "allDistinct()",
        "allDistinct(true)",
        "allDistinct(m,n)",
    ] {
        let source = rows_source("", predicate);
        let error = check(&prepare(&source).unwrap(), "Fixed", "Correct", None).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input, "{predicate}: {error}");
        assert!(error.span.is_some());
    }
    let source = "model Invalid { const r: Rel<Bool,Bool> init {true}
        invariant Correct = acyclic(r) scenario Fixed {bind r = {}}
        check Correct in Fixed }";
    let error = check(&prepare(source).unwrap(), "Fixed", "Correct", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.span.is_some());
}

#[test]
fn helper_precedence_and_eager_operands_are_preserved() {
    holds(&rows_source(
        "fn acyclic(x: Bool): Bool = x fn allDistinct(x: Bool): Bool = not x",
        "acyclic(true) and allDistinct(false)",
    ));
    let source = rows_source(
        "fn bad(): TotalMap<K,Bool> = if head(empty) == A then m else m",
        "allDistinct(m,bad())",
    );
    let error = check(&prepare(&source).unwrap(), "Fixed", "Correct", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Evaluation);
    assert!(error.message.contains("EmptyHead"));
}

#[test]
fn empty_key_maps_are_vacuously_distinct_and_work_is_bounded() {
    holds(
        "model Empty { sig Key const m: TotalMap<Key,Bool> init {true}
      invariant Correct = allDistinct(m) scenario Fixed {scope Key = exactly 0 bind m = {}}
      check Correct in Fixed }",
    );
    let source = graph_source(6, &[(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)], true);
    let document = prepare(&source).unwrap();
    let complete = check(&document, "Fixed", "Correct", None).unwrap();
    assert_eq!(complete.outcome, Outcome::Holds);
    assert_eq!(
        check(&document, "Fixed", "Correct", Some(complete.stats.work - 1))
            .unwrap()
            .outcome,
        Outcome::Cutoff
    );
}
