//! Reusing a checked template cannot reuse a different query's certificate.
use model_workbench_core::{
    Diagnostic, Expr, Meter, Read, Sort, StaticTemplate, StaticVerdict, Value,
};
fn literal(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}
#[test]
fn each_generated_query_is_certified_but_concrete_pins_remain_query_independent() {
    let atom = Sort::Atom {
        name: "V".into(),
        size: 2,
    };
    let template = || {
        StaticTemplate {
            constants: vec![(
                Sort::Map(Box::new(atom.clone()), Box::new(Sort::Bool)),
                None,
            )],
            facts: vec![Expr::AllDistinct(vec![Expr::Read(Read::Constant(0))])],
        }
        .check()
        .unwrap()
    };
    let query = Expr::Get(
        Box::new(Expr::Read(Read::Constant(0))),
        Box::new(Expr::Literal(atom.clone(), Value::Atom("V".into(), 0))),
    );
    let generic = template();
    let StaticVerdict::Found(pin) = generic.run(&query, &Meter::new(None)).verdict else {
        panic!("labeled distinguishing witness")
    };
    let mut canonical = template();
    canonical
        .set_canonical_rows(&[0], &literal(true), &Meter::new(None))
        .unwrap();
    assert_eq!(
        canonical.run(&query, &Meter::new(None)).verdict,
        StaticVerdict::Invalid(Diagnostic::InvalidRead)
    );
    assert!(matches!(
        canonical.run(&literal(true), &Meter::new(None)).verdict,
        StaticVerdict::Found(_)
    ));
    assert_eq!(
        canonical.run(&literal(false), &Meter::new(None)).verdict,
        StaticVerdict::Unreachable
    );
    assert_eq!(
        canonical
            .run_pinned(&query, &pin, &Meter::new(None))
            .verdict,
        StaticVerdict::Found(pin)
    );
    assert_eq!(
        canonical.run(&literal(true), &Meter::new(Some(0))).verdict,
        StaticVerdict::Cutoff
    );
}
