use model_workbench_core::{
    Action, CheckedTemplate, Expr, MaximumResponseCost, Meter, Read, ReplayError, Response,
    ResponseOperationCost, Sort, Step, Template, TemporalQuery, Value,
};
use proptest::prelude::*;
use std::collections::BTreeSet;

const STATES: usize = 4;
type Call = (usize, usize, bool);

fn sort() -> Sort {
    Sort::Atom {
        name: "Phase".into(),
        size: STATES,
    }
}

fn at(read: Read, state: usize) -> Expr {
    Expr::Eq(
        Box::new(Expr::Read(read)),
        Box::new(Expr::Literal(sort(), Value::Atom("Phase".into(), state))),
    )
}

fn matching(mask: u8) -> Expr {
    Expr::Or(
        (0..STATES)
            .filter(|state| mask & (1 << state) != 0)
            .map(|state| at(Read::Current(0), state))
            .collect(),
    )
}

fn prepare(
    edges: &[Call],
    initial: u8,
    trigger: u8,
    response: u8,
) -> (CheckedTemplate, TemporalQuery) {
    let actions = [(false, "other"), (true, "counted")]
        .map(|(counted, name)| Action {
            name: name.into(),
            parameters: vec![],
            step: Step::Relation(Expr::Or(
                edges
                    .iter()
                    .filter(|edge| edge.2 == counted)
                    .map(|&(source, target, _)| {
                        Expr::And(vec![
                            at(Read::Current(0), source),
                            at(Read::Next(0), target),
                        ])
                    })
                    .collect(),
            )),
        })
        .to_vec();
    let model = Template {
        constants: vec![],
        variables: vec![sort()],
        facts: vec![],
        init: matching(initial),
        actions,
    }
    .check()
    .unwrap();
    let query = TemporalQuery {
        responses: vec![Response {
            binders: vec![],
            trigger: matching(trigger),
            response: matching(response),
        }],
        fairness: vec![],
    };
    (model, query)
}

