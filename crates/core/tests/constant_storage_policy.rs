//! Constant representation policy cannot change pinned checks, replay or cutoffs.
use model_workbench_core::{
    Action, Expr, Meter, Model, Query, Read, Sort, Step, StorageMode, Template, Value, Verdict,
};
use std::convert::Infallible;
fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}
fn map_sort() -> Sort {
    Sort::Map(Box::new(Sort::Bool), Box::new(Sort::Bool))
}
fn tree() -> Value {
    Value::Map(
        [
            (Value::Bool(false), Value::Bool(false)),
            (Value::Bool(true), Value::Bool(true)),
        ]
        .into(),
    )
}
fn template() -> Template {
    Template {
        constants: vec![(map_sort(), None)],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: Expr::Eq(
            Box::new(Expr::Read(Read::Current(0))),
            Box::new(Expr::Get(
                Box::new(Expr::Read(Read::Constant(0))),
                Box::new(boolean(false)),
            )),
        ),
        actions: vec![Action {
            name: "Toggle".into(),
            parameters: vec![],
            step: Step::Update {
                guard: boolean(true),
                writes: vec![(0, Expr::Not(Box::new(Expr::Read(Read::Current(0)))))],
            },
        }],
    }
}
fn dense_input() -> Value {
    let model = Model {
        constants: vec![],
        variables: vec![map_sort()],
        facts: vec![],
        init: Expr::Eq(
            Box::new(Expr::Read(Read::Current(0))),
            Box::new(Expr::Literal(map_sort(), tree())),
        ),
        actions: vec![],
    }
    .check()
    .unwrap();
    let Verdict::Found(witness) = model.run(&Query::Reachable(boolean(true)), None).verdict else {
        panic!("dense source");
    };
    witness.initial[0].clone()
}
#[test]
fn pinned_constants_and_replay_preserve_every_tiny_budget_prefix() {
    let auto = template().check_with_storage(StorageMode::Auto).unwrap();
    let generic = template().check_with_storage(StorageMode::Generic).unwrap();
    let query = Query::Reachable(Expr::Read(Read::Current(0)));
    let pins = [
        tree(),
        dense_input(),
        Value::Bool(true),
        Value::Map([(Value::Bool(false), Value::Bool(true))].into()),
        Value::Map([(Value::Atom("Foreign".into(), 0), Value::Bool(false))].into()),
    ];
    for pin in pins {
        let values = [pin];
        let expected = generic.run_pinned(&query, &values, &Meter::new(None));
        assert!(expected.stats.work < 1000);
        for limit in std::iter::once(None).chain((0..=expected.stats.work).map(Some)) {
            let a = auto.run_pinned(&query, &values, &Meter::new(limit));
            let g = generic.run_pinned(&query, &values, &Meter::new(limit));
            assert_eq!(a.verdict, g.verdict);
            assert_eq!(a.stats, g.stats);
            assert_eq!(a.constants, g.constants);
            assert_eq!(a.instances, g.instances);
        }
        if let Verdict::Found(witness) = expected.verdict {
            let replay = |model: &model_workbench_core::CheckedTemplate, limit| {
                let meter = Meter::new(limit);
                let result = model.validate_pinned_path(
                    &query,
                    &values,
                    &witness.initial,
                    witness.edges.iter().map(Ok::<_, Infallible>),
                    &meter,
                );
                (result, meter.work())
            };
            let baseline = replay(&generic, None);
            assert_eq!(replay(&auto, None), baseline);
            assert!(baseline.1 < 1000);
            for limit in 0..=baseline.1 {
                assert_eq!(replay(&auto, Some(limit)), replay(&generic, Some(limit)));
            }
        }
    }
}
