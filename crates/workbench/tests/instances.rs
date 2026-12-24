use model_workbench::{
    DEFAULT_WORK_LIMIT, DiagnosticKind, Outcome, check, check_instance, encode_trace, prepare,
    replay,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

const PACKAGES: &str = include_str!("../../../examples/pip/packages.model");

#[test]
fn package_queries_work_end_to_end_and_show_phase_work() {
    let document = prepare(PACKAGES).unwrap();
    let structural = check(&document, "inferred", "VersionClash", None).unwrap();
    assert_eq!(structural.outcome, Outcome::InstanceFound);
    assert_eq!(structural.stats.transition_work, 0);
    assert!(structural.witness.is_none());

    let pin = structural.instance.unwrap();
    let legacy =
        check_instance(&document, "inferred", "InstalledDependencies", &pin, None).unwrap();
    assert_eq!(legacy.outcome, Outcome::Violation);
    assert_eq!(
        legacy.stats.work,
        legacy.stats.structural_work + legacy.stats.transition_work
    );
    assert_eq!(legacy.instance.as_ref(), Some(&pin));
    assert_eq!(
        replay(&document, &encode_trace(&legacy).unwrap(), None)
            .unwrap()
            .instance,
        pin
    );

    let guarded = check(&document, "guarded", "InstalledDependencies", None).unwrap();
    assert_eq!(guarded.outcome, Outcome::Holds);
    // Cycle prefixes reduce entry below the prior whole-relation visitor.
    assert!(guarded.stats.candidates_started < 24 * 512 + 40);
    assert_eq!(guarded.stats.admissible_instances, 144);
    assert!(guarded.stats.work < DEFAULT_WORK_LIMIT);
    assert!(guarded.stats.structural_work > 0);
    assert!(guarded.stats.transition_work > 0);
    assert_eq!(
        guarded.stats.work,
        guarded.stats.structural_work + guarded.stats.transition_work
    );
    eprintln!(
        "package exhaustive structural={} transition={} states={}",
        guarded.stats.structural_work, guarded.stats.transition_work, guarded.stats.states
    );
    let limit = guarded.stats.work - 1;
    let cutoff = check(&document, "guarded", "InstalledDependencies", Some(limit)).unwrap();
    assert_eq!(cutoff.outcome, Outcome::Cutoff);
    assert_eq!(cutoff.stats.work, limit);
}

#[test]
fn pin_and_empty_axes_have_distinct_results() {
    let source = "model M {
        sig Empty
        const flag: Bool
        const impossible: Empty
        predicate P = true
        scenario S { scope Empty = exactly 0 }
        find instance P in S
    }";
    let document = prepare(source).unwrap();
    assert_eq!(
        check(&document, "S", "P", None).unwrap_err().kind,
        DiagnosticKind::NoInstance
    );
    let source = source
        .replace("const impossible: Empty", "const only: Set<Empty>")
        .replace("exactly 0 }", "exactly 0 bind flag = true bind only = {} }");
    let document = prepare(&source).unwrap();
    let report = check(&document, "S", "P", None).unwrap();
    assert_eq!(report.outcome, Outcome::InstanceFound);
    assert_eq!(report.stats.candidates_started, 1);
    let mut pin = report.instance.unwrap();
    pin.scope.get_mut("Empty").unwrap().push("invented".into());
    assert_eq!(
        check_instance(&document, "S", "P", &pin, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::Input
    );
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn small_products_match_cartesian_and_transition_oracle(
        n in 0usize..=2,
        fixed_a in proptest::option::of(any::<bool>()),
        fixed_b in proptest::option::of(any::<bool>()),
        fixed_edges in any::<bool>(),
    ) {
        let bind = |label, value: Option<bool>| value.map(|b| format!("bind {label} = {b}")).unwrap_or_default();
        let source = format!("model M {{
            sig Node
            const a: Bool const b: Bool const edges: Rel<Node, Node>
            fact Constraint = a implies b
            var reached: Bool
            init {{ reached == false and b }}
            action advance() when a and not reached {{ reached := true }}
            predicate Catalog = a and (any x in Node: any y in Node: (x, y) in edges)
            predicate Goal = reached
            invariant Safe = not reached
            scenario S {{ scope Node = exactly {n} {} {} {} }}
            find instance Catalog in S
            find reachable Goal in S
            check Safe in S
        }}", bind("a", fixed_a), bind("b", fixed_b), if fixed_edges { "bind edges = {}" } else { "" });
        let document = prepare(&source).unwrap();
        let mut admissible = 0;
        let mut initialized = false;
        let mut static_match = false;
        let mut reachable = false;
        for a in [false, true] {
            for b in [false, true] {
                for mask in 0..(1 << (n * n)) {
                    if fixed_a.is_some_and(|x| x != a)
                        || fixed_b.is_some_and(|x| x != b)
                        || (fixed_edges && mask != 0)
                        || (a && !b) {
                        continue;
                    }
                    admissible += 1;
                    initialized |= b;
                    static_match |= a && mask != 0;
                    // An initial false state exists iff b. The only edge to true is enabled iff a.
                    reachable |= b && a;
                }
            }
        }
        let structural = check(&document, "S", "Catalog", None);
        let behavioral = check(&document, "S", "Goal", None);
        let safety = check(&document, "S", "Safe", None);
        if admissible == 0 {
            for result in [structural, behavioral, safety] {
                prop_assert_eq!(result.unwrap_err().kind, DiagnosticKind::NoInstance);
            }
        } else {
            let structural = structural.unwrap();
            prop_assert_eq!(structural.outcome, if static_match { Outcome::InstanceFound } else { Outcome::InstanceNotFound });
            if !static_match {
                prop_assert_eq!(structural.stats.admissible_instances, admissible);
            }
            if !initialized {
                prop_assert_eq!(behavioral.unwrap_err().kind, DiagnosticKind::NoInitialState);
                prop_assert_eq!(safety.unwrap_err().kind, DiagnosticKind::NoInitialState);
            } else {
                for (report, found, miss) in [(behavioral.unwrap(), Outcome::Found, Outcome::Unreachable), (safety.unwrap(), Outcome::Violation, Outcome::Holds)] {
                    prop_assert_eq!(report.outcome, if reachable { found } else { miss });
                    prop_assert_eq!(report.stats.work, report.stats.structural_work + report.stats.transition_work);
                    if reachable {
                        let bytes = encode_trace(&report).unwrap();
                        let replayed = replay(&document, &bytes, None).unwrap();
                        prop_assert_eq!(Some(replayed.instance), report.instance);
                    } else {
                        prop_assert_eq!(report.stats.admissible_instances, admissible);
                    }
                }
            }
        }
    }
}

