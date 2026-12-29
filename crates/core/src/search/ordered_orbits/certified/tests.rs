use super::super::OrderedEquivariance;
use super::*;
use crate::{Action, Model, Read};

fn atom(size: usize) -> Sort {
    Sort::Atom {
        name: "Worker".into(),
        size,
    }
}

fn queue() -> Expr {
    Expr::Read(Read::Current(0))
}

fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn equals(lhs: Expr, rhs: Expr) -> Expr {
    Expr::Eq(Box::new(lhs), Box::new(rhs))
}

fn sequence(size: usize, entries: Vec<Expr>) -> Expr {
    Expr::MakeSeq(atom(size), 2, entries)
}

fn model(size: usize, fixed: Option<Value>) -> CheckedModel {
    let worker = atom(size);
    Model {
        constants: fixed
            .into_iter()
            .map(|value| (worker.clone(), value))
            .collect(),
        variables: vec![Sort::Seq(Box::new(worker.clone()), 2)],
        facts: vec![],
        init: equals(queue(), sequence(size, vec![])),
        actions: vec![Action {
            name: "offer_pair".into(),
            parameters: vec![worker.clone(), worker],
            step: Step::Update {
                guard: equals(queue(), sequence(size, vec![])),
                writes: vec![(
                    0,
                    sequence(
                        size,
                        vec![Expr::Read(Read::Binding(0)), Expr::Read(Read::Binding(1))],
                    ),
                )],
            },
        }],
    }
    .check()
    .unwrap()
}

fn study(model: &CheckedModel, query: &Query, classes: &[u8], work: u64) -> ProjectionReport {
    model.study_certified_ordered_safety(
        query,
        &[OrderedAtomPartition {
            sort: "Worker",
            classes,
        }],
        work,
    )
}

proptest::proptest! {
    #[test]
    fn certified_representatives_match_the_reference_graph_audit(
        width in 2usize..5,
        split in 1usize..5,
    ) {
        let model = model(width, None);
        let split = split.min(width);
        let classes = (0..width).map(|index| u8::from(index >= split)).collect::<Vec<_>>();
        let query = Query::Invariant(boolean(true));
        let full = model.run(&query, Some(100_000));
        let reduced = study(&model, &query, &classes, 100_000);
        // The queue is empty or has an ordered pair. Each nonempty class
        // contributes an equal pair and, if populated, a distinct pair.
        // A pair drawn from two classes appears in both orders.
        let other = width - split;
        let expected = 2 + usize::from(split > 1)
            + if other == 0 { 0 } else { 3 + usize::from(other > 1) };
        proptest::prop_assert_eq!(full.stats.states, 1 + width * width);
        proptest::prop_assert_eq!(reduced.stats.states, expected);
        proptest::prop_assert_eq!(reduced.stats.named_edges, full.stats.named_edges);
        proptest::prop_assert_eq!(reduced.outcome, ProjectionOutcome::Checked(full.verdict));
        let partition = OrderedAtomPartition { sort: "Worker", classes: &classes };
        let audited = model.study_ordered_equivariance(
            &query, &[partition], &Meter::new(Some(100_000)),
        );
        let generators = width - if other == 0 { 1 } else { 2 };
        proptest::prop_assert_eq!(audited, Ok(OrderedEquivariance::Agrees {
            states: 1 + width * width, generators
        }));
    }
}

