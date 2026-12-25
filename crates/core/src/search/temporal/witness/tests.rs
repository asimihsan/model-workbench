use super::*;
use crate::expression::Current;
use crate::search::temporal::{graph::FairEvidence, scc::fair_component_with_storage};
use crate::search::{Run, states::tests::latches};
use crate::{Expr, Read, Sort};

fn lasso<'a>(
    bound: &Bound<'_>,
    run: &Run<'_>,
    graph: &Graph,
    response: &Response,
    active: bool,
    view: impl Fn(usize) -> Current<'a, Value>,
) -> Result<Option<Lasso>, Diagnostic> {
    let run = &run.graph_search();
    let bindings = [Value::Bool(active)];
    let suffix = Suffix::build_with_view(bound, run, graph, response, &bindings, view, |_, _| {})?;
    let evidence = FairEvidence::build(graph, &[], run.meter)?;
    let component = fair_component_with_storage(
        graph,
        &evidence,
        &suffix.allowed,
        run.meter,
        bound.storage.temporal_storage_mode(),
    )?;
    component
        .as_ref()
        .map(|part| suffix.lasso(bound, run, graph, part, 0, bindings.to_vec()))
        .transpose()
}

#[test]
fn borrowed_and_materialized_reads_preserve_lassos_errors_and_every_cutoff() {
    let model = latches(false);
    let bound = model.bind(&[]);
    let p = Expr::Read(Read::Current(0));
    let q = Expr::Read(Read::Current(1));
    let trigger = Expr::And(vec![Expr::Read(Read::Binding(0)), p.clone()]);
    let valid = Response {
        binders: vec![Sort::Bool],
        trigger: trigger.clone(),
        response: q.clone(),
    };
    // Destinations with P false can still require a lazy Q read. This
    // invalid read fails there, and stays unevaluated when no trigger fires.
    let invalid = Response {
        binders: vec![Sort::Bool],
        trigger,
        response: Expr::If(
            Box::new(p),
            Box::new(q),
            Box::new(Expr::Read(Read::Current(99))),
        ),
    };

    let compare = |response: &Response, active, limit| {
        let materialized = Meter::new(limit);
        let borrowed = Meter::new(limit);
        let setup = Meter::new(None);
        let mut run = Run::new(&setup);
        let graph = Graph::build(&bound, &mut run).unwrap();
        let flat: Vec<_> = run.states.iter().collect();
        run.meter = &materialized;
        let expected = lasso(&bound, &run, &graph, response, active, |index| {
            Current::Slice(&flat[index])
        });
        run.meter = &borrowed;
        let actual = lasso(&bound, &run, &graph, response, active, |index| {
            run.states.view(index)
        });
        assert_eq!(actual, expected);
        assert_eq!(borrowed.work(), materialized.work());
        (actual, borrowed.work())
    };

    for (response, active) in [(&valid, true), (&invalid, false), (&invalid, true)] {
        let (result, full) = compare(response, active, None);
        match (std::ptr::eq(response, &invalid), active) {
            (false, true) => assert!(matches!(result, Ok(Some(_)))),
            (true, false) => assert_eq!(result, Ok(None)),
            (true, true) => assert_eq!(result, Err(Diagnostic::InvalidRead)),
            (false, false) => unreachable!(),
        }
        for cap in 0..=full {
            let _ = compare(response, active, Some(cap));
        }
    }
}