// Independent oracle. Reachability over (state, saturated cost) establishes
// unboundedness once a successful path pays STATES times. Removing zero-cost
// cycles leaves any bounded successful path with fewer than STATES edges.
fn reference(edges: &[Call], initial: u8, trigger: u8, response: u8) -> ResponseOperationCost {
    let mut reachable = initial;
    for _ in 0..STATES {
        for &(source, target, _) in edges {
            if reachable & (1 << source) != 0 {
                reachable |= 1 << target;
            }
        }
    }
    if reachable & trigger == 0 {
        return ResponseOperationCost::NoTrigger;
    }
    let mut visited = BTreeSet::new();
    let mut stack: Vec<_> = (0..STATES)
        .filter(|&state| reachable & trigger & (1 << state) != 0)
        .map(|state| (state, 0))
        .collect();
    let mut completed = BTreeSet::new();
    while let Some((state, cost)) = stack.pop() {
        if visited.insert((state, cost)) {
            if response & (1 << state) != 0 {
                completed.insert(cost);
            } else {
                for &(source, target, counted) in edges {
                    if state == source {
                        stack.push((target, (cost + usize::from(counted)).min(STATES)));
                    }
                }
            }
        }
    }
    let Some((&minimum, &maximum)) = completed.first().zip(completed.last()) else {
        return ResponseOperationCost::NoDischarge;
    };
    ResponseOperationCost::Discharges {
        minimum: minimum as u64,
        maximum: if maximum == STATES {
            MaximumResponseCost::Unbounded
        } else {
            MaximumResponseCost::Finite(maximum as u64)
        },
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn bounded_product_oracle_agrees_with_operation_extrema(
        edges in prop::collection::vec((0usize..STATES, 0usize..STATES, any::<bool>()), 0..20),
        initial in 1u8..16,
        trigger in 0u8..16,
        response in 0u8..16,
    ) {
        let (model, query) = prepare(&edges, initial, trigger, response);
        let grounded = model.pinned_response(&query, &[], &[], &Meter::new(None)).unwrap();
        let actual = grounded.operation_cost(&[1], &Meter::new(None)).unwrap();
        prop_assert_eq!(actual, reference(&edges, initial, trigger, response));
    }
}

#[test]
fn nonterminating_positive_trap_does_not_increase_cost_to_discharge() {
    let (model, query) = prepare(
        &[
            (0, 1, false),
            (1, 1, true),
            (0, 2, true),
            (0, 2, false),
            (2, 3, true),
        ],
        1,
        1,
        4,
    );
    let response = model
        .pinned_response(&query, &[], &[], &Meter::new(None))
        .unwrap();
    assert_eq!(
        response.operation_cost(&[1], &Meter::new(None)),
        Ok(ResponseOperationCost::Discharges {
            minimum: 0,
            maximum: MaximumResponseCost::Finite(1),
        })
    );
}

#[test]
fn immediate_trigger_does_not_hide_a_productive_named_self_loop() {
    let (model, query) = prepare(
        &[(0, 1, false), (1, 1, true), (1, 2, true), (2, 3, true)],
        1,
        3,
        5,
    );
    let grounded = model
        .pinned_response(&query, &[], &[], &Meter::new(None))
        .unwrap();
    let full = Meter::new(None);
    let expected = ResponseOperationCost::Discharges {
        minimum: 0,
        maximum: MaximumResponseCost::Unbounded,
    };
    assert_eq!(grounded.operation_cost(&[1], &full), Ok(expected));
    assert_eq!(
        grounded.operation_cost(&[1], &Meter::new(Some(full.work()))),
        Ok(expected)
    );
    for limit in 0..full.work() {
        assert_eq!(
            grounded.operation_cost(&[1], &Meter::new(Some(limit))),
            Err(ReplayError::Cutoff),
            "{limit}"
        );
    }
    assert_eq!(
        grounded.operation_cost(&[], &Meter::new(None)),
        Ok(ResponseOperationCost::Discharges {
            minimum: 0,
            maximum: MaximumResponseCost::Finite(0),
        })
    );
}

#[test]
fn invalid_selection_and_absent_initialization_are_not_path_results() {
    let (model, query) = prepare(&[], 0, 15, 15);
    let response = model
        .pinned_response(&query, &[], &[], &Meter::new(None))
        .unwrap();
    assert_eq!(
        response.operation_cost(&[2], &Meter::new(None)),
        Err(ReplayError::InvalidQuery(
            model_workbench_core::Diagnostic::InvalidRead
        ))
    );
    assert_eq!(
        response.operation_cost(&[1], &Meter::new(None)),
        Err(ReplayError::NoInitialState)
    );
}

#[test]
fn response_errors_are_observed_only_where_a_discharge_is_demanded() {
    let (model, mut query) = prepare(&[(0, 1, true), (1, 2, true)], 1, 1, 2);
    let response = &mut query.responses[0].response;
    *response = Expr::If(
        Box::new(at(Read::Current(0), 2)),
        Box::new(Expr::Head(Box::new(Expr::MakeSeq(Sort::Bool, 0, vec![])))),
        Box::new(response.clone()),
    );
    let pins = Meter::new(None);
    let grounded = model.pinned_response(&query, &[], &[], &pins).unwrap();
    assert_eq!(
        grounded.operation_cost(&[1], &Meter::new(None)),
        Ok(ResponseOperationCost::Discharges {
            minimum: 1,
            maximum: MaximumResponseCost::Finite(1),
        })
    );

    query.responses[0].trigger = matching(1 | 4);
    let grounded = model.pinned_response(&query, &[], &[], &pins).unwrap();
    assert_eq!(
        grounded.operation_cost(&[1], &Meter::new(None)),
        Err(ReplayError::Evaluation(
            model_workbench_core::Diagnostic::EmptyHead
        ))
    );
}

#[test]
fn a_direct_paid_discharge_can_cost_more_than_a_longer_free_path() {
    let (model, query) = prepare(&[(0, 1, false), (0, 2, true), (1, 2, false)], 1, 1, 4);
    let grounded = model
        .pinned_response(&query, &[], &[], &Meter::new(None))
        .unwrap();
    let full = Meter::new(None);
    let expected = ResponseOperationCost::Discharges {
        minimum: 0,
        maximum: MaximumResponseCost::Finite(1),
    };
    assert_eq!(grounded.operation_cost(&[1], &full), Ok(expected));
    assert_eq!(
        grounded.operation_cost(&[1], &Meter::new(Some(full.work()))),
        Ok(expected),
    );
    assert_eq!(
        grounded.operation_cost(&[1], &Meter::new(Some(full.work() - 1))),
        Err(ReplayError::Cutoff),
    );
}
