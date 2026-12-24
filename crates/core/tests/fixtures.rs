use std::collections::BTreeSet;

use model_workbench_core::{
    Action, CheckedModel, Expr as E, Model, Query, Read, Sort, State, Step, Value as V, Verdict,
    Witness,
};

fn atom(name: &'static str, size: usize) -> Sort {
    Sort::Atom {
        name: name.into(),
        size,
    }
}
fn lit(sort: &Sort, value: V) -> E {
    E::Literal(sort.clone(), value)
}
fn symbol(sort: &Sort, index: usize) -> E {
    let Sort::Atom { name, .. } = sort else {
        panic!("expected atom")
    };
    lit(sort, V::Atom(name.clone(), index))
}
fn b(value: bool) -> E {
    lit(&Sort::Bool, V::Bool(value))
}
fn cur(i: usize) -> E {
    E::Read(Read::Current(i))
}
fn next(i: usize) -> E {
    E::Read(Read::Next(i))
}
fn arg(i: usize) -> E {
    E::Read(Read::Binding(i))
}
fn eq(a: E, b: E) -> E {
    E::Eq(Box::new(a), Box::new(b))
}
fn not(a: E) -> E {
    E::Not(Box::new(a))
}
fn get(a: E, b: E) -> E {
    E::Get(Box::new(a), Box::new(b))
}
fn put(a: E, b: E, c: E) -> E {
    E::Put(Box::new(a), Box::new(b), Box::new(c))
}
fn choose(a: E, b: E, c: E) -> E {
    E::If(Box::new(a), Box::new(b), Box::new(c))
}
fn all(sort: &Sort, a: E) -> E {
    E::All(sort.clone(), Box::new(a))
}
fn map(keys: &Sort, values: &Sort) -> Sort {
    Sort::Map(Box::new(keys.clone()), Box::new(values.clone()))
}
fn update(name: &'static str, param: &Sort, guard: E, writes: Vec<(usize, E)>) -> Action {
    Action {
        name: name.into(),
        parameters: vec![param.clone()],
        step: Step::Update { guard, writes },
    }
}
fn check_edges(model: &CheckedModel, witness: &Witness) {
    let mut source = &witness.initial;
    for edge in &witness.edges {
        assert_eq!(model.allows(source, edge), Ok(true));
        source = &edge.target;
    }
}

#[test]
fn lock_matches_full_graph() {
    let client = atom("Client", 2);
    let phase = atom("Phase", 3);
    let at = |i| get(cur(0), arg(i));
    let free = |i| all(&client, not(eq(at(i), symbol(&phase, 2))));
    let model = Model {
        constants: vec![],
        variables: vec![map(&client, &phase)],
        facts: vec![],
        init: all(&client, eq(at(0), symbol(&phase, 0))),
        actions: vec![
            update(
                "request",
                &client,
                eq(at(0), symbol(&phase, 0)),
                vec![(0, put(cur(0), arg(0), symbol(&phase, 1)))],
            ),
            Action {
                name: "acquire".into(),
                parameters: vec![client.clone()],
                step: Step::Relation(E::And(vec![
                    eq(at(0), symbol(&phase, 1)),
                    free(1),
                    eq(next(0), put(cur(0), arg(0), symbol(&phase, 2))),
                ])),
            },
            update(
                "release",
                &client,
                eq(at(0), symbol(&phase, 2)),
                vec![(0, put(cur(0), arg(0), symbol(&phase, 0)))],
            ),
        ],
    }
    .check()
    .unwrap();
    // Both scenario fairness assumptions use this same ordinary state graph.
    let critical = |i| eq(at(i), symbol(&phase, 2));
    let query = Query::Invariant(all(
        &client,
        all(
            &client,
            E::Or(vec![not(critical(0)), not(critical(1)), eq(arg(0), arg(1))]),
        ),
    ));
    let report = model.run(&query, None);
    assert_eq!(report.verdict, Verdict::Holds);
    assert_eq!(report.stats.states, 8);
    let expected: BTreeSet<State> = [
        (0, 0),
        (0, 1),
        (0, 2),
        (1, 0),
        (1, 1),
        (1, 2),
        (2, 0),
        (2, 1),
    ]
    .into_iter()
    .map(|(a, b)| {
        vec![V::Map(
            [
                (V::Atom("Client".into(), 0), V::Atom("Phase".into(), a)),
                (V::Atom("Client".into(), 1), V::Atom("Phase".into(), b)),
            ]
            .into(),
        )]
    })
    .collect();
    assert_eq!(report.states.into_iter().collect::<BTreeSet<_>>(), expected);
    let both = Query::Reachable(all(&client, eq(at(0), symbol(&phase, 1))));
    let Verdict::Found(witness) = model.run(&both, None).verdict else {
        panic!("both waiting must be reachable")
    };
    assert_eq!(
        witness
            .edges
            .iter()
            .map(|edge| edge.name.as_ref())
            .collect::<Vec<_>>(),
        ["request", "request"]
    );
    check_edges(&model, &witness);
    for query in [query, Query::Reachable(b(false))] {
        let limit = model.run(&query, None).stats.work - 1;
        let partial = model.run(&query, Some(limit));
        assert_eq!(partial.verdict, Verdict::Cutoff);
        assert_eq!(partial.stats.work, limit);
        assert!(partial.stats.states > 0);
    }
}

