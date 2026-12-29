use std::collections::BTreeSet;
use std::sync::Arc;

use model_workbench_core::{
    Action, ActionInfluence, Diagnostic, Expr, Query, Read, Sort, Step, Template, Value,
};

fn current(slot: usize) -> Expr {
    Expr::Read(Read::Current(slot))
}

fn truth() -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(true))
}

fn update(name: &str, slot: usize, guard: Expr, rhs: Expr) -> Action {
    Action {
        name: name.into(),
        parameters: vec![],
        step: Step::Update {
            guard,
            writes: vec![(slot, rhs)],
        },
    }
}

#[test]
fn traces_guards_eager_helper_inputs_and_all_writers_backwards() {
    let constant = Expr::Read(Read::Constant(0));
    let helper = Expr::Call(
        vec![current(2)],
        Arc::new(Expr::And(vec![current(3), constant.clone()])),
    );
    let model = Template {
        constants: vec![(Sort::Bool, None)],
        variables: vec![Sort::Bool; 7],
        facts: vec![constant.clone()],
        init: Expr::Eq(Box::new(current(5)), Box::new(constant)),
        actions: vec![
            update("final", 0, current(1), helper),
            update("middle", 1, truth(), current(4)),
            update("alternative", 0, truth(), current(5)),
            update("unrelated", 6, current(5), truth()),
        ],
    }
    .check()
    .unwrap();
    let query = Query::Invariant(current(0));
    let (report, work) = model.inspect_property_influence(&query, u64::MAX);
    let report = report.unwrap();
    assert_eq!(report.property.current, BTreeSet::from([0]));
    assert_eq!(report.upstream_state, BTreeSet::from([0, 1, 2, 3, 4, 5]));
    assert_eq!(report.initializer.current, BTreeSet::from([5]));
    assert_eq!(report.initializer.constants, BTreeSet::from([0]));
    assert_eq!(report.facts[0].constants, BTreeSet::from([0]));
    assert_eq!(report.actions.len(), 3);
    let ActionInfluence::Update {
        action,
        guard,
        writes,
    } = &report.actions[0]
    else {
        panic!("expected a deterministic update");
    };
    assert_eq!(*action, 0);
    assert_eq!(guard.current, BTreeSet::from([1]));
    assert_eq!(writes[0].0, 0);
    assert_eq!(writes[0].1.current, BTreeSet::from([2, 3]));
    assert_eq!(writes[0].1.constants, BTreeSet::from([0]));
    for limit in [0, work / 2, work - 1] {
        let (interrupted, used) = model.inspect_property_influence(&query, limit);
        assert_eq!(interrupted, Err(Diagnostic::WorkLimit));
        assert!(used <= limit);
    }
    for limit in [work, work + 1] {
        let (checked, used) = model.inspect_property_influence(&query, limit);
        assert_eq!(checked.unwrap(), report);
        assert_eq!(used, work);
    }
}

#[test]
fn edge_inspection_preserves_next_reads_and_includes_guards_without_writes() {
    let model = Template {
        constants: vec![],
        variables: vec![Sort::Bool; 4],
        facts: vec![],
        init: truth(),
        actions: vec![
            Action {
                name: "stutter".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: current(1),
                    writes: vec![],
                },
            },
            Action {
                name: "relation".into(),
                parameters: vec![],
                step: Step::Relation(Expr::Eq(
                    Box::new(current(2)),
                    Box::new(Expr::Read(Read::Next(3))),
                )),
            },
        ],
    }
    .check()
    .unwrap();
    let query = Query::TransitionInvariant(Expr::Read(Read::Next(0)));
    let (report, _) = model.inspect_property_influence(&query, 10_000);
    let report = report.unwrap();
    assert!(report.property.current.is_empty());
    assert_eq!(report.property.next, BTreeSet::from([0]));
    assert_eq!(report.upstream_state, BTreeSet::from([0, 1, 2, 3]));
    assert!(
        matches!(&report.actions[0], ActionInfluence::Update { guard, writes, .. }
        if guard.current == BTreeSet::from([1]) && writes.is_empty())
    );
    assert!(
        matches!(&report.actions[1], ActionInfluence::Relation { predicate, .. }
        if predicate.current == BTreeSet::from([2]) && predicate.next == BTreeSet::from([3]))
    );
}

