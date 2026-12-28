use super::*;

fn model(count: usize, rows: Vec<(Expr, usize, Expr)>) -> CheckedModel {
    Model {
        constants: vec![],
        variables: vec![Sort::Bool; count],
        facts: vec![],
        init: boolean(true),
        actions: rows
            .into_iter()
            .enumerate()
            .map(|(index, (guard, slot, rhs))| Action {
                name: format!("step{index}").into(),
                parameters: vec![],
                step: Step::Update {
                    guard,
                    writes: vec![(slot, rhs)],
                },
            })
            .collect(),
    }
    .check()
    .unwrap()
}

#[test]
fn audit_closes_backwards_through_guards_writes_and_eager_arguments() {
    let checked = model(
        6,
        vec![
            (current(4), 2, boolean(true)),
            (boolean(true), 1, current(2)),
            (
                current(3),
                0,
                Expr::Call(vec![current(1)], std::sync::Arc::new(boolean(true))),
            ),
        ],
    );
    let query = Query::Invariant(current(0));
    let (audit, work) = checked.audit_safety_reads(&query, 1000).unwrap();
    let audit = audit.unwrap();
    assert_eq!(audit.property_slots, BTreeSet::from([0]));
    assert_eq!(audit.transition_closure, BTreeSet::from([0, 1, 2, 3, 4]));
    assert_eq!(
        checked.audit_safety_reads(&query, work - 1),
        Err(Diagnostic::WorkLimit)
    );
    for allowance in [work, work + 1] {
        assert_eq!(
            checked.audit_safety_reads(&query, allowance),
            Ok((Some(audit.clone()), work))
        );
    }
    assert_eq!(
        checked.audit_safety_reads(&Query::Reachable(current(0)), 0),
        Ok((None, 0))
    );
}

proptest::proptest! {
    #[test]
    fn audit_matches_independent_dependency_paths(
        rows in proptest::collection::vec((0usize..4, 0usize..4, 0usize..4), 0..7),
        observed in 0usize..4,
    ) {
        let model = model(4, rows.iter().map(|&(write, guard, rhs)| {
            (current(guard), write, current(rhs))
        }).collect());
        let (actual, _) = model.audit_safety_reads(&Query::Invariant(current(observed)), 1000).unwrap();
        // Boolean adjacency power via Floyd–Warshall. The oracle does not
        // use the audit's retained-slot work queue or typed expression walk.
        let mut paths = [[false; 4]; 4];
        for (slot, row) in paths.iter_mut().enumerate() {
            row[slot] = true;
        }
        for (write, guard, rhs) in rows {
            paths[write][guard] = true;
            paths[write][rhs] = true;
        }
        for intermediate in 0..4 {
            let onward = paths[intermediate];
            for source in &mut paths {
                if source[intermediate] {
                    for (reachable, through_intermediate) in source.iter_mut().zip(onward) {
                        *reachable |= through_intermediate;
                    }
                }
            }
        }
        let expected: BTreeSet<_> = paths[observed].iter().enumerate()
            .filter_map(|(slot, reachable)| reachable.then_some(slot)).collect();
        proptest::prop_assert_eq!(actual.unwrap().transition_closure, expected);
    }
}

#[test]
fn simultaneous_writes_keep_each_rhs_separate() {
    let mut source = Model {
        constants: vec![],
        variables: vec![Sort::Bool; 5],
        facts: vec![],
        init: boolean(true),
        actions: vec![Action {
            name: "step".into(),
            parameters: vec![],
            step: Step::Update {
                guard: current(4),
                writes: vec![(0, current(2)), (1, current(3))],
            },
        }],
    };
    let checked = source.clone().check().unwrap();
    let query = Query::Invariant(current(0));
    let (audit, _) = checked.audit_safety_reads(&query, 1000).unwrap();
    assert_eq!(audit.unwrap().transition_closure, BTreeSet::from([0, 2, 4]));
    assert_eq!(
        checked.audit_safety_reads(&Query::Invariant(next(0)), 1000),
        Err(Diagnostic::InvalidRead)
    );

    source.actions[0].step = Step::Relation(boolean(true));
    let (audit, _) = source
        .check()
        .unwrap()
        .audit_safety_reads(&query, 1000)
        .unwrap();
    assert!(audit.is_none());
}
