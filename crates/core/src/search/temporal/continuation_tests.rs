use super::{
    CheckedTemplate, Edge, Fairness, FairnessKind, Lasso, Meter, Response, Sort,
    TemporalContinuation, TemporalQuery, TemporalStep, TemporalVerdict,
};
use crate::{Action, Expr, Read, ReplayError, Step, Template, Value};

fn destination(step: &TemporalStep) -> &super::State {
    match step {
        TemporalStep::Named(edge) => &edge.target,
        TemporalStep::Stutter(target) => target,
    }
}

const SHARED: usize = 0;
const TRIGGER: usize = 1;
const DELIVERED: usize = 2;
const REPAIRABLE: usize = 3;
const LOST: usize = 4;
const SUBMIT: usize = 0;
const ADVANCE: usize = 1;
const DELIVER: usize = 2;
const REPAIR: usize = 3;
const ACTIONS: [&str; 4] = ["submit", "advance", "delivery", "repair"];

fn position_sort() -> Sort {
    Sort::Atom {
        name: "Position".into(),
        size: 5,
    }
}

fn position(value: usize) -> Value {
    Value::Atom("Position".into(), value)
}

fn at(read: Read, state: usize) -> Expr {
    Expr::Eq(
        Box::new(Expr::Read(read)),
        Box::new(Expr::Literal(position_sort(), position(state))),
    )
}

fn edge(action: usize, target: usize) -> TemporalStep {
    TemporalStep::Named(Edge {
        action,
        name: ACTIONS[action].into(),
        bindings: vec![],
        target: vec![position(target)],
    })
}

fn delivery_fixture(
    admit_lost: bool,
    repair_fairness: Option<FairnessKind>,
) -> (CheckedTemplate, TemporalQuery) {
    let mut targets = vec![at(Read::Next(0), DELIVERED), at(Read::Next(0), REPAIRABLE)];
    if admit_lost {
        targets.push(at(Read::Next(0), LOST));
    }
    let actions = [
        (at(Read::Current(0), SHARED), at(Read::Next(0), TRIGGER)),
        (at(Read::Current(0), TRIGGER), at(Read::Next(0), SHARED)),
        (at(Read::Current(0), SHARED), Expr::Or(targets)),
        (
            at(Read::Current(0), REPAIRABLE),
            at(Read::Next(0), DELIVERED),
        ),
    ]
    .into_iter()
    .zip(ACTIONS)
    .map(|((from, to), name)| Action {
        name: name.into(),
        parameters: vec![],
        step: Step::Relation(Expr::And(vec![from, to])),
    })
    .collect();
    let template = Template {
        constants: vec![],
        variables: vec![position_sort()],
        facts: vec![],
        init: at(Read::Current(0), SHARED),
        actions,
    }
    .check()
    .unwrap();
    let fair = |action, kind| Fairness {
        kind,
        binders: vec![],
        action,
        arguments: vec![],
    };
    let mut fairness = vec![
        fair(DELIVER, FairnessKind::Strong),
        fair(ADVANCE, FairnessKind::Weak),
    ];
    fairness.extend(repair_fairness.map(|kind| fair(REPAIR, kind)));
    let query = TemporalQuery {
        responses: vec![Response {
            binders: vec![Sort::Bool],
            trigger: Expr::And(vec![
                Expr::Read(Read::Binding(0)),
                at(Read::Current(0), TRIGGER),
            ]),
            response: at(Read::Current(0), DELIVERED),
        }],
        fairness,
    };
    (template, query)
}

fn original_failure() -> Lasso {
    Lasso {
        initial: vec![position(SHARED)],
        steps: vec![
            edge(SUBMIT, TRIGGER),
            edge(ADVANCE, SHARED),
            edge(DELIVER, LOST),
            TemporalStep::Stutter(vec![position(LOST)]),
        ],
        loop_start: 3,
        trigger: 1,
        response: 0,
        bindings: vec![Value::Bool(true)],
    }
}

#[test]
fn selected_step_preserves_pending_context_and_exact_destination() {
    let original = original_failure();
    assert_eq!(destination(&original.steps[1]), &original.initial);
    for fairness in [None, Some(FairnessKind::Weak), Some(FairnessKind::Strong)] {
        let (template, query) = delivery_fixture(true, fairness);
        let branch = |through, target| {
            template
                .continue_pinned_lasso(
                    &query,
                    &[],
                    &original,
                    through,
                    &edge(DELIVER, target),
                    &Meter::new(None),
                )
                .unwrap()
        };
        assert_eq!(branch(0, REPAIRABLE), TemporalContinuation::NotYetTriggered);
        assert_eq!(branch(2, DELIVERED), TemporalContinuation::Discharged);
        assert_eq!(branch(2, TRIGGER), TemporalContinuation::Disabled);
        assert_eq!(
            branch(2, LOST),
            TemporalContinuation::Failure(original.clone())
        );
        let repairable = branch(2, REPAIRABLE);
        if fairness.is_some() {
            let from_trigger = template.continue_pinned_lasso(
                &query,
                &[],
                &original,
                1,
                &edge(ADVANCE, SHARED),
                &Meter::new(None),
            );
            assert_eq!(
                from_trigger,
                Ok(TemporalContinuation::Failure(original.clone()))
            );
            assert_eq!(repairable, TemporalContinuation::NoFairFailure);
            assert!(matches!(
                template.run_temporal(&query, &Meter::new(None)).verdict,
                TemporalVerdict::Violation(_)
            ));
        } else {
            let TemporalContinuation::Failure(result) = repairable else {
                panic!("repair can be postponed forever without fairness");
            };
            assert_eq!(&result.steps[..2], &original.steps[..2]);
            assert_eq!(result.steps[2], edge(DELIVER, REPAIRABLE));
            assert_eq!(result.trigger, original.trigger);
        }
    }
}

#[test]
fn invalid_original_and_cutoff_have_distinct_results() {
    let original = original_failure();
    let next = edge(DELIVER, REPAIRABLE);
    let (edited, query) = delivery_fixture(false, Some(FairnessKind::Weak));
    assert_eq!(
        edited.continue_pinned_lasso(
            &query,
            &[],
            &original,
            3,
            &original.steps[3],
            &Meter::new(None),
        ),
        Err(ReplayError::BadEdge(2))
    );
    assert_eq!(
        edited.run_temporal(&query, &Meter::new(None)).verdict,
        TemporalVerdict::Holds
    );
    let (template, query) = delivery_fixture(true, Some(FairnessKind::Weak));
    let run =
        |meter: &Meter| template.continue_pinned_lasso(&query, &[], &original, 2, &next, meter);
    let full = Meter::new(None);
    assert_eq!(run(&full), Ok(TemporalContinuation::NoFairFailure));
    assert_eq!(
        run(&Meter::new(Some(full.work() - 1))),
        Err(ReplayError::Cutoff)
    );
    assert_eq!(
        run(&Meter::new(Some(full.work()))),
        Ok(TemporalContinuation::NoFairFailure)
    );
}
