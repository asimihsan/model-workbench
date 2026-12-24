use std::ops::ControlFlow;

use model_workbench_core::{
    Action, Diagnostic, DomainError, Edge, Expr, Meter, Query, Read, ReplayError, ReplayFailure,
    Sort, StaticTemplate, StaticVerdict, Step, Template, Value, Verdict,
};

fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn constant() -> Expr {
    Expr::Read(Read::Constant(0))
}

fn current() -> Expr {
    Expr::Read(Read::Current(0))
}

fn template() -> Template {
    Template {
        constants: vec![(Sort::Bool, None)],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: Expr::And(vec![constant(), Expr::Not(Box::new(current()))]),
        actions: vec![],
    }
}

#[test]
fn structural_query_visits_only_unbound_axes_and_accepts_a_zero_key_map() {
    let empty = Sort::Atom {
        name: "Empty".into(),
        size: 0,
    };
    let empty_map = Value::Map(Default::default());
    let empty_exists = Expr::Any(empty.clone(), Box::new(boolean(true)));
    let checked = StaticTemplate {
        constants: vec![
            (Sort::Bool, None),
            (
                Sort::Map(Box::new(empty), Box::new(Sort::Bool)),
                Some(empty_map.clone()),
            ),
        ],
        facts: vec![Expr::Not(Box::new(empty_exists))],
    }
    .check()
    .unwrap();

    let mut observed = Vec::new();
    assert_eq!(
        checked.visit_admissible(&Meter::new(None), |assignment| {
            observed.push(assignment.to_vec());
            Ok(ControlFlow::<()>::Continue(()))
        }),
        Ok(ControlFlow::Continue(())),
    );
    assert_eq!(
        observed,
        [
            vec![Value::Bool(false), empty_map.clone()],
            vec![Value::Bool(true), empty_map],
        ]
    );
    let found = checked.run(&constant(), &Meter::new(None));
    assert_eq!(found.verdict, StaticVerdict::Found(observed[1].clone()));
    assert_eq!(found.instances.candidates, 2);
    assert_eq!(found.instances.admissible, 2);
    assert_eq!(found.instances.initialized, 0);
    assert_eq!(found.instances.transition_work, 0);
    assert_eq!(found.work, found.instances.structural_work);
    let miss = checked.run(&boolean(false), &Meter::new(None));
    assert_eq!(miss.verdict, StaticVerdict::Unreachable);
    assert_eq!(
        checked
            .run(&boolean(false), &Meter::new(Some(miss.work - 1)))
            .verdict,
        StaticVerdict::Cutoff,
    );
    assert_eq!(
        checked
            .run_pinned(&boolean(true), &[Value::Bool(true)], &Meter::new(None))
            .verdict,
        StaticVerdict::Invalid(Diagnostic::InvalidPinnedConstants),
    );
}

#[test]
fn behavior_distinguishes_empty_static_and_initial_sets_from_completed_queries() {
    let property = Query::Invariant(Expr::Not(Box::new(current())));
    let model = template().check().unwrap();
    let report = model.run(&property, &Meter::new(None));
    assert_eq!(report.verdict, Verdict::Holds);
    assert_eq!(report.instances.candidates, 2);
    assert_eq!(report.instances.admissible, 2);
    assert_eq!(report.instances.initialized, 1);
    assert_eq!(report.stats.states, 1);
    assert!(report.instances.structural_work > 0);
    assert!(report.instances.transition_work > 0);
    assert_eq!(
        report.stats.work,
        report.instances.structural_work + report.instances.transition_work,
    );
    let budget = report.stats.work;
    assert_eq!(
        model.run(&property, &Meter::new(Some(budget))).verdict,
        Verdict::Holds
    );
    let cutoff = model.run(&property, &Meter::new(Some(budget - 1)));
    assert_eq!(cutoff.verdict, Verdict::Cutoff);
    assert_eq!(cutoff.stats.work, budget - 1);
    assert_eq!(
        model
            .run(&Query::Reachable(current()), &Meter::new(None))
            .verdict,
        Verdict::Unreachable,
    );
    for (raw, expected) in [
        (
            Template {
                facts: vec![boolean(false)],
                ..template()
            },
            Verdict::NoInstance,
        ),
        (
            Template {
                init: boolean(false),
                ..template()
            },
            Verdict::NoInitialState,
        ),
    ] {
        let report = raw.check().unwrap().run(&property, &Meter::new(None));
        assert_eq!(report.verdict, expected);
        assert_eq!(report.instances.initialized, 0);
    }
}