proptest::proptest! {
    #[test]
    fn closure_matches_an_independent_finite_graph(
        writes in proptest::collection::vec(proptest::prelude::any::<(usize, usize, usize)>(), 0..12),
        root in 0usize..5,
    ) {
        const SLOTS: usize = 5;
        let mut connected = [[false; SLOTS]; SLOTS];
        for (i, row) in connected.iter_mut().enumerate() {
            row[i] = true;
        }
        let mut actions = Vec::new();
        for (i, (written, guard, input)) in writes.into_iter().enumerate() {
            let (written, guard, input) = (written % SLOTS, guard % SLOTS, input % SLOTS);
            connected[written][guard] = true;
            connected[written][input] = true;
            actions.push(update(&format!("a{i}"), written, current(guard), current(input)));
        }
        for pivot in 0..SLOTS {
            let closure = connected[pivot];
            for row in &mut connected {
                if row[pivot] {
                    for (known, reachable) in row.iter_mut().zip(closure) {
                        *known |= reachable;
                    }
                }
            }
        }
        let template = Template {
            constants: vec![], variables: vec![Sort::Bool; SLOTS],
            facts: vec![], init: truth(), actions,
        }.check().unwrap();
        let (actual, _) = template.inspect_property_influence(&Query::Invariant(current(root)), 10_000);
        let expected = connected[root].into_iter().enumerate()
            .filter_map(|(slot, selected)| selected.then_some(slot)).collect::<BTreeSet<_>>();
        proptest::prop_assert_eq!(actual.unwrap().upstream_state, expected);
    }
}

#[test]
fn a_simultaneous_sibling_write_is_not_an_input_to_the_selected_slot() {
    let model = Template {
        constants: vec![],
        variables: vec![Sort::Bool; 5],
        facts: vec![],
        init: current(1),
        actions: vec![Action {
            name: "paired".into(),
            parameters: vec![],
            step: Step::Update {
                guard: current(4),
                writes: vec![(0, current(2)), (1, current(3))],
            },
        }],
    }
    .check()
    .unwrap();
    let (report, _) = model.inspect_property_influence(&Query::Invariant(current(0)), 4_000);
    let report = report.unwrap();
    assert_eq!(report.upstream_state, BTreeSet::from([0, 2, 4]));
    assert_eq!(report.initializer.current, BTreeSet::from([1]));
    let [ActionInfluence::Update { writes, .. }] = report.actions.as_slice() else {
        panic!("expected one deterministic update");
    };
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, 0);

    let invalid = Query::Invariant(Expr::Read(Read::Next(0)));
    assert_eq!(
        model.inspect_property_influence(&invalid, 4_000).0,
        Err(Diagnostic::InvalidRead)
    );
}

#[cfg(feature = "branch-observation-study")]
#[test]
fn observation_wrappers_respect_inspection_depth_and_work() {
    let model = Template {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: truth(),
        actions: vec![],
    }
    .check()
    .unwrap();
    let wrap = |depth| {
        (0..depth).fold(current(0), |expr, _| {
            Expr::ObserveCondition(0, Box::new(expr))
        })
    };
    assert_eq!(
        model.inspect_property_influence(&Query::Invariant(wrap(64)), 1_000),
        (Err(Diagnostic::WorkLimit), 64),
    );
    assert_eq!(
        model.inspect_property_influence(&Query::Invariant(wrap(16)), 0),
        (Err(Diagnostic::WorkLimit), 0),
    );
    let (complete, work) = model.inspect_property_influence(&Query::Invariant(wrap(16)), 1_000);
    assert_eq!(complete.unwrap().upstream_state, BTreeSet::from([0]));
    assert!(work > 16);
    let shared = Arc::new(wrap(33));
    let shallow = Expr::Call(vec![], Arc::clone(&shared));
    let deep = (0..33).fold(Expr::Call(vec![], shared), |expr, _| {
        Expr::ObserveCondition(0, Box::new(expr))
    });
    for arguments in [vec![shallow.clone(), deep.clone()], vec![deep, shallow]] {
        let query = Query::Invariant(Expr::And(arguments));
        assert_eq!(
            model.inspect_property_influence(&query, 1_000).0,
            Err(Diagnostic::WorkLimit)
        );
    }
}
