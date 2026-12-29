#![cfg(not(feature = "branch-observation-study"))]

use super::*;
use crate::{Action, Model, Read, Sort, Step};

fn user() -> Sort {
    Sort::Atom {
        name: "User".into(),
        size: 2,
    }
}

fn current() -> Expr {
    Expr::Read(Read::Current(0))
}

fn binding() -> Expr {
    Expr::Read(Read::Binding(0))
}

fn distinguished() -> Expr {
    Expr::Literal(user(), Value::Atom("User".into(), 0))
}

fn queue(entries: Vec<Expr>) -> Expr {
    Expr::MakeSeq(user(), 1, entries)
}

fn equals(lhs: Expr, rhs: Expr) -> Expr {
    Expr::Eq(Box::new(lhs), Box::new(rhs))
}

fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn model(initial: Expr, inspect: Expr, facts: Vec<Expr>) -> CheckedModel {
    Model {
        constants: vec![],
        variables: vec![Sort::Seq(Box::new(user()), 1)],
        facts,
        init: initial,
        actions: vec![
            Action {
                name: "offer".into(),
                parameters: vec![user()],
                step: Step::Update {
                    guard: Expr::QueueHasRoom(Box::new(current()), 1),
                    writes: vec![(0, Expr::Append(Box::new(current()), Box::new(binding()), 1))],
                },
            },
            Action {
                name: "inspect".into(),
                parameters: vec![user()],
                step: Step::Update {
                    guard: inspect,
                    writes: vec![],
                },
            },
        ],
    }
    .check()
    .unwrap()
}

fn study(
    model: &CheckedModel,
    property: Expr,
    classes: &[u8],
    meter: &Meter,
) -> Result<OrderedEquivariance, Diagnostic> {
    model.study_ordered_equivariance(
        &Query::Invariant(property),
        &[OrderedAtomPartition {
            sort: "User",
            classes,
        }],
        meter,
    )
}

#[test]
fn compares_named_self_loops_and_bindings_even_when_counts_agree() {
    let good = model(equals(current(), queue(vec![])), boolean(true), vec![]);
    let meter = Meter::new(None);
    let agrees = Ok(OrderedEquivariance::Agrees {
        states: 3,
        generators: 1,
    });
    assert_eq!(study(&good, boolean(true), &[0, 0], &meter), agrees);
    let work = meter.work();
    assert_eq!(
        study(&good, boolean(true), &[0, 0], &Meter::new(Some(work - 1))),
        Err(Diagnostic::WorkLimit)
    );
    for limit in [work, work + 1] {
        assert_eq!(
            study(&good, boolean(true), &[0, 0], &Meter::new(Some(limit))),
            agrees
        );
    }

    // Every source still has exactly one inspect self-loop after swapping.
    // Its argument is fixed to User 0, which is not preserved by the swap.
    let bad = model(
        equals(current(), queue(vec![])),
        equals(binding(), distinguished()),
        vec![],
    );
    assert_eq!(
        study(&bad, boolean(true), &[0, 0], &Meter::new(None)),
        Ok(OrderedEquivariance::TransitionMismatch)
    );
    assert_eq!(
        study(&bad, boolean(true), &[0, 1], &Meter::new(None)),
        Ok(OrderedEquivariance::Agrees {
            states: 3,
            generators: 0,
        })
    );
}

#[test]
fn distinguished_seed_and_property_can_independently_refute_the_partition() {
    let initial = model(
        equals(current(), queue(vec![distinguished()])),
        boolean(false),
        vec![],
    );
    assert_eq!(
        study(&initial, boolean(true), &[0, 0], &Meter::new(None)),
        Ok(OrderedEquivariance::InitialMismatch)
    );
    let model = model(equals(current(), queue(vec![])), boolean(false), vec![]);
    assert_eq!(
        study(
            &model,
            Expr::Not(Box::new(equals(current(), queue(vec![distinguished()])))),
            &[0, 0],
            &Meter::new(None)
        ),
        Ok(OrderedEquivariance::PropertyMismatch)
    );
}

#[test]
fn distinguishes_empty_seed_and_rejected_configuration() {
    let no_seed = model(boolean(false), boolean(false), vec![]);
    let rejected = model(boolean(false), boolean(false), vec![boolean(false)]);
    for (model, outcome) in [
        (no_seed, OrderedEquivariance::NoInitialState),
        (rejected, OrderedEquivariance::NoInstance),
    ] {
        assert_eq!(
            study(&model, boolean(true), &[0, 0], &Meter::new(None)),
            Ok(outcome)
        );
    }
}

