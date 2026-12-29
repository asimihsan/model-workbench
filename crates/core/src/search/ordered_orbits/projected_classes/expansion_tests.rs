use std::ops::ControlFlow;

use crate::search::Run;
use crate::{Action, Diagnostic, Expr, Read, Sort, State, Step, Template, Value};

use super::{Meter, TransitionCensus};

#[test]
fn interrupted_action_groups_do_not_seed_delta_replay() {
    let truth = Expr::Literal(Sort::Bool, Value::Bool(true));
    let template = Template {
        constants: vec![],
        variables: vec![Sort::Bool, Sort::Seq(Box::new(Sort::Bool), 1)],
        facts: vec![],
        init: truth.clone(),
        actions: vec![Action {
            name: "select".into(),
            parameters: vec![Sort::Bool],
            step: Step::Update {
                guard: truth,
                writes: vec![(0, Expr::Read(Read::Binding(0)))],
            },
        }],
    }
    .check()
    .unwrap();
    let bound = template.bind(&[]);
    let short = vec![Value::Bool(false), Value::Seq(vec![])];
    let long = vec![Value::Bool(false), Value::Seq(vec![Value::Bool(true)])];
    for stop_after in [1, 2] {
        for fail in [false, true] {
            let meter = Meter::new(None);
            let mut run = Run::new(&meter);
            let short_row = run.states.row(&short).unwrap();
            let short_index = run.insert(short_row, None).unwrap();
            let long_row = run.states.row(&long).unwrap();
            let long_index = run.insert(long_row, None).unwrap();
            let mut census = TransitionCensus::delta_cache(&template).unwrap();
            census.source(long_index);
            run.transition_census = Some(census);

            let traverse = |run: &mut Run<'_>, source: &State| {
                let before = meter.work();
                let mut emitted = Vec::new();
                let result = bound.visit_named(source, run, |run, edge| {
                    meter.charge()?;
                    let _ = run.states.row(&edge.target)?;
                    emitted.push((edge.bindings[0].clone(), edge.target));
                    if emitted.len() < stop_after {
                        Ok(ControlFlow::Continue(()))
                    } else if fail {
                        Err(Diagnostic::InvalidRead)
                    } else {
                        Ok(ControlFlow::Break(()))
                    }
                });
                (result, emitted, meter.work() - before)
            };
            let fresh = traverse(&mut run, &long);
            assert_eq!(
                fresh.0,
                if fail {
                    Err(Diagnostic::InvalidRead)
                } else {
                    Ok(ControlFlow::Break(()))
                }
            );
            let expected = [false, true][..stop_after]
                .iter()
                .map(|&flag| (Value::Bool(flag), vec![Value::Bool(flag), long[1].clone()]))
                .collect::<Vec<_>>();
            assert_eq!(fresh.1, expected);
            assert_eq!(
                run.transition_census
                    .as_ref()
                    .unwrap()
                    .delta_stats()
                    .retained_keys,
                0
            );

            run.transition_census.as_mut().unwrap().source(short_index);
            assert_eq!(
                bound.visit_named(&short, &mut run, |run, edge| {
                    meter.charge()?;
                    let _ = run.states.row(&edge.target)?;
                    Ok(ControlFlow::<()>::Continue(()))
                }),
                Ok(ControlFlow::Continue(()))
            );
            assert_eq!(
                run.transition_census
                    .as_ref()
                    .unwrap()
                    .delta_stats()
                    .retained_keys,
                1
            );

            run.transition_census.as_mut().unwrap().source(long_index);
            assert_eq!(traverse(&mut run, &long), fresh);
            let stats = run.transition_census.as_ref().unwrap().delta_stats();
            assert_eq!(stats.hits, 1);
            assert_eq!(stats.replayed_edges, stop_after as u64);
        }
    }
}
