use model_workbench_core::*;

fn bit(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn read(axis: Read) -> Expr {
    Expr::Read(axis)
}

fn eq(left: Expr, right: Expr) -> Expr {
    Expr::Eq(Box::new(left), Box::new(right))
}

fn graph(edges: u8, initial: bool) -> CheckedModel {
    let relation = Expr::Or(
        (0..4)
            .filter(|edge| edges & (1 << edge) != 0)
            .map(|edge| {
                Expr::And(vec![
                    eq(read(Read::Current(0)), bit(edge & 2 != 0)),
                    eq(read(Read::Next(0)), bit(edge & 1 != 0)),
                ])
            })
            .collect(),
    );
    Model {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: eq(read(Read::Current(0)), bit(initial)),
        actions: vec![Action {
            name: "step".into(),
            parameters: vec![],
            step: Step::Relation(relation),
        }],
    }
    .check()
    .unwrap()
}

#[test]
fn monotonicity_agrees_with_all_two_state_graphs_and_replays_the_bad_edge() {
    let expression = Expr::Or(vec![
        Expr::Not(Box::new(read(Read::Current(0)))),
        read(Read::Next(0)),
    ]);
    let query = Query::TransitionInvariant(expression.clone());
    for edges in 0..16 {
        for initial in [false, true] {
            let backwards_reachable = edges & 0b0100 != 0 && (initial || edges & 0b0010 != 0);
            let mut model = graph(edges, initial);
            assert!(
                model
                    .check_query(&Query::Invariant(expression.clone()))
                    .is_err()
            );
            for mode in [ExecutionMode::Auto, ExecutionMode::Enumerate] {
                model.set_execution(mode);
                let report = model.run(&query, None);
                if backwards_reachable {
                    let Verdict::Violation(witness) = &report.verdict else {
                        panic!("missing backward edge for {edges:04b}, initial {initial}");
                    };
                    assert_eq!(witness.edges.last().unwrap().target, [Value::Bool(false)]);
                    assert!(model.validate_witness(&query, witness, None).0.is_ok());
                    let mut prefix = witness.clone();
                    prefix.edges.pop();
                    assert_eq!(
                        model.validate_witness(&query, &prefix, None).0,
                        Err(ReplayError::BadEndpoint)
                    );
                } else {
                    assert_eq!(report.verdict, Verdict::Holds);
                }
                assert_eq!(
                    model.run(&query, Some(report.stats.work - 1)).verdict,
                    Verdict::Cutoff
                );
                assert_eq!(
                    model.run(&query, Some(report.stats.work)).verdict,
                    report.verdict
                );
            }
        }
    }
}

#[test]
fn only_named_self_loops_are_checked() {
    let change = Query::TransitionInvariant(Expr::Not(Box::new(eq(
        read(Read::Current(0)),
        read(Read::Next(0)),
    ))));
    let disabled = graph(0, false);
    assert_eq!(disabled.run(&change, None).verdict, Verdict::Holds);
    let enabled = graph(1, false);
    let Verdict::Violation(witness) = enabled.run(&change, None).verdict else {
        panic!("a named self-loop must violate the change requirement");
    };
    assert_eq!(witness.edges.len(), 1);
    assert_eq!(witness.edges[0].target, witness.initial);
    assert!(enabled.validate_witness(&change, &witness, None).0.is_ok());
}
