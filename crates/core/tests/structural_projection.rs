//! Projection controls that require exact errors and work boundaries.

use std::sync::Arc;

use model_workbench_core::{
    Diagnostic, DomainError, Expr, Meter, Read, Sort, StaticTemplate, StaticVerdict, Value,
};

fn relation(size: usize) -> Sort {
    let item = Sort::Atom {
        name: "Item".into(),
        size,
    };
    Sort::Set(Box::new(Sort::Record(vec![item.clone(), item])))
}

fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn constant(index: usize) -> Expr {
    Expr::Read(Read::Constant(index))
}

#[test]
fn projection_reduces_unread_relation_work_and_respects_exact_cutoff() {
    let model = StaticTemplate {
        constants: vec![(relation(2), None), (Sort::Bool, None)],
        facts: Vec::new(),
    }
    .check()
    .unwrap();
    let query = Expr::And(vec![constant(1), Expr::Not(Box::new(constant(1)))]);
    let original = model.run(&query, &Meter::new(None));
    let projected = model.run_projecting_unused(&query, &Meter::new(None));
    assert_eq!(original.verdict, StaticVerdict::Unreachable);
    assert_eq!(projected.verdict, original.verdict);
    assert_eq!(original.instances.candidates, 32);
    assert_eq!(projected.instances.candidates, 2);
    assert!(projected.work < original.work);
    for limit in [0, projected.work - 1, projected.work] {
        let bounded = model.run_projecting_unused(&query, &Meter::new(Some(limit)));
        assert_eq!(bounded.work, limit);
        assert_eq!(
            bounded.verdict,
            if limit < projected.work {
                StaticVerdict::Cutoff
            } else {
                StaticVerdict::Unreachable
            }
        );
    }
}

#[test]
fn projection_preserves_empty_populations_and_validation_errors() {
    let query = boolean(true);
    let empty = Sort::Atom {
        name: "Empty".into(),
        size: 0,
    };
    for (constants, expected) in [
        (
            vec![(relation(6), None), (empty, None)],
            StaticVerdict::NoInstance,
        ),
        (
            vec![(relation(6), None)],
            StaticVerdict::Invalid(Diagnostic::Domain(DomainError::CardinalityOverflow)),
        ),
    ] {
        let model = StaticTemplate {
            constants,
            facts: Vec::new(),
        }
        .check()
        .unwrap();
        assert_eq!(model.run(&query, &Meter::new(None)).verdict, expected);
        assert_eq!(
            model
                .run_projecting_unused(&query, &Meter::new(None))
                .verdict,
            expected
        );
    }
}

#[test]
fn projection_retains_eager_argument_errors_and_transitive_reads() {
    let model = StaticTemplate {
        constants: vec![
            (relation(2), None),
            (Sort::Seq(Box::new(Sort::Bool), 1), None),
            (Sort::Bool, None),
        ],
        facts: Vec::new(),
    }
    .check()
    .unwrap();
    let eager = Expr::Call(
        vec![Expr::Head(Box::new(constant(1)))],
        Arc::new(boolean(true)),
    );
    for report in [
        model.run(&eager, &Meter::new(None)),
        model.run_projecting_unused(&eager, &Meter::new(None)),
    ] {
        assert_eq!(
            report.verdict,
            StaticVerdict::EvaluationError(Diagnostic::EmptyHead)
        );
    }

    let body = Expr::Call(Vec::new(), Arc::new(constant(2)));
    let original = model.run(&body, &Meter::new(None));
    let projected = model.run_projecting_unused(&body, &Meter::new(None));
    assert!(matches!(original.verdict, StaticVerdict::Found(_)));
    assert_eq!(original.verdict, projected.verdict);
}

#[test]
fn projected_limits_distinguish_width_from_materialized_value_size() {
    let singleton = Sort::Atom {
        name: "Singleton".into(),
        size: 1,
    };
    let key = Sort::Atom {
        name: "Key".into(),
        size: model_workbench_core::MAX_VALUE_NODES,
    };
    let materialization_limit = Sort::Map(Box::new(key), Box::new(singleton));
    for (sort, error) in [
        (relation(6), DomainError::CardinalityOverflow),
        (materialization_limit, DomainError::MaterializationLimit),
    ] {
        let model = StaticTemplate {
            constants: vec![(Sort::Bool, Some(Value::Bool(true))), (sort, None)],
            facts: Vec::new(),
        }
        .check()
        .unwrap();
        let report = model.run_projecting_unused(&boolean(true), &Meter::new(None));
        assert_eq!(report.axis_error, Some((1, error)));
        assert_eq!(
            report.verdict,
            StaticVerdict::Invalid(Diagnostic::Domain(error))
        );
        assert_eq!(report.instances.candidates, 0);
    }
}