#[test]
fn equal_labels_and_target_sets_do_not_certify_their_pairing() {
    let role = Sort::Atom {
        name: "Role".into(),
        size: 2,
    };
    let first_role = Expr::Literal(role.clone(), Value::Atom("Role".into(), 0));
    let second_role = Expr::Literal(role.clone(), Value::Atom("Role".into(), 1));
    let active = Expr::Read(Read::Current(0));
    let queue = Expr::Read(Read::Current(1));
    let reversed_argument = Expr::If(
        Box::new(equals(binding(), first_role.clone())),
        Box::new(second_role),
        Box::new(first_role),
    );
    let partitions = [
        OrderedAtomPartition {
            sort: "User",
            classes: &[0, 0],
        },
        OrderedAtomPartition {
            sort: "Role",
            classes: &[0, 0],
        },
    ];
    for mutant in [false, true] {
        // Exactly one grant for each role at either initial user, with both
        // roles reached. Only the pairing of arguments with destinations differs.
        let granted = if mutant {
            Expr::If(
                Box::new(equals(active.clone(), distinguished())),
                Box::new(reversed_argument.clone()),
                Box::new(binding()),
            )
        } else {
            binding()
        };
        let model = Model {
            constants: vec![],
            variables: vec![user(), Sort::Seq(Box::new(role.clone()), 1)],
            facts: vec![],
            init: equals(queue.clone(), Expr::MakeSeq(role.clone(), 1, vec![])),
            actions: vec![Action {
                name: "grant".into(),
                parameters: vec![role.clone()],
                step: Step::Update {
                    guard: Expr::QueueHasRoom(Box::new(queue.clone()), 1),
                    writes: vec![(
                        1,
                        Expr::Append(Box::new(queue.clone()), Box::new(granted), 1),
                    )],
                },
            }],
        }
        .check()
        .unwrap();
        let property = Query::Invariant(boolean(true));
        assert_eq!(
            model.study_ordered_equivariance(&property, &partitions, &Meter::new(None)),
            Ok(if mutant {
                OrderedEquivariance::TransitionMismatch
            } else {
                OrderedEquivariance::Agrees {
                    states: 6,
                    generators: 2,
                }
            })
        );
    }
}

#[test]
fn legal_values_can_collectively_exceed_the_per_value_node_limit() {
    let field = Value::Record(vec![Value::Bool(false); 2_100]);
    let meter = Meter::new(None);
    assert_eq!(count_nodes([&field, &field], &meter), Ok(4_202));
    assert_eq!(meter.work(), 4_202);
}

#[test]
fn coupled_exchange_must_rename_both_the_binding_and_its_payload_atom() {
    let payload = Sort::Atom {
        name: "Endorsement".into(),
        size: 3,
    };
    let encoded =
        |ordinal| Expr::Literal(payload.clone(), Value::Atom("Endorsement".into(), ordinal));
    let template = crate::Template {
        constants: vec![],
        variables: vec![payload.clone()],
        facts: vec![],
        init: equals(current(), encoded(0)),
        actions: vec![Action {
            name: "endorse".into(),
            parameters: vec![user()],
            step: Step::Update {
                guard: equals(current(), encoded(0)),
                writes: vec![(
                    0,
                    Expr::If(
                        Box::new(equals(binding(), distinguished())),
                        Box::new(encoded(1)),
                        Box::new(encoded(2)),
                    ),
                )],
            },
        }],
    }
    .check()
    .unwrap();
    let query = Query::Invariant(boolean(true));
    let swap = || OrderedAtomSwap {
        sort: "User",
        first: 0,
        second: 1,
    };
    let audit = |exchanges: &[OrderedAtomSwap<'_>]| {
        template.study_fixed_coupled_equivariance(&query, exchanges, &Meter::new(Some(100_000)))
    };
    assert_eq!(
        audit(&[swap()]),
        Ok(OrderedEquivariance::TransitionMismatch)
    );
    assert_eq!(
        audit(&[
            swap(),
            OrderedAtomSwap {
                sort: "Endorsement",
                first: 1,
                second: 2,
            }
        ]),
        Ok(OrderedEquivariance::Agrees {
            states: 3,
            generators: 1
        })
    );
    assert_eq!(audit(&[swap(), swap()]), Err(Diagnostic::InvalidRead));
}
