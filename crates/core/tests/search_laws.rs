//! Exhaustive generation on three states, checked against a min-plus oracle.

use model_workbench_core::{Action, Expr, Model, Query, Read, Sort, Step, Value, Verdict};

const N: usize = 3;
const UNREACHABLE: usize = N + 1;

fn sort() -> Sort {
    Sort::Atom {
        name: "Node".into(),
        size: N,
    }
}

fn is(read: Read, vertex: usize) -> Expr {
    Expr::Eq(
        Box::new(Expr::Read(read)),
        Box::new(Expr::Literal(sort(), Value::Atom("Node".into(), vertex))),
    )
}

#[test]
fn exact_reachability_and_shortest_witness_on_all_three_state_graphs() {
    for mask in 0..(1usize << (N * N)) {
        let mut transitions = vec![];
        let mut distance = [[UNREACHABLE; N]; N];
        for (a, row) in distance.iter_mut().enumerate() {
            for (b, entry) in row.iter_mut().enumerate() {
                let has_edge = mask & (1 << (N * a + b)) != 0;
                if has_edge {
                    transitions.push(Expr::And(vec![
                        is(Read::Current(0), a),
                        is(Read::Next(0), b),
                    ]));
                }
                *entry = if a == b {
                    0
                } else if has_edge {
                    1
                } else {
                    UNREACHABLE
                };
            }
        }
        for via in 0..N {
            let suffix = distance[via];
            for row in &mut distance {
                let prefix = row[via];
                for (cost, remaining) in row.iter_mut().zip(suffix) {
                    *cost = (*cost).min(prefix + remaining);
                }
            }
        }
        for seeds in [0b001, 0b110] {
            let initial: Vec<_> = (0..N).filter(|i| seeds & (1 << i) != 0).collect();
            let model = Model {
                constants: vec![],
                variables: vec![sort()],
                facts: vec![],
                init: Expr::Or(initial.iter().map(|&i| is(Read::Current(0), i)).collect()),
                actions: vec![Action {
                    name: "step".into(),
                    parameters: vec![],
                    step: Step::Relation(Expr::Or(transitions.clone())),
                }],
            }
            .check()
            .unwrap();
            if seeds == 1 {
                for a in 0..N {
                    let source = vec![Value::Atom("Node".into(), a)];
                    let edges = model.successors(&source, None).unwrap();
                    assert_eq!(edges.stutter, source);
                    let expected: Vec<_> = (0..N)
                        .filter(|b| mask & (1 << (N * a + b)) != 0)
                        .map(|b| vec![Value::Atom("Node".into(), b)])
                        .collect();
                    assert_eq!(
                        edges
                            .named
                            .iter()
                            .map(|edge| edge.target.clone())
                            .collect::<Vec<_>>(),
                        expected
                    );
                    for edge in edges.named {
                        assert_eq!(edge.name.as_ref(), "step");
                        assert_eq!(model.allows(&source, &edge), Ok(true));
                    }
                }
            }
            let expected =
                (0..N).map(|target| initial.iter().map(|&i| distance[i][target]).min().unwrap());
            for (target, expected) in expected.enumerate() {
                let report = model.run(&Query::Reachable(is(Read::Current(0), target)), None);
                match report.verdict {
                    Verdict::Unreachable => assert_eq!(
                        expected, UNREACHABLE,
                        "graph={mask} seeds={seeds} target={target}"
                    ),
                    Verdict::Found(witness) => {
                        assert_eq!(
                            witness.edges.len(),
                            expected,
                            "graph={mask} seeds={seeds} target={target}"
                        );
                        let model_workbench_core::ValueRef::Atom(name, start) =
                            witness.initial[0].kind()
                        else {
                            panic!("wrong initial type")
                        };
                        assert_eq!(name.as_ref(), "Node");
                        assert!(initial.contains(&start));
                        let mut current = start;
                        for edge in witness.edges {
                            let model_workbench_core::ValueRef::Atom(name, end) =
                                edge.target[0].kind()
                            else {
                                panic!("wrong target type")
                            };
                            assert_eq!(name.as_ref(), "Node");
                            assert_ne!(mask & (1 << (N * current + end)), 0);
                            current = end;
                        }
                        assert_eq!(current, target);
                    }
                    other => panic!(
                        "unexpected {other:?} for graph={mask} seeds={seeds} target={target}"
                    ),
                }
            }
        }
    }
}
