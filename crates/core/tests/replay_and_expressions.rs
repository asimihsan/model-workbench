use std::sync::Arc;

use model_workbench_core::{
    Action, Diagnostic, DomainError, Edge, Expr as E, Model, Query, Read, ReplayError, Sort, Step,
    Value as V, Verdict, Witness,
};

fn literal(value: bool) -> E {
    E::Literal(Sort::Bool, V::Bool(value))
}

fn query(expr: E) -> Query {
    Query::Reachable(expr)
}

fn model() -> Model {
    Model {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: E::Not(Box::new(E::Read(Read::Current(0)))),
        actions: vec![Action {
            name: "set".into(),
            parameters: vec![Sort::Bool],
            step: Step::Update {
                guard: literal(true),
                writes: vec![(0, E::Read(Read::Binding(0)))],
            },
        }],
    }
}

#[test]
fn replay_checks_initial_edge_endpoint_and_exact_shared_budget() {
    let model = model().check().unwrap();
    let reachable = query(E::Read(Read::Current(0)));
    let witness = Witness {
        initial: vec![V::Bool(false)],
        edges: vec![Edge {
            action: 0,
            name: "set".into(),
            bindings: vec![V::Bool(true)],
            target: vec![V::Bool(true)],
        }],
    };
    let (result, work) = model.validate_witness(&reachable, &witness, None);
    assert_eq!(result, Ok(()));
    assert_eq!(
        model.validate_witness(&reachable, &witness, Some(work)),
        (Ok(()), work)
    );
    assert_eq!(
        model.validate_witness(&reachable, &witness, Some(work - 1)),
        (Err(ReplayError::Cutoff), work - 1)
    );
    let mut bad = witness.clone();
    bad.initial[0] = V::Bool(true);
    assert_eq!(
        model.validate_witness(&reachable, &bad, None).0,
        Err(ReplayError::BadInitial)
    );
    bad = witness.clone();
    bad.edges[0].bindings[0] = V::Bool(false);
    assert_eq!(
        model.validate_witness(&reachable, &bad, None).0,
        Err(ReplayError::BadEdge(0))
    );
    bad = witness.clone();
    bad.edges[0].name = "wrong action".into();
    assert_eq!(
        model.validate_witness(&reachable, &bad, None).0,
        Err(ReplayError::BadEdge(0))
    );
    bad = witness;
    bad.edges.clear();
    assert_eq!(
        model.validate_witness(&reachable, &bad, None).0,
        Err(ReplayError::BadEndpoint)
    );
}

#[test]
fn replay_distinguishes_missing_instance_initial_and_evaluation_error() {
    let witness = Witness {
        initial: vec![V::Bool(false)],
        edges: vec![],
    };
    let assertion = query(literal(true));
    let checked = |model: Model| model.check().unwrap();
    let inadmissible = checked(Model {
        facts: vec![literal(false)],
        ..model()
    });
    assert_eq!(
        inadmissible.validate_witness(&assertion, &witness, None).0,
        Err(ReplayError::NoInstance)
    );
    let empty = checked(Model {
        init: literal(false),
        ..model()
    });
    assert_eq!(
        empty.validate_witness(&assertion, &witness, None).0,
        Err(ReplayError::NoInitialState)
    );
    let failure = query(E::Head(Box::new(E::MakeSeq(Sort::Bool, 0, vec![]))));
    let valid = checked(model());
    assert_eq!(
        valid.validate_witness(&failure, &witness, None).0,
        Err(ReplayError::Evaluation(Diagnostic::EmptyHead))
    );
    let invalid = query(E::Read(Read::Next(0)));
    assert_eq!(valid.check_query(&invalid), Err(Diagnostic::InvalidRead));
    assert_eq!(
        valid.validate_witness(&invalid, &witness, None).0,
        Err(ReplayError::InvalidQuery(Diagnostic::InvalidRead))
    );
}