fn rollback(fifo: bool) -> (CheckedModel, E) {
    let device = atom("Device", 1);
    let release = atom("Release", 2);
    let id = atom("MessageId", 2);
    let set = Sort::Set(Box::new(id.clone()));
    let seq = Sort::Seq(Box::new(id.clone()), 2);
    let installed = map(&device, &release);
    let empty = lit(&seq, V::Seq(vec![]));
    let target = || E::Read(Read::Constant(0));
    let upgrade = || symbol(&id, 0);
    let payload = || {
        E::Record(vec![
            target(),
            choose(
                eq(arg(0), upgrade()),
                symbol(&release, 1),
                symbol(&release, 0),
            ),
        ])
    };
    let apply = |index| {
        put(
            cur(index),
            E::Field(Box::new(payload()), 0),
            E::Field(Box::new(payload()), 1),
        )
    };
    let contains = |collection, value| E::Contains(Box::new(collection), Box::new(value));
    let published = |ids: &[usize]| {
        lit(
            &set,
            V::Set(
                ids.iter()
                    .map(|n| V::Atom("MessageId".into(), *n))
                    .collect(),
            ),
        )
    };
    let v1 = || {
        lit(
            &installed,
            V::Map([(V::Atom("Device".into(), 0), V::Atom("Release".into(), 0))].into()),
        )
    };
    let quiescent = E::And(vec![
        eq(cur(0), published(&[0, 1])),
        eq(cur(1), empty.clone()),
    ]);
    let model = Model {
        constants: vec![
            (device, V::Atom("Device".into(), 0)),
            (Sort::Bool, V::Bool(fifo)),
        ],
        variables: vec![set.clone(), seq, installed.clone(), installed.clone()],
        facts: vec![],
        init: E::And(vec![
            eq(cur(0), published(&[])),
            eq(cur(1), empty.clone()),
            eq(cur(2), v1()),
            eq(cur(3), v1()),
        ]),
        actions: vec![
            update(
                "publish",
                &id,
                E::And(vec![
                    not(contains(cur(0), arg(0))),
                    E::Or(vec![eq(arg(0), upgrade()), contains(cur(0), upgrade())]),
                    E::Less(
                        Box::new(E::Length(Box::new(cur(1)))),
                        Box::new(lit(&Sort::Nat, V::Nat(2))),
                    ),
                ]),
                vec![
                    (0, E::Insert(Box::new(cur(0)), Box::new(arg(0)))),
                    (1, E::Append(Box::new(cur(1)), Box::new(arg(0)), 2)),
                    (2, apply(2)),
                ],
            ),
            update(
                "deliver",
                &id,
                choose(
                    eq(cur(1), empty),
                    b(false),
                    choose(
                        E::Read(Read::Constant(1)),
                        eq(E::Head(Box::new(cur(1))), arg(0)),
                        contains(cur(1), arg(0)),
                    ),
                ),
                vec![
                    (1, E::RemoveFirst(Box::new(cur(1)), Box::new(arg(0)))),
                    (3, apply(3)),
                ],
            ),
        ],
    }
    .check()
    .unwrap();
    (model, quiescent)
}

fn rollback_state(published: &[usize], queue: &[usize], intent: usize, running: usize) -> State {
    let ids = |ids: &[usize]| {
        ids.iter()
            .map(|i| V::Atom("MessageId".into(), *i))
            .collect::<Vec<_>>()
    };
    let release = |v| V::Map([(V::Atom("Device".into(), 0), V::Atom("Release".into(), v))].into());
    vec![
        V::Set(ids(published).into_iter().collect()),
        V::Seq(ids(queue)),
        release(intent),
        release(running),
    ]
}

