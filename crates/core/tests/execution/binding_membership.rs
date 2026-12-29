use super::*;

use std::collections::BTreeSet;
use std::sync::Arc;

fn parameter(index: usize) -> Expr {
    Expr::Read(Read::Binding(index))
}

fn pair_guard(tag: bool) -> Expr {
    // The outer helper reverses its local frame. The record helper restores
    // source parameter order and supplies a fixed tag.
    let fields = Expr::Call(
        vec![parameter(1), parameter(0), parameter(2)],
        Arc::new(Expr::Record(vec![parameter(0), parameter(1), parameter(2)])),
    );
    Expr::Call(
        vec![parameter(1), parameter(0), boolean(tag)],
        Arc::new(Expr::Contains(Box::new(current(0)), Box::new(fields))),
    )
}

fn model(guard: Expr) -> CheckedModel {
    Model {
        constants: vec![],
        variables: vec![
            Sort::Seq(Box::new(Sort::Record(vec![Sort::Bool; 3])), 8),
            Sort::Bool,
        ],
        facts: vec![],
        init: boolean(true),
        actions: vec![Action {
            name: "select".into(),
            parameters: vec![Sort::Bool, Sort::Bool],
            step: Step::Update {
                guard,
                writes: vec![(1, parameter(1))],
            },
        }],
    }
    .check()
    .unwrap()
}

fn state(records: &[(bool, bool, bool)]) -> State {
    vec![
        Value::Seq(
            records
                .iter()
                .map(|&(first, second, tag)| {
                    Value::Record(vec![
                        Value::Bool(first),
                        Value::Bool(second),
                        Value::Bool(tag),
                    ])
                })
                .collect(),
        ),
        Value::Bool(false),
    ]
}

#[test]
fn membership_index_is_ordered_correlated_and_duplicate_free_at_the_exact_cutoff() {
    let model = model(pair_guard(true));
    let state = state(&[
        (true, false, true),
        (false, true, true),
        (true, false, true),
    ]);
    let report = model
        .study_membership_successors(&state, 5_000)
        .unwrap()
        .unwrap();
    assert_eq!(report.successors, model.successors(&state, None).unwrap());
    assert_eq!(report.candidates_visited, 2);
    assert_eq!(
        report
            .successors
            .named
            .iter()
            .map(|edge| edge.bindings.clone())
            .collect::<Vec<_>>(),
        [
            vec![Value::Bool(false), Value::Bool(true)],
            vec![Value::Bool(true), Value::Bool(false)],
        ],
    );
    for budget in 0..report.work {
        assert_eq!(
            model
                .study_membership_successors(&state, budget)
                .unwrap_err(),
            Verdict::Cutoff
        );
    }
    for budget in [report.work, report.work + 1] {
        let completed = model
            .study_membership_successors(&state, budget)
            .unwrap()
            .unwrap();
        assert_eq!(completed.successors, report.successors);
        assert_eq!(completed.work, report.work);
    }
}

#[test]
fn membership_index_obeys_eager_arguments_preceding_guards_and_repeated_binders() {
    let empty = Expr::Head(Box::new(Expr::Literal(
        Sort::Seq(Box::new(Sort::Bool), 1),
        Value::Seq(vec![]),
    )));
    let eager = Expr::Call(
        vec![empty.clone(), parameter(0), parameter(1)],
        Arc::new(Expr::Contains(
            Box::new(current(0)),
            Box::new(Expr::Record(vec![
                parameter(1),
                parameter(2),
                boolean(true),
            ])),
        )),
    );
    for guard in [eager, Expr::And(vec![empty.clone(), pair_guard(true)])] {
        let model = model(guard);
        assert_eq!(
            model
                .study_membership_successors(&state(&[]), 5_000)
                .unwrap_err(),
            Verdict::EvaluationError(Diagnostic::EmptyHead),
        );
    }
    let legal_skip = model(Expr::And(vec![pair_guard(true), empty]));
    assert!(
        legal_skip
            .study_membership_successors(&state(&[]), 5_000)
            .unwrap()
            .unwrap()
            .successors
            .named
            .is_empty()
    );

    let matched = state(&[(true, false, true)]);
    assert_eq!(
        legal_skip
            .study_membership_successors(&matched, 5_000)
            .unwrap_err(),
        legal_skip.successors(&matched, None).unwrap_err(),
    );
    assert_eq!(
        legal_skip.successors(&matched, None).unwrap_err(),
        Verdict::EvaluationError(Diagnostic::EmptyHead),
    );

    let repeated = model(Expr::Contains(
        Box::new(current(0)),
        Box::new(Expr::Record(vec![parameter(0), parameter(0), parameter(1)])),
    ));
    let input = state(&[
        (true, false, true),
        (false, false, true),
        (true, true, false),
    ]);
    let result = repeated
        .study_membership_successors(&input, 5_000)
        .unwrap()
        .unwrap();
    assert_eq!(result.candidates_visited, 2);
    assert_eq!(
        result.successors,
        repeated.successors(&input, None).unwrap()
    );
}