#[test]
fn an_empty_axis_dominates_an_unsupported_width_in_either_order() {
    for constants in [
        "const empty: Empty const wide: Set<Wide>",
        "const wide: Set<Wide> const empty: Empty",
    ] {
        let source = format!(
            "model M {{
            sig Empty sig Wide
            {constants}
            init {{ true }}
            predicate Catalog = true
            invariant Safe = true
            scenario S {{ scope Empty = exactly 0 scope Wide = exactly 32 }}
            find instance Catalog in S
            check Safe in S
        }}"
        );
        let document = prepare(&source).unwrap();
        for property in ["Catalog", "Safe"] {
            assert_eq!(
                check(&document, "S", property, None).unwrap_err().kind,
                DiagnosticKind::NoInstance
            );
        }
    }
}

#[test]
fn pinned_generated_atoms_resolve_at_the_highest_ordinal() {
    use model_workbench::{Atom, Binding, Instance, Value};
    let document = prepare(
        "model M {
        sig A
        const sequence: Seq<A, 4095>
        predicate Catalog = true
        scenario S { scope A = exactly 4096 }
        find instance Catalog in S
    }",
    )
    .unwrap();
    let atom = Value::Atom(Atom {
        sort: "A".into(),
        name: "@A#4095".into(),
    });
    let mut pin = Instance {
        scope: [("A".into(), (0..4096).map(|i| format!("@A#{i}")).collect())].into(),
        bindings: vec![Binding {
            name: "sequence".into(),
            value: Value::Seq(vec![atom; 4095]),
        }],
    };
    let report = check_instance(&document, "S", "Catalog", &pin, Some(10_000)).unwrap();
    assert_eq!(report.outcome, Outcome::InstanceFound);
    assert_eq!(report.instance.as_ref(), Some(&pin));
    let Value::Seq(items) = &mut pin.bindings[0].value else {
        unreachable!()
    };
    items[0] = Value::Atom(Atom {
        sort: "A".into(),
        name: "@A#04095".into(),
    });
    assert_eq!(
        check_instance(&document, "S", "Catalog", &pin, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::Input
    );
}