#[test]
fn rollback_delivery_policies() {
    for fifo in [true, false] {
        let (model, quiescent) = rollback(fifo);
        let report = model.run(
            &Query::Invariant(E::Or(vec![not(quiescent.clone()), eq(cur(2), cur(3))])),
            None,
        );
        let Verdict::Found(completion) = model.run(&Query::Reachable(quiescent), None).verdict
        else {
            panic!("quiescence must be reachable")
        };
        assert_eq!(completion.edges.len(), 4);
        check_edges(&model, &completion);
        if fifo {
            assert_eq!(report.verdict, Verdict::Holds);
            let expected = [
                rollback_state(&[], &[], 0, 0),
                rollback_state(&[0], &[0], 1, 0),
                rollback_state(&[0], &[], 1, 1),
                rollback_state(&[0, 1], &[0, 1], 0, 0),
                rollback_state(&[0, 1], &[1], 0, 1),
                rollback_state(&[0, 1], &[], 0, 0),
            ];
            assert_eq!(report.stats.states, 6);
            assert_eq!(
                report.states.into_iter().collect::<BTreeSet<_>>(),
                expected.into()
            );
        } else {
            let Verdict::Violation(witness) = report.verdict else {
                panic!("expected stale release")
            };
            assert_eq!(
                witness
                    .edges
                    .iter()
                    .map(|e| (e.name.as_ref(), e.bindings[0].clone()))
                    .collect::<Vec<_>>(),
                [
                    ("publish", V::Atom("MessageId".into(), 0)),
                    ("publish", V::Atom("MessageId".into(), 1)),
                    ("deliver", V::Atom("MessageId".into(), 1)),
                    ("deliver", V::Atom("MessageId".into(), 0)),
                ]
            );
            assert_eq!(
                witness.edges.last().unwrap().target,
                rollback_state(&[0, 1], &[], 0, 1)
            );
            check_edges(&model, &witness);
        }
    }
}

fn booleans(init: E, actions: Vec<Action>) -> Model {
    Model {
        constants: vec![],
        variables: vec![Sort::Bool, Sort::Bool],
        facts: vec![],
        init,
        actions,
    }
}

#[test]
fn frames_and_named_edges() {
    let swap = Step::Update {
        guard: b(true),
        writes: vec![(0, cur(1)), (1, cur(0))],
    };
    let model = booleans(
        b(true),
        vec![
            Action {
                name: "swap".into(),
                parameters: vec![],
                step: swap.clone(),
            },
            Action {
                name: "also_swap".into(),
                parameters: vec![],
                step: swap,
            },
            Action {
                name: "free_second".into(),
                parameters: vec![],
                step: Step::Relation(eq(next(0), cur(1))),
            },
        ],
    )
    .check()
    .unwrap();
    let source = vec![V::Bool(false), V::Bool(true)];
    let targets = model.successors(&source, None).unwrap();
    assert_eq!(targets.stutter, source);
    assert_eq!(
        targets
            .named
            .iter()
            .map(|e| e.name.as_ref())
            .collect::<Vec<_>>(),
        ["swap", "also_swap", "free_second", "free_second"]
    );
    assert_eq!(targets.named[0].target, [V::Bool(true), V::Bool(false)]);
    assert_eq!(targets.named[0].target, targets.named[1].target);
    assert_eq!(targets.named[2].target, [V::Bool(true), V::Bool(false)]);
    assert_eq!(targets.named[3].target, [V::Bool(true), V::Bool(true)]);
    for edge in targets.named {
        assert_eq!(model.allows(&source, &edge), Ok(true));
    }
}

#[test]
fn early_outcomes_have_distinct_evidence() {
    let query = Query::Reachable(b(false));
    let model = booleans(b(false), vec![]).check().unwrap();
    assert_eq!(model.run(&query, Some(3)).verdict, Verdict::Cutoff);
    assert_eq!(model.run(&query, None).verdict, Verdict::NoInitialState);
    let make = |enabled| {
        let empty = lit(&Sort::Seq(Box::new(Sort::Bool), 0), V::Seq(vec![]));
        booleans(
            b(true),
            vec![Action {
                name: "try_head".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: b(enabled),
                    writes: vec![(0, E::Head(Box::new(empty)))],
                },
            }],
        )
        .check()
        .unwrap()
    };
    assert_eq!(make(false).run(&query, None).verdict, Verdict::Unreachable);
    assert_eq!(
        make(true).run(&query, None).verdict,
        Verdict::EvaluationError(model_workbench_core::Diagnostic::EmptyHead)
    );
    let mut model = booleans(b(true), vec![]);
    model.variables = vec![Sort::Set(Box::new(atom("Large", usize::BITS as usize)))];
    assert_eq!(
        model.check().unwrap_err(),
        model_workbench_core::Diagnostic::Domain(
            model_workbench_core::DomainError::CardinalityOverflow
        )
    );
    let invalid_fact = Model {
        facts: vec![cur(0)],
        ..booleans(b(true), vec![])
    };
    assert_eq!(
        invalid_fact.check().unwrap_err(),
        model_workbench_core::Diagnostic::InvalidRead
    );
}

#[test]
fn quantified_work_shares_the_search_budget() {
    let model = Model {
        constants: vec![],
        variables: vec![],
        facts: vec![],
        init: b(true),
        actions: vec![],
    }
    .check()
    .unwrap();
    let query = Query::Invariant(all(&atom("Item", 8), b(true)));
    let cutoff = model.run(&query, Some(8));
    assert_eq!(cutoff.verdict, Verdict::Cutoff);
    assert_eq!(cutoff.stats.work, 8);
    let complete = model.run(&query, None);
    assert_eq!(complete.verdict, Verdict::Holds);
    assert_eq!(
        model.run(&query, Some(complete.stats.work)).verdict,
        Verdict::Holds
    );
}
