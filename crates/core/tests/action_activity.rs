use model_workbench_core::{
    Action, ActionActivity, Expr, Meter, Query, Read, Sort, Step, Template, Value, Verdict,
};

fn literal(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

#[test]
fn counts_labeled_transitions_before_target_deduplication() {
    let x = || Expr::Read(Read::Current(0));
    let update = |name: &str, parameters, guard, value| Action {
        name: name.into(),
        parameters,
        step: Step::Update {
            guard,
            writes: vec![(0, value)],
        },
    };
    let model = Template {
        constants: vec![],
        facts: vec![],
        variables: vec![Sort::Bool],
        init: Expr::Not(Box::new(x())),
        actions: vec![
            update("noop", vec![], literal(true), x()),
            update("disabled", vec![], literal(false), x()),
            update("flip", vec![], literal(true), Expr::Not(Box::new(x()))),
            update(
                "assign",
                vec![Sort::Bool],
                literal(true),
                Expr::Read(Read::Binding(0)),
            ),
            Action {
                name: "choose".into(),
                parameters: vec![],
                step: Step::Relation(literal(true)),
            },
        ],
    }
    .check()
    .unwrap();

    let full_meter = Meter::new(None);
    let (full, actions) = model.scan_action_activity(None, &full_meter);
    assert!(matches!(full.verdict, Verdict::Holds));
    assert_eq!(full.stats.states, 2);
    assert_eq!(full.stats.named_edges, 12);
    assert_eq!(
        actions,
        [(2, 0), (0, 0), (2, 2), (4, 2), (4, 2)]
            .map(|(named, changing)| ActionActivity { named, changing })
    );
    let mut previous = vec![ActionActivity::default(); actions.len()];
    for limit in 0..=full_meter.work() + 1 {
        let meter = Meter::new(Some(limit));
        let (report, observed) = model.scan_action_activity(None, &meter);
        let ordinary = model.run(&Query::Invariant(literal(true)), &Meter::new(Some(limit)));
        assert_eq!(report.verdict, ordinary.verdict);
        #[cfg(feature = "branch-observation-study")]
        {
            let meter = Meter::new(Some(limit)).with_action_activity(actions.len());
            let checked = model.run(&Query::Invariant(literal(true)), &meter);
            assert_eq!(checked.verdict, ordinary.verdict);
            assert_eq!(checked.stats, ordinary.stats);
            assert_eq!(checked.instances, ordinary.instances);
            assert!(meter.action_activity().eq(observed.iter().copied()));
        }
        assert_eq!(report.stats, ordinary.stats);
        assert_eq!(report.instances, ordinary.instances);
        assert_eq!(
            report.stats.named_edges,
            observed.iter().map(|action| action.named).sum::<u64>()
        );
        for (before, after) in previous.iter().zip(&observed) {
            assert!(after.named >= before.named);
            assert!(after.changing >= before.changing && after.changing <= after.named);
        }
        if limit < full_meter.work() {
            assert!(matches!(report.verdict, Verdict::Cutoff));
        } else {
            assert!(matches!(report.verdict, Verdict::Holds));
            assert_eq!(observed, actions);
        }
        previous = observed;
    }
}