#[test]
fn membership_index_declines_free_axes_and_disjunctions() {
    let only_first = Expr::Contains(
        Box::new(current(0)),
        Box::new(Expr::Record(vec![
            parameter(0),
            boolean(false),
            boolean(true),
        ])),
    );
    for guard in [only_first, Expr::Or(vec![pair_guard(true), boolean(true)])] {
        let model = model(guard);
        let input = state(&[(true, false, true)]);
        let result = model
            .study_membership_successors(&input, 5_000)
            .unwrap()
            .unwrap();
        assert_eq!(result.candidates_visited, 4);
        assert_eq!(result.successors, model.successors(&input, None).unwrap());
    }
}

#[test]
fn membership_index_uses_declared_atom_ordinals() {
    let atom = |name: &str, size| Sort::Atom {
        name: name.into(),
        size,
    };
    let user = atom("User", 12);
    let space = atom("Space", 7);
    let read = Expr::Contains(
        Box::new(current(0)),
        Box::new(Expr::Record(vec![parameter(0), parameter(1)])),
    );
    let model = Model {
        constants: vec![],
        variables: vec![Sort::Seq(
            Box::new(Sort::Record(vec![user.clone(), space.clone()])),
            2,
        )],
        facts: vec![],
        init: boolean(true),
        actions: vec![Action {
            name: "invite".into(),
            parameters: vec![user, space],
            step: Step::Update {
                guard: read,
                writes: vec![],
            },
        }],
    }
    .check()
    .unwrap();
    let args = |u, w| {
        vec![
            Value::Atom("User".into(), u),
            Value::Atom("Space".into(), w),
        ]
    };
    let input = vec![Value::Seq(vec![
        Value::Record(args(10, 0)),
        Value::Record(args(2, 6)),
    ])];
    let report = model
        .study_membership_successors(&input, 5_000)
        .unwrap()
        .unwrap();
    let reference = model
        .study_prefix_successors(&input, 5_000)
        .unwrap()
        .unwrap();
    assert_eq!(report.successors, reference.successors);
    assert_eq!(report.successors.named[0].bindings, args(2, 6));
    assert_eq!(report.successors.named[1].bindings, args(10, 0));
    assert_eq!(
        (report.candidates_visited, reference.candidates_visited),
        (2, 84)
    );
    assert!(report.work < reference.work);
}

proptest::proptest! {
    #[test]
    fn membership_index_matches_the_ordered_tuple_set(
        records in proptest::collection::vec(proptest::prelude::any::<(bool, bool, bool)>(), 0..9),
        tag in proptest::prelude::any::<bool>(),
    ) {
        let model = model(pair_guard(tag));
        let input = state(&records);
        let oracle = records.iter().filter_map(|&(first, second, actual)| {
            (actual == tag).then_some((first, second))
        }).collect::<BTreeSet<_>>();
        let result = model.study_membership_successors(&input, 5_000).unwrap().unwrap();
        let observed = result.successors.named.iter().map(|edge| edge.bindings.clone()).collect::<Vec<_>>();
        let expected = oracle.into_iter().map(|(first, second)| {
            vec![Value::Bool(first), Value::Bool(second)]
        }).collect::<Vec<_>>();
        proptest::prop_assert_eq!(result.candidates_visited as usize, expected.len());
        proptest::prop_assert_eq!(observed, expected);
        proptest::prop_assert_eq!(result.successors, model.successors(&input, None).unwrap());
    }
}
