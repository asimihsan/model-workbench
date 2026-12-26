use model_workbench_core::{
    Action, CheckedTemplate, Edge, Expr, Fairness, FairnessKind, LassoStart, Meter, Read,
    ReplayError, ReplayFailure, Response, Sort, State, Step, Template, TemporalQuery, TemporalStep,
    Value,
};
use proptest::prelude::*;

fn atom_sort() -> Sort {
    Sort::Atom {
        name: "V".into(),
        size: 3,
    }
}

fn state(vertex: usize) -> State {
    vec![Value::Atom("V".into(), vertex)]
}

fn is_vertex(read: Read, vertex: usize) -> Expr {
    Expr::Eq(
        Box::new(Expr::Read(read)),
        Box::new(Expr::Literal(atom_sort(), Value::Atom("V".into(), vertex))),
    )
}

fn bit(source: usize, target: usize) -> u16 {
    1 << (source * 3 + target)
}

fn model(masks: &[u16], initial: usize) -> CheckedTemplate {
    Template {
        constants: vec![],
        variables: vec![atom_sort()],
        facts: vec![],
        init: is_vertex(Read::Current(0), initial),
        actions: masks
            .iter()
            .enumerate()
            .map(|(action, &mask)| {
                let pairs = (0..3).flat_map(|source| (0..3).map(move |target| (source, target)));
                let relation = pairs
                    .filter(|&(source, target)| mask & bit(source, target) != 0)
                    .map(|(source, target)| {
                        Expr::And(vec![
                            is_vertex(Read::Current(0), source),
                            is_vertex(Read::Next(0), target),
                        ])
                    })
                    .collect();
                Action {
                    name: format!("a{action}").into(),
                    parameters: vec![],
                    step: Step::Relation(Expr::Or(relation)),
                }
            })
            .collect(),
    }
    .check()
    .unwrap()
}

fn query(rules: &[(usize, FairnessKind)]) -> TemporalQuery {
    let truth = |value| Expr::Literal(Sort::Bool, Value::Bool(value));
    TemporalQuery {
        responses: vec![Response {
            binders: vec![],
            trigger: truth(true),
            response: truth(false),
        }],
        fairness: rules
            .iter()
            .map(|&(action, kind)| Fairness {
                kind,
                binders: vec![],
                action,
                arguments: vec![],
            })
            .collect(),
    }
}

fn named(action: usize, target: usize) -> TemporalStep {
    TemporalStep::Named(Edge {
        action,
        name: format!("a{action}").into(),
        bindings: vec![],
        target: state(target),
    })
}

fn start(initial: &State, loop_start: usize) -> LassoStart<'_> {
    LassoStart {
        initial,
        loop_start,
        trigger: 0,
        response: 0,
        bindings: &[],
    }
}