#[test]
fn reachable_matches_positive_length_boolean_matrix_closure() {
    const N: usize = 3;
    let atom = Sort::Atom {
        name: "Vertex".into(),
        size: N,
    };
    let vertex = |index| E::Literal(atom.clone(), V::Atom("Vertex".into(), index));
    let model = model().check().unwrap();
    for mask in 0..(1 << (N * N)) {
        let mut expected = [[false; N]; N];
        let mut edges = vec![];
        for (from, row) in expected.iter_mut().enumerate() {
            for (to, entry) in row.iter_mut().enumerate() {
                if mask & (1 << (from * N + to)) != 0 {
                    *entry = true;
                    edges.push(E::Record(vec![vertex(from), vertex(to)]));
                }
            }
        }
        for via in 0..N {
            let onward = expected[via];
            for row in &mut expected {
                if row[via] {
                    for (target, path) in row.iter_mut().zip(onward) {
                        *target |= path;
                    }
                }
            }
        }
        let relation = E::MakeSet(Sort::Record(vec![atom.clone(); 2]), edges);
        for (from, row) in expected.iter().enumerate() {
            let found = E::Reachable(Box::new(relation.clone()), Box::new(vertex(from)));
            let target = E::MakeSet(
                atom.clone(),
                row.iter()
                    .enumerate()
                    .filter(|&(_, seen)| *seen)
                    .map(|(to, _)| vertex(to))
                    .collect(),
            );
            let check = Query::Invariant(E::Eq(Box::new(found), Box::new(target)));
            assert_eq!(
                model.run(&check, None).verdict,
                Verdict::Holds,
                "mask {mask}, start {from}"
            );
        }
    }
}

#[test]
fn calls_isolate_binding_frames_and_evaluate_unused_arguments_once() {
    let model = model().check().unwrap();
    let binding = || E::Read(Read::Binding(0));
    let flip = Arc::new(E::Not(Box::new(binding())));
    let apply = |argument| E::Call(vec![argument], Arc::clone(&flip));
    let condition = E::All(
        Sort::Bool,
        Box::new(E::Eq(
            Box::new(apply(apply(binding()))),
            Box::new(binding()),
        )),
    );
    assert_eq!(
        model.run(&Query::Invariant(condition), None).verdict,
        Verdict::Holds
    );
    let escaping = E::All(Sort::Bool, Box::new(E::Call(vec![], Arc::new(binding()))));
    assert_eq!(
        model.check_query(&query(escaping)),
        Err(Diagnostic::InvalidRead)
    );
    let failure = E::Head(Box::new(E::MakeSeq(Sort::Bool, 0, vec![])));
    assert_eq!(
        model
            .run(
                &query(E::Call(vec![failure], Arc::new(literal(true)))),
                None
            )
            .verdict,
        Verdict::EvaluationError(Diagnostic::EmptyHead)
    );
}

#[test]
fn enumeration_rejects_wide_domains_and_oversized_width_one_values() {
    let unit = Sort::Atom {
        name: "Unit".into(),
        size: 1,
    };
    let key = Sort::Atom {
        name: "Key".into(),
        size: 4096,
    };
    let width_one = Sort::Map(Box::new(key), Box::new(unit.clone()));
    assert_eq!(width_one.width(), Ok(1));
    assert_eq!(
        Model {
            variables: vec![width_one],
            ..model()
        }
        .check()
        .unwrap_err(),
        Diagnostic::Domain(DomainError::MaterializationLimit)
    );
    let wide = Sort::Atom {
        name: "Wide".into(),
        size: (u32::MAX as usize).saturating_add(1),
    };
    if usize::BITS > 32 {
        assert_eq!(
            Model {
                variables: vec![wide],
                ..model()
            }
            .check()
            .unwrap_err(),
            Diagnostic::Domain(DomainError::CardinalityOverflow)
        );
    }
}

