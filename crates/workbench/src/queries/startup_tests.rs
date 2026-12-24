//! Independent DAG oracle and full pinned behavioral workflow.
use super::*;
use std::{collections::BTreeSet, ops::ControlFlow};
const SOURCE: &str = include_str!("../../../../examples/startup/startup.model");
fn dags() -> BTreeSet<u16> {
    (0..=u16::MAX)
        .filter(|&mask| {
            let mut reach = [[false; 4]; 4];
            for (a, row) in reach.iter_mut().enumerate() {
                for (b, item) in row.iter_mut().enumerate() {
                    *item = mask & (1 << (a * 4 + b)) != 0;
                }
            }
            for via in 0..4 {
                for a in 0..4 {
                    for b in 0..4 {
                        reach[a][b] |= reach[a][via] && reach[via][b];
                    }
                }
            }
            !(0..4).any(|i| reach[i][i])
        })
        .collect()
}
fn mask(values: &[core::Value]) -> u16 {
    let core::ValueRef::Set(edges) = values[0].kind() else {
        panic!("relation")
    };
    edges.iter().fold(0, |mask, pair| {
        let core::ValueRef::Record(pair) = pair.kind() else {
            panic!("pair")
        };
        let [a, b] = pair.as_slice() else {
            panic!("endpoints")
        };
        let core::ValueRef::Atom(_, a) = a.kind() else {
            panic!("from")
        };
        let core::ValueRef::Atom(_, b) = b.kind() else {
            panic!("to")
        };
        mask | (1 << (a * 4 + b))
    })
}
#[test]
fn saved_nonempty_graph_checks_both_policies_and_replays_finite_and_lasso() {
    let document = crate::prepare(SOURCE).unwrap();
    let found = check(&document, "Fair", "HasDependency", None).unwrap();
    let bytes = crate::encode_instance(&found).unwrap();
    let pin = crate::decode_instance(&document, &bytes).unwrap();
    assert_ne!(pin.bindings[0].value, crate::Value::Set(Vec::new()));
    assert_eq!(
        check_instance(&document, "Fair", "RunningDependencies", &pin, None)
            .unwrap()
            .outcome,
        Outcome::Holds
    );
    assert_eq!(
        check_instance(&document, "Fair", "AllStarted", &pin, None)
            .unwrap()
            .outcome,
        Outcome::Found
    );
    assert_eq!(
        check_instance(&document, "Fair", "EventuallyStarted", &pin, None)
            .unwrap()
            .outcome,
        Outcome::Holds
    );
    for (scenario, property) in [
        ("Fair", "UnsafeRunningDependencies"),
        ("Unfair", "EventuallyStarted"),
    ] {
        let report = check_instance(&document, scenario, property, &pin, None).unwrap();
        assert_eq!(report.outcome, Outcome::Violation);
        assert_eq!(report.lasso.is_some(), scenario == "Unfair");
        let trace = crate::encode_trace(&report).unwrap();
        let replayed = crate::replay(&document, &trace, None).unwrap();
        assert_eq!(replayed.instance, pin);
        assert_eq!(Some(replayed.witness), report.witness);
    }
}
#[test]
#[ignore = "release exhaustive startup acceptance"]
fn all_543_dags_have_safe_live_startup_and_542_have_an_unsafe_control() {
    let document = crate::prepare(SOURCE).unwrap();
    let selected = elaborate(document.tree.root(), "Fair", "NoGraph").unwrap();
    let SelectedQuery::Structural { model, .. } = &selected.plan else {
        panic!("static")
    };
    let meter = core::Meter::new(Some(5_000_000));
    let mut masks = BTreeSet::new();
    let mut unsafe_count = 0;
    let result = model.visit_admissible(&meter, |values| {
        let bits = mask(values);
        assert!(masks.insert(bits));
        let pin = report::instance(&selected, values.to_vec());
        for (property, expected) in [
            ("RunningDependencies", Outcome::Holds),
            ("AllStarted", Outcome::Found),
            ("EventuallyStarted", Outcome::Holds),
            (
                "UnsafeRunningDependencies",
                if bits == 0 {
                    Outcome::Holds
                } else {
                    Outcome::Violation
                },
            ),
        ] {
            let report = check_instance(&document, "Fair", property, &pin, None).unwrap();
            assert_eq!(
                report.outcome, expected,
                "mask={bits} property={property} stats={:?}",
                report.stats
            );
            if property == "UnsafeRunningDependencies" && bits != 0 {
                unsafe_count += 1;
                crate::replay(&document, &crate::encode_trace(&report).unwrap(), None).unwrap();
            }
        }
        Ok(ControlFlow::<()>::Continue(()))
    });
    assert_eq!(result, Ok(ControlFlow::Continue(())));
    assert_eq!(masks, dags());
    assert_eq!(masks.len(), 543);
    assert_eq!(unsafe_count, 542);
    eprintln!(
        "startup exhaustive graphs={} unsafe_failures={unsafe_count} generation_work={}",
        masks.len(),
        meter.work()
    );
}