fn steps(path: &[TemporalStep]) -> impl Iterator<Item = Result<&TemporalStep, ()>> {
    path.iter().map(Ok)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn assessment_matches_independent_relation_oracle(
        prefix in prop::collection::vec(0usize..3, 0..3),
        cycle in prop::collection::vec(0usize..3, 1..9),
        mut masks in prop::array::uniform2(0u16..512),
        specs in prop::collection::vec((0usize..2, any::<bool>()), 0..6),
    ) {
        let vertices: Vec<_> = prefix.iter().chain(&cycle).copied().chain([cycle[0]]).collect();
        let pairs: Vec<_> = vertices.windows(2).map(|pair| (pair[0], pair[1])).collect();
        let path: Vec<_> = pairs.iter().enumerate().map(|(i, &(source, target))| {
            let label = i % 2;
            if source == target && label == 0 {
                TemporalStep::Stutter(state(target))
            } else {
                masks[label] |= bit(source, target);
                named(label, target)
            }
        }).collect();
        let model = model(&masks, vertices[0]);
        let rules: Vec<_> = specs.iter().map(|&(action, strong)|
            (action, if strong { FairnessKind::Strong } else { FairnessKind::Weak })
        ).collect();
        let query = query(&rules);
        let initial = state(vertices[0]);
        let start = start(&initial, prefix.len());
        let meter = Meter::new(None);
        let report = model.assess_pinned_lasso(&query, &[], start, steps(&path), &meter).unwrap();
        prop_assert_eq!(report.loop_start, prefix.len());
        prop_assert_eq!(report.loop_positions, cycle.len());
        prop_assert_eq!(report.rules.len(), rules.len());

        let mut sampled = std::collections::BTreeSet::new();
        for (row, &(action, kind)) in report.rules.iter().zip(&rules) {
            let mut enabled = Vec::new();
            let mut disabled = Vec::new();
            let mut occurred = Vec::new();
            for (index, &(source, target)) in pairs.iter().enumerate().skip(prefix.len()) {
                let changing_successor =
                    (0..3).any(|other| other != source && masks[action] & bit(source, other) != 0);
                if changing_successor { enabled.push(index); } else { disabled.push(index); }
                if source != target && masks[action] & bit(source, target) != 0 {
                    occurred.push(index);
                }
            }
            let rejects = occurred.is_empty() && match kind {
                FairnessKind::Weak => disabled.is_empty(),
                FairnessKind::Strong => !enabled.is_empty(),
            };
            prop_assert_eq!((row.action, row.kind, row.rejects), (action, kind, rejects));
            prop_assert_eq!((row.enabled_count, row.satisfied_count), (enabled.len(), occurred.len()));
            prop_assert_eq!(row.first_enabled, enabled.first().copied());
            prop_assert_eq!(row.first_disabled, disabled.first().copied());
            prop_assert_eq!(row.first_satisfied, occurred.first().copied());
            let expected_samples = if sampled.insert((action, kind)) { cycle.len() } else { 0 };
            prop_assert_eq!(row.positions.len(), expected_samples);
            for (index, position) in row.positions.iter().enumerate() {
                prop_assert_eq!(position.enabled, enabled.contains(&(index + prefix.len())));
                prop_assert_eq!(position.satisfies, occurred.contains(&(index + prefix.len())));
            }
        }
        let first_blocker = report.rules.iter().position(|row| row.rejects);
        let strict_work = meter.work() - first_blocker.map_or(0, |i| (rules.len() - 1 - i) as u64);
        let expected = first_blocker.map_or(Ok(()), |_| Err(ReplayError::BadLasso.into()));
        for limit in [strict_work - 1, strict_work] {
            let want = if limit == strict_work { expected.as_ref() } else { Err(&ReplayFailure::Validation(ReplayError::Cutoff)) };
            let strict = model.validate_pinned_lasso(&query, &[], start, steps(&path), &Meter::new(Some(limit)));
            let observed = model.observe_pinned_lasso(&query, &[], start, steps(&path), &Meter::new(Some(limit))).map(drop);
            let transitions = model.observe_pinned_lasso_transitions(&query, &[], start, steps(&path), &Meter::new(Some(limit))).map(drop);
            prop_assert_eq!(strict.as_ref(), want);
            prop_assert_eq!(&strict, &observed);
            prop_assert_eq!(&strict, &transitions);
        }
        let cut = model.assess_pinned_lasso(&query, &[], start, steps(&path), &Meter::new(Some(meter.work() - 1)));
        prop_assert_eq!(cut, Err(ReplayError::Cutoff.into()));
    }
}