#[test]
fn nominal_scope_is_fixed_and_empty_values_need_no_child_enumeration() {
    let atom = |name: &str, size| Sort::Atom {
        name: name.into(),
        size,
    };
    let map = |key: &Sort, item: &Sort| Sort::Map(Box::new(key.clone()), Box::new(item.clone()));
    let model = Model {
        constants: vec![],
        variables: vec![atom("Device", 2)],
        facts: vec![],
        init: literal(true),
        actions: vec![],
    };
    let conflicting = E::All(atom("Device", 0), Box::new(literal(false)));
    let error = model_workbench_core::Diagnostic::ConflictingScope;
    assert_eq!(
        Model {
            init: conflicting.clone(),
            ..model.clone()
        }
        .check()
        .unwrap_err(),
        error
    );
    assert_eq!(
        model
            .check()
            .unwrap()
            .run(&Query::Invariant(conflicting), None)
            .verdict,
        Verdict::Invalid(error)
    );

    let too_wide = Sort::Set(Box::new(atom("Member", usize::BITS as usize)));
    let model = Model {
        constants: vec![],
        variables: vec![
            Sort::Seq(Box::new(too_wide.clone()), 0),
            map(&atom("Empty", 0), &too_wide),
            map(
                &Sort::Record(vec![too_wide.clone(), atom("Empty", 0)]),
                &too_wide,
            ),
        ],
        facts: vec![],
        init: literal(true),
        actions: vec![],
    }
    .check()
    .unwrap();
    let report = model.run(&Query::Invariant(literal(true)), None);
    assert_eq!(report.verdict, Verdict::Holds);
    assert_eq!(
        report.states,
        [vec![
            V::Seq(vec![]),
            V::Map(Default::default()),
            V::Map(Default::default())
        ]]
    );
}

#[test]
fn shared_helper_graph_and_deep_call_chain_hit_static_typing_bound() {
    let mut repeated = Arc::new(literal(true));
    for _ in 0..24 {
        repeated = Arc::new(E::And(vec![
            E::Call(vec![], Arc::clone(&repeated)),
            E::Call(vec![], repeated),
        ]));
    }
    let expr = E::Call(vec![], repeated);
    assert_eq!(
        Model {
            init: expr.clone(),
            ..model()
        }
        .check()
        .unwrap_err(),
        Diagnostic::StaticTypingLimit,
    );
    let model = model().check().unwrap();
    let query = query(expr);
    assert_eq!(
        model.check_query(&query),
        Err(Diagnostic::StaticTypingLimit)
    );
    assert_eq!(
        model.run(&query, None).verdict,
        Verdict::Invalid(Diagnostic::StaticTypingLimit)
    );
    let witness = Witness {
        initial: vec![V::Bool(false)],
        edges: vec![],
    };
    assert_eq!(
        model.validate_witness(&query, &witness, None).0,
        Err(ReplayError::InvalidQuery(Diagnostic::StaticTypingLimit)),
    );
    assert_eq!(model.run(&query, Some(8)).verdict, Verdict::Cutoff);
    let mut chain = Arc::new(literal(true));
    for _ in 0..160 {
        chain = Arc::new(E::Call(vec![], chain));
    }
    assert_eq!(
        model.check_query(&Query::Invariant(E::Call(vec![], chain))),
        Err(Diagnostic::StaticTypingLimit),
    );
}

#[test]
fn independently_bounded_large_values_roundtrip_through_search_and_replay() {
    let key = Sort::Atom {
        name: "Key".into(),
        size: 1100,
    };
    let unit = Sort::Atom {
        name: "Unit".into(),
        size: 1,
    };
    let width_one = Sort::Map(Box::new(key), Box::new(unit));
    let mut raw = model();
    raw.variables = vec![width_one.clone(), width_one, Sort::Bool];
    raw.init = E::Not(Box::new(E::Read(Read::Current(2))));
    raw.actions[0].step = Step::Update {
        guard: literal(true),
        writes: vec![(2, E::Read(Read::Binding(0)))],
    };
    let checked = raw.check().unwrap();
    let target = query(E::Read(Read::Current(2)));
    let Verdict::Found(witness) = checked.run(&target, None).verdict else {
        panic!("two individually bounded maps must have a witness");
    };
    assert_eq!(witness.edges.len(), 1);
    assert_eq!(checked.validate_witness(&target, &witness, None).0, Ok(()));
}
