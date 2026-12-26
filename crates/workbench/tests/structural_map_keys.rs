use model_workbench::{DiagnosticKind, Outcome, check, prepare, satisfiability};
use model_workbench_core::{Value, ValueRef};

#[test]
fn symbolic_lookup_matches_every_tiny_key_and_map_assignment() {
    for (declaration, key_sort, expression, count) in [
        ("", "Bool", "key", 8),
        ("", "Bool", "not key", 8),
        ("enum Key { A, B }", "Key", "key", 8),
        ("enum Key { A }", "Key", "key", 2),
    ] {
        let document = prepare(&format!(
            "model Lookup {{
                {declaration}
                const flags: TotalMap<{key_sort},Bool>
                const key: {key_sort}
                predicate Target = flags[{expression}]
                scenario S {{}}
                find instance Target in S
            }}"
        ))
        .unwrap();

        let formula = satisfiability::compile(&document, "S", "Target").unwrap();
        assert!(formula.variables <= 12);
        let mut seen = Vec::new();
        let mut found = 0;
        for bits in 0..(1_u32 << formula.variables) {
            let assignment: Vec<_> = (0..formula.variables)
                .map(|bit| bits & (1 << bit) != 0)
                .collect();
            let Some(values) = formula.decode_values(&assignment, false) else {
                continue;
            };
            let [map, key] = values.as_slice() else {
                panic!("expected complete map and key bindings");
            };
            let ValueRef::Map(entries) = map.kind() else {
                panic!("expected a total map");
            };
            let selected = if expression == "not key" {
                let ValueRef::Bool(value) = key.kind() else {
                    panic!("expected a Boolean key");
                };
                Value::Bool(!value)
            } else {
                key.clone()
            };
            let target = entries.get(&selected) == Some(&Value::Bool(true));
            assert_eq!(formula.decode_values(&assignment, true).is_some(), target);
            if target {
                assert_eq!(
                    formula.verify_match(&document, &assignment, None).unwrap(),
                    Outcome::InstanceFound
                );
                found += 1;
            }
            assert!(
                !seen.contains(&values),
                "auxiliary variables have one extension"
            );
            seen.push(values);
        }
        assert_eq!(seen.len(), count);
        assert_eq!(found, count / 2);
        assert_eq!(
            check(&document, "S", "Target", None).unwrap().outcome,
            Outcome::InstanceFound
        );
    }
}

#[test]
fn symbolic_lookup_does_not_supply_a_key_in_an_empty_domain() {
    let document = prepare(
        "model Empty {
            sig Key
            const flags: TotalMap<Key,Bool>
            const key: Key
            predicate Target = not flags[key]
            scenario S { scope Key = exactly 0 }
            find instance Target in S
        }",
    )
    .unwrap();
    let formula = satisfiability::compile(&document, "S", "Target").unwrap();
    assert_eq!(formula.variables, 1);
    assert!(formula.decode_values(&[true], false).is_none());
    assert!(formula.decode_values(&[true], true).is_none());
    assert_eq!(
        check(&document, "S", "Target", None).unwrap_err().kind,
        DiagnosticKind::NoInstance
    );
}

#[test]
fn symbolic_non_boolean_map_results_remain_outside_the_certified_fragment() {
    let document = prepare(
        "model NonBoolean {
            enum Key { A, B }
            const values: TotalMap<Key,Key>
            const key: Key
            predicate Target = values[key] == A
            scenario S {}
            find instance Target in S
        }",
    )
    .unwrap();
    let Err(error) = satisfiability::compile(&document, "S", "Target") else {
        panic!("symbolic non-Boolean lookup is not supported");
    };
    assert_eq!(error.kind, DiagnosticKind::Unsupported);
    assert_eq!(
        check(&document, "S", "Target", None).unwrap().outcome,
        Outcome::InstanceFound
    );
}

#[test]
fn symbolic_signature_keys_preserve_fixed_entries_and_facts() {
    for (allowed, expected) in [
        ("key == local", Some(Outcome::InstanceFound)),
        ("key == remote", Some(Outcome::InstanceNotFound)),
        ("false", None),
    ] {
        let document = prepare(&format!(
            "model Routing {{
                sig Worker
                const available: TotalMap<Worker,Bool>
                const key: Worker
                predicate Target = available[key]
                scenario S {{
                    scope Worker = {{local, remote}}
                    bind available = {{local: true, remote: false}}
                }}
                fact Allowed = {allowed}
                find instance Target in S
            }}"
        ))
        .unwrap();

        let formula = satisfiability::compile(&document, "S", "Target").unwrap();
        assert!(formula.variables <= 6);
        let mut counts = (0, 0);
        for bits in 0..(1_u32 << formula.variables) {
            let assignment: Vec<_> = (0..formula.variables)
                .map(|bit| bits & (1 << bit) != 0)
                .collect();
            counts.0 += usize::from(formula.decode_values(&assignment, false).is_some());
            counts.1 += usize::from(formula.decode_values(&assignment, true).is_some());
        }
        let ordinary = check(&document, "S", "Target", None);
        if let Some(expected) = expected {
            assert_eq!(ordinary.unwrap().outcome, expected);
            assert_eq!(counts, (1, usize::from(expected == Outcome::InstanceFound)));
        } else {
            assert_eq!(ordinary.unwrap_err().kind, DiagnosticKind::NoInstance);
            assert_eq!(counts, (0, 0));
        }
    }
}

#[test]
fn a_wide_fixed_map_can_rule_out_every_symbolic_key() {
    let keys: Vec<_> = (0..255).map(|i| format!("w{i}")).collect();
    let scope = keys.join(", ");
    let entries = keys
        .iter()
        .map(|worker| format!("{worker}: false"))
        .collect::<Vec<_>>()
        .join(", ");
    let document = prepare(&format!(
        "model Availability {{
            sig Worker
            const available: TotalMap<Worker,Bool>
            const key: Worker
            predicate Target = available[key]
            scenario S {{
                scope Worker = {{{scope}}}
                bind available = {{{entries}}}
            }}
            find instance Target in S
        }}"
    ))
    .unwrap();
    let formula = satisfiability::compile(&document, "S", "Target").unwrap();
    assert_eq!(formula.target, -1);
    assert_eq!(
        check(&document, "S", "Target", None).unwrap().outcome,
        Outcome::InstanceNotFound
    );
}