#[test]
fn only_complete_replay_returns_a_concrete_failure() {
    let model = model(2, None);
    let reference = Expr::Read(Read::Binding(0));
    let duplicate = equals(queue(), sequence(2, vec![reference.clone(), reference]));
    let query = Query::Invariant(Expr::Or(vec![
        equals(queue(), sequence(2, vec![])),
        Expr::Any(atom(2), Box::new(duplicate)),
    ]));
    let reduced = study(&model, &query, &[0, 0], 100_000);
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &reduced.outcome else {
        panic!("{reduced:?}");
    };
    assert_eq!(witness.edges.len(), 1);
    assert!(model.validate_witness(&query, witness, None).0.is_ok());
    let exact = reduced.stats.work;
    let stopped = study(&model, &query, &[0, 0], exact - 1);
    assert_eq!(stopped.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
    assert_eq!(stopped.cutoff, Some(ProjectionCutoff::Replay));
    for limit in [exact, exact + 1] {
        let verified = study(&model, &query, &[0, 0], limit);
        assert_eq!(verified.outcome, reduced.outcome);
        assert_eq!(verified.stats, reduced.stats);
    }
}

#[test]
fn moving_a_fixed_identity_or_using_unproven_partial_evaluation_is_unsupported() {
    let pinned = Value::Atom("Worker".into(), 0);
    let model_with_binding = model(3, Some(pinned.clone()));
    let query = Query::Invariant(boolean(true));
    assert_eq!(
        study(&model_with_binding, &query, &[0, 0, 0], 100_000).outcome,
        ProjectionOutcome::Unsupported
    );
    assert_eq!(
        study(&model_with_binding, &query, &[0, 1, 1], 100_000).outcome,
        ProjectionOutcome::Checked(Verdict::Holds)
    );
    let model = model(3, None);
    let element = Expr::Literal(atom(3), pinned);
    let property = Expr::Not(Box::new(equals(
        queue(),
        sequence(3, vec![element.clone(), element]),
    )));
    assert_eq!(
        study(&model, &Query::Invariant(property), &[0, 0, 0], 100_000).outcome,
        ProjectionOutcome::Unsupported
    );
    let partial = Expr::Head(Box::new(queue()));
    let query = Query::Invariant(equals(partial.clone(), partial));
    assert_eq!(
        study(&model, &query, &[0, 0, 0], 100_000).outcome,
        ProjectionOutcome::Unsupported
    );
}

#[test]
fn guarded_append_uses_spare_capacity_only_from_a_required_conjunct() {
    let room = Expr::QueueHasRoom(Box::new(queue()), 2);
    for (guard, certified) in [
        (Expr::And(vec![boolean(true), room.clone()]), true),
        (Expr::Or(vec![boolean(true), room]), false),
    ] {
        let model = Model {
            constants: vec![],
            variables: vec![Sort::Seq(Box::new(atom(2)), 2)],
            facts: vec![],
            init: equals(queue(), sequence(2, vec![])),
            actions: vec![Action {
                name: "append".into(),
                parameters: vec![atom(2)],
                step: Step::Update {
                    guard,
                    writes: vec![(
                        0,
                        Expr::Append(Box::new(queue()), Box::new(Expr::Read(Read::Binding(0))), 2),
                    )],
                },
            }],
        }
        .check()
        .unwrap();
        let query = Query::Invariant(boolean(true));
        let full = model.run(&query, Some(100_000));
        let reduced = study(&model, &query, &[0, 0], 100_000);
        if certified {
            assert_eq!(full.verdict, Verdict::Holds);
            assert_eq!(full.stats.states, 7);
            assert_eq!(reduced.outcome, ProjectionOutcome::Checked(Verdict::Holds));
            assert_eq!(reduced.stats.states, 4);
            let audit = model.study_ordered_equivariance(
                &query,
                &[OrderedAtomPartition {
                    sort: "Worker",
                    classes: &[0, 0],
                }],
                &Meter::new(Some(100_000)),
            );
            assert_eq!(
                audit,
                Ok(OrderedEquivariance::Agrees {
                    states: 7,
                    generators: 1
                })
            );
        } else {
            assert_eq!(
                full.verdict,
                Verdict::EvaluationError(Diagnostic::SequenceFull)
            );
            assert_eq!(reduced.outcome, ProjectionOutcome::Unsupported);
        }
    }
}

#[test]
fn every_interrupted_certificate_reports_a_planning_cutoff() {
    let model = model(2, None);
    let query = Query::Invariant(boolean(true));
    let complete = study(&model, &query, &[0, 0], 100_000);
    assert_eq!(complete.outcome, ProjectionOutcome::Checked(Verdict::Holds));

    let meter = Meter::new(Some(100_000));
    assert_eq!(model.bound().preflight_fixed(&query, &meter), Ok(true));
    let planned = meter.work() + complete.analysis_work;
    for limit in 0..planned {
        let stopped = study(&model, &query, &[0, 0], limit);
        assert_eq!(
            stopped.outcome,
            ProjectionOutcome::Checked(Verdict::Cutoff),
            "limit {limit}"
        );
        assert_eq!(stopped.cutoff, Some(ProjectionCutoff::Planning));
        assert_eq!(stopped.stats.states, 0);
    }
    let stopped = study(&model, &query, &[0, 0], planned);
    assert_eq!(stopped.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
    assert_eq!(stopped.cutoff, Some(ProjectionCutoff::Traversal));
}

#[test]
fn replay_uses_the_actual_binding_after_merging_a_nonterminal_orbit() {
    let worker = atom(2);
    let selected = Expr::Read(Read::Binding(0));
    let done = Expr::Read(Read::Current(1));
    let model = Model {
        constants: vec![],
        variables: vec![Sort::Seq(Box::new(worker.clone()), 2), Sort::Bool],
        facts: vec![],
        init: Expr::And(vec![
            equals(queue(), sequence(2, vec![])),
            Expr::Not(Box::new(done.clone())),
        ]),
        actions: vec![
            Action {
                name: "duplicate".into(),
                parameters: vec![worker.clone()],
                step: Step::Update {
                    guard: equals(queue(), sequence(2, vec![])),
                    writes: vec![(0, sequence(2, vec![selected.clone(), selected.clone()]))],
                },
            },
            Action {
                name: "complete".into(),
                parameters: vec![worker],
                step: Step::Update {
                    guard: equals(queue(), sequence(2, vec![selected.clone(), selected])),
                    writes: vec![(1, boolean(true))],
                },
            },
        ],
    }
    .check()
    .unwrap();
    let query = Query::Invariant(Expr::Not(Box::new(done)));
    let reference = model.run(&query, Some(100_000));
    let reduced = study(&model, &query, &[0, 0], 100_000);
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &reduced.outcome else {
        panic!("{reduced:?}");
    };
    assert_eq!(witness.edges.len(), 2);
    assert_eq!(witness.edges[0].name.as_ref(), "duplicate");
    assert_eq!(witness.edges[1].name.as_ref(), "complete");
    assert_eq!(witness.edges[0].bindings, witness.edges[1].bindings);
    assert!(reduced.stats.states < reference.stats.states);
    assert!(model.validate_witness(&query, witness, None).0.is_ok());
}

#[test]
fn fixed_template_admission_meters_compound_bindings() {
    let model = crate::Template {
        constants: vec![(
            Sort::Seq(Box::new(Sort::Bool), 3),
            Some(Value::Seq(vec![Value::Bool(false); 3])),
        )],
        variables: vec![atom(2)],
        facts: vec![],
        init: boolean(true),
        actions: vec![],
    }
    .check()
    .unwrap();
    let query = Query::Invariant(boolean(true));
    let participant = [OrderedAtomPartition {
        sort: "Worker",
        classes: &[0, 0],
    }];
    for limit in 1..5 {
        let stopped = model.study_fixed_ordered_safety(&query, &participant, limit);
        assert_eq!(stopped.stats.work, limit);
        assert_eq!(stopped.analysis_work, 0);
        assert_eq!(stopped.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
        assert_eq!(stopped.cutoff, Some(ProjectionCutoff::Planning));
    }
    let complete = model.study_fixed_ordered_safety(&query, &participant, 100_000);
    assert_eq!(complete.outcome, ProjectionOutcome::Checked(Verdict::Holds));
    assert_eq!(complete.stats.states, 1);
}

#[test]
fn fixed_lookup_requires_key_and_value_to_rename_together() {
    let worker = atom(3);
    let value = |ordinal| Value::Atom("Worker".into(), ordinal);
    let permutations = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for encoded in 0..27 {
        let outputs = [encoded % 3, encoded / 3 % 3, encoded / 9];
        let routes = Value::Map(
            outputs
                .iter()
                .enumerate()
                .map(|(request, &destination)| (value(request), value(destination)))
                .collect(),
        );
        let sort = Sort::Map(Box::new(worker.clone()), Box::new(worker.clone()));
        let packed = crate::expression::StorageContext::new(crate::StorageMode::Auto)
            .pack(routes.clone(), &sort);
        assert!(packed.has_dense_storage());
        let model = Model {
            constants: vec![(sort.clone(), routes.clone())],
            variables: vec![Sort::Seq(Box::new(worker.clone()), 2)],
            facts: vec![],
            init: equals(queue(), sequence(3, vec![])),
            actions: vec![Action {
                name: "route".into(),
                parameters: vec![worker.clone()],
                step: Step::Update {
                    guard: equals(queue(), sequence(3, vec![])),
                    writes: vec![(
                        0,
                        sequence(
                            3,
                            vec![
                                Expr::Read(Read::Binding(0)),
                                Expr::Get(
                                    Box::new(Expr::Read(Read::Constant(0))),
                                    Box::new(Expr::Read(Read::Binding(0))),
                                ),
                            ],
                        ),
                    )],
                },
            }],
        }
        .check()
        .unwrap();
        let query = Query::Invariant(boolean(true));
        for classes in [[0, 0, 0], [0, 1, 1], [0, 1, 0], [0, 1, 2]] {
            let expected = permutations
                .iter()
                .filter(|p| (0..3).all(|key| classes[key] == classes[p[key]]))
                .all(|p| (0..3).all(|key| outputs[p[key]] == p[outputs[key]]));
            let plan = model
                .template
                .ordered_orbit_plan(
                    &[OrderedAtomPartition {
                        sort: "Worker",
                        classes: &classes,
                    }],
                    &Meter::new(None),
                )
                .unwrap();
            let tree_meter = Meter::new(None);
            let dense_meter = Meter::new(None);
            assert_eq!(
                fixed_literal(&sort, &routes, &plan, &tree_meter),
                fixed_literal(&sort, &packed, &plan, &dense_meter)
            );
            assert_eq!(tree_meter.work(), dense_meter.work());
            let reduced = study(&model, &query, &classes, 100_000);
            assert_eq!(
                reduced.outcome,
                if expected {
                    ProjectionOutcome::Checked(Verdict::Holds)
                } else {
                    ProjectionOutcome::Unsupported
                },
                "routes {outputs:?}, partition {classes:?}",
            );
        }
    }
}