#[test]
fn generated_witness_replays_pinned_and_bad_pins_do_not_pull_edges() {
    let checked = Template {
        actions: vec![Action {
            name: "set".into(),
            parameters: vec![],
            step: Step::Update {
                guard: boolean(true),
                writes: vec![(0, boolean(true))],
            },
        }],
        ..template()
    }
    .check()
    .unwrap();
    let target = Query::Reachable(current());
    let generated = checked.run(&target, &Meter::new(None));
    let Verdict::Found(witness) = generated.verdict else {
        panic!("expected a witness")
    };
    let constants = generated.constants.unwrap();
    assert_eq!(constants, [Value::Bool(true)]);
    let pinned = checked.run_pinned(&target, &constants, &Meter::new(None));
    assert_eq!(pinned.verdict, Verdict::Found(witness.clone()));
    assert_eq!(pinned.instances.candidates, 1);
    assert_eq!(
        checked.validate_pinned_path(
            &target,
            &constants,
            &witness.initial,
            witness.edges.iter().map(Ok::<_, ()>),
            &Meter::new(None),
        ),
        Ok(()),
    );
    let never = std::iter::from_fn(|| -> Option<Result<Edge, ()>> {
        panic!("invalid pins must be rejected before decoding edges")
    });
    assert_eq!(
        checked.validate_pinned_path(
            &target,
            &[Value::Nat(0)],
            &witness.initial,
            never,
            &Meter::new(None),
        ),
        Err(ReplayFailure::Validation(ReplayError::BadInstance)),
    );
}

#[test]
fn pin_can_use_a_value_when_the_full_unbound_domain_is_too_wide() {
    let wide = Sort::Set(Box::new(Sort::Atom {
        name: "Node".into(),
        size: 64,
    }));
    let binding = Value::Set(Default::default());
    let checked = StaticTemplate {
        constants: vec![(wide.clone(), None)],
        facts: vec![],
    }
    .check()
    .unwrap();
    assert_eq!(
        checked.run(&boolean(true), &Meter::new(None)).verdict,
        StaticVerdict::Invalid(Diagnostic::Domain(DomainError::CardinalityOverflow)),
    );
    assert_eq!(
        checked
            .run_pinned(
                &boolean(true),
                std::slice::from_ref(&binding),
                &Meter::new(None)
            )
            .verdict,
        StaticVerdict::Found(vec![binding.clone()]),
    );
    let checked = Template {
        constants: vec![(wide, None)],
        init: boolean(true),
        ..template()
    }
    .check()
    .unwrap();
    let target = Query::Reachable(boolean(true));
    let pinned = checked.run_pinned(&target, std::slice::from_ref(&binding), &Meter::new(None));
    let Verdict::Found(witness) = pinned.verdict else {
        panic!("expected a pinned witness")
    };
    assert_eq!(
        checked.validate_pinned_path(
            &target,
            &[binding],
            &witness.initial,
            witness.edges.iter().map(Ok::<_, ()>),
            &Meter::new(None),
        ),
        Ok(()),
    );
}

#[test]
fn maps_into_empty_domains_do_not_require_enumerable_keys() {
    let wide = Sort::Set(Box::new(Sort::Atom {
        name: "Wide".into(),
        size: 64,
    }));
    assert_eq!(wide.width(), Err(DomainError::CardinalityOverflow));
    let empty = Sort::Atom {
        name: "Empty".into(),
        size: 0,
    };
    let impossible = Sort::Map(Box::new(wide.clone()), Box::new(empty));
    assert_eq!(impossible.width(), Ok(0));
    let one = Sort::Map(Box::new(impossible.clone()), Box::new(wide));
    assert_eq!(one.width(), Ok(1));
    for (sort, outcome) in [
        (impossible, StaticVerdict::NoInstance),
        (
            one,
            StaticVerdict::Found(vec![Value::Map(Default::default())]),
        ),
    ] {
        let model = StaticTemplate {
            constants: vec![(sort, None)],
            facts: vec![],
        }
        .check()
        .unwrap();
        assert_eq!(
            model.run(&boolean(true), &Meter::new(None)).verdict,
            outcome
        );
    }
}
