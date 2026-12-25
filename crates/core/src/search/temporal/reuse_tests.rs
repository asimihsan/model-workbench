use super::*;
use crate::{Action, Read, Step, Template};

fn conditional_delivery() -> (Rc<CheckedTemplate>, TemporalQuery) {
    let done = Expr::Read(Read::Current(0));
    let not_done = Expr::Not(Box::new(done.clone()));
    let model = Template {
        constants: vec![(Sort::Bool, None)],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: not_done.clone(),
        actions: vec![Action {
            name: "deliver".into(),
            parameters: vec![],
            step: Step::Update {
                guard: Expr::And(vec![Expr::Read(Read::Constant(0)), not_done.clone()]),
                writes: vec![(0, Expr::Literal(Sort::Bool, Value::Bool(true)))],
            },
        }],
    }
    .check()
    .unwrap();
    let query = TemporalQuery {
        responses: vec![Response {
            binders: vec![],
            trigger: not_done,
            response: done,
        }],
        fairness: vec![Fairness {
            binders: vec![],
            kind: FairnessKind::Weak,
            action: 0,
            arguments: vec![],
        }],
    };
    (Rc::new(model), query)
}

#[test]
fn cached_graph_charge_matches_the_exact_meter_boundary() {
    let (model, _) = conditional_delivery();
    let constants = [Value::Bool(true)];
    let bound = model.bind(&constants);
    for allowance in [-1i64, 0, 1] {
        let build_meter = Meter::new(None);
        let mut run = Run::new(&build_meter);
        let graph = graph::Graph::build(&bound, &mut run).unwrap();
        let cost = build_meter.work();
        let limit = (cost + 3).checked_add_signed(allowance).unwrap();
        let meter = Meter::new(Some(limit));
        for _ in 0..3 {
            meter.charge().unwrap();
        }
        let mut cache = GraphCache {
            entry: Some(PreparedGraph {
                constants: constants.to_vec(),
                cost,
                graph,
                initialized: run.initialized,
                named_edges: run.stats.named_edges,
                states: run.states,
                parents: run.parents,
            }),
            ..Default::default()
        };
        assert_eq!(cache.reuse(&constants, &meter).is_some(), allowance >= 0);
        assert_eq!(meter.work(), if allowance < 0 { 3 } else { 3 + cost });
        assert_eq!(cache.entry.is_some(), allowance >= 0);
    }
}

#[test]
fn sessions_rebuild_when_a_constant_changes_reachability() {
    let (model, query) = conditional_delivery();
    let mut session = TemporalGraphSession::new(Rc::clone(&model));
    for enabled in [true, false, false, true] {
        let constants = [Value::Bool(enabled)];
        let reference = Meter::new(None);
        let measured = Meter::new(None);
        let (expected, expected_coverage) =
            model.run_temporal_with_coverage(&query, Some(&constants), &reference);
        let (actual, actual_coverage) = session.check(&query, Some(&constants), &measured);
        assert_eq!(actual.verdict, expected.verdict);
        assert_eq!(actual.stats, expected.stats);
        assert_eq!(actual.instances, expected.instances);
        assert_eq!(actual.constants, expected.constants);
        assert_eq!(actual.fair_instances, expected.fair_instances);
        assert_eq!(actual_coverage, expected_coverage);
        assert_eq!(measured.work(), reference.work());
        assert_eq!(actual.stats.states, if enabled { 2 } else { 1 });
    }
    assert_eq!(session.stats(), GraphReuseStats { builds: 3, hits: 1 });
}