#[test]
fn late_blocker_uses_off_loop_successors_and_absolute_indices() {
    let model = model(&[bit(0, 1) | bit(1, 0), bit(1, 2), bit(1, 0)], 0);
    let mut rules = vec![(0, FairnessKind::Strong); 32];
    rules.extend([(1, FairnessKind::Strong), (2, FairnessKind::Strong)]);
    let query = query(&rules);
    let initial = state(0);
    let start = start(&initial, 0);
    let mut path = vec![TemporalStep::Stutter(state(0)); 127];
    path.extend([named(0, 1), named(0, 0)]);
    let report = model
        .assess_pinned_lasso(&query, &[], start, steps(&path), &Meter::new(None))
        .unwrap();
    assert_eq!(report.loop_positions, 129);
    assert!(!report.rules[0].rejects);
    assert_eq!(report.rules[0].positions.len(), 128);
    assert!(
        report.rules[1..32]
            .iter()
            .all(|r| !r.rejects && r.positions.is_empty())
    );
    assert!(report.rules[32].rejects);
    assert_eq!(report.rules[32].first_enabled, Some(128));
    assert_eq!(report.rules[32].satisfied_count, 0);
    assert_eq!(report.rules[32].positions.len(), 128);
    assert!(
        report.rules[32]
            .positions
            .iter()
            .all(|position| !position.enabled)
    );
    assert!(!report.rules[33].rejects);
    assert_eq!(report.rules[33].first_satisfied, Some(128));

    path.pop();
    let open = model.assess_pinned_lasso(&query, &[], start, steps(&path), &Meter::new(None));
    assert_eq!(open, Err(ReplayError::BadLasso.into()));
    let bad = model.assess_pinned_lasso(
        &query,
        &[],
        start,
        steps(&path).chain([Ok(&TemporalStep::Stutter(state(0)))]),
        &Meter::new(None),
    );
    assert_eq!(bad, Err(ReplayError::BadEdge(128).into()));
    let decode = model.assess_pinned_lasso(
        &query,
        &[],
        start,
        steps(&path).chain([Err(())]),
        &Meter::new(None),
    );
    assert_eq!(decode, Err(ReplayFailure::Decode(())));
}

#[test]
fn assessment_preserves_ordered_groundings_and_duplicate_obligations() {
    let truth = |value| Expr::Literal(Sort::Bool, Value::Bool(value));
    let binding = |index| Expr::Read(Read::Binding(index));
    let model = Template {
        constants: vec![],
        variables: vec![atom_sort()],
        facts: vec![],
        init: is_vertex(Read::Current(0), 0),
        actions: vec![Action {
            name: "a0".into(),
            parameters: vec![Sort::Bool, Sort::Bool],
            step: Step::Relation(Expr::And(vec![
                binding(0),
                Expr::Not(Box::new(binding(1))),
                is_vertex(Read::Current(0), 0),
                is_vertex(Read::Next(0), 1),
            ])),
        }],
    }
    .check()
    .unwrap();
    let mut query = query(&[]);
    query.fairness = vec![
        Fairness {
            kind: FairnessKind::Strong,
            binders: vec![Sort::Bool],
            action: 0,
            arguments: vec![binding(0), Expr::Not(Box::new(binding(0)))],
        },
        Fairness {
            kind: FairnessKind::Strong,
            binders: vec![],
            action: 0,
            arguments: vec![truth(true), truth(false)],
        },
    ];
    let initial = state(0);
    let path = [TemporalStep::Stutter(initial.clone())];
    let report = model
        .assess_pinned_lasso(
            &query,
            &[],
            start(&initial, 0),
            steps(&path),
            &Meter::new(None),
        )
        .unwrap();
    let pairs: Vec<_> = report
        .rules
        .iter()
        .map(|r| (r.arguments.as_slice(), r.rejects))
        .collect();
    assert_eq!(
        pairs,
        [
            (&[Value::Bool(false), Value::Bool(true)][..], false),
            (&[Value::Bool(true), Value::Bool(false)][..], true),
            (&[Value::Bool(true), Value::Bool(false)][..], true),
        ]
    );
}

#[test]
fn a_late_distinct_blocker_displaces_a_passing_sample() {
    let mut masks = vec![0; 32];
    masks.push(bit(0, 1));
    let model = model(&masks, 0);
    let rules: Vec<_> = (0..masks.len())
        .map(|action| (action, FairnessKind::Strong))
        .collect();
    let query = query(&rules);
    let initial = state(0);
    let path = [TemporalStep::Stutter(initial.clone())];
    let result = model
        .assess_pinned_lasso(
            &query,
            &[],
            start(&initial, 0),
            steps(&path),
            &Meter::new(None),
        )
        .unwrap();
    assert!(
        result.rules[..31]
            .iter()
            .all(|rule| !rule.rejects && rule.positions.len() == 1)
    );
    assert!(!result.rules[31].rejects && result.rules[31].positions.is_empty());
    let blocker = &result.rules[32];
    assert!(blocker.rejects);
    assert_eq!(blocker.positions.len(), 1);
    assert!(blocker.positions[0].enabled);
    assert!(!blocker.positions[0].satisfies);
}
