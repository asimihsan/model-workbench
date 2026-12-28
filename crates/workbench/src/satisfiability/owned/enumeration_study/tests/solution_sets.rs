use std::collections::BTreeSet;

use super::*;

type Arrangement = (usize, [bool; 2], Option<bool>);

fn solution_set(
    doc: &crate::Document,
    artifacts: Vec<Vec<u8>>,
    workers: [&str; 2],
) -> BTreeSet<Arrangement> {
    let count = artifacts.len();
    let solutions: BTreeSet<_> = artifacts
        .into_iter()
        .map(|artifact| {
            let instance = decode_instance(doc, &artifact).unwrap();
            let binding = |name| {
                instance
                    .bindings
                    .iter()
                    .find(|binding| binding.name == name)
                    .map(|binding| &binding.value)
            };
            let index = |value: &Value| {
                let Value::Atom(atom) = value else {
                    panic!("expected a worker, got {value:?}");
                };
                assert_eq!(atom.sort, "Worker");
                workers.iter().position(|name| *name == atom.name).unwrap()
            };
            let boolean = |value: &Value| {
                let Value::Bool(value) = value else {
                    panic!("expected a Boolean, got {value:?}");
                };
                *value
            };
            let Value::Map(entries) = binding("ready").unwrap() else {
                panic!("expected a total map");
            };
            assert_eq!(entries.len(), 2);
            let mut ready = [None; 2];
            for (key, value) in entries {
                assert!(ready[index(key)].replace(boolean(value)).is_none());
            }
            (
                index(binding("selected").unwrap()),
                ready.map(Option::unwrap),
                binding("unused").map(boolean),
            )
        })
        .collect();
    assert_eq!(solutions.len(), count, "duplicate labeled arrangements");
    solutions
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn enumerators_preserve_the_complete_labeled_solution_set(
        pin in proptest::option::of(0usize..2),
        require_all in any::<bool>(),
        impossible in any::<bool>(),
        require_unready in any::<bool>(),
    ) {
        let mut expected = BTreeSet::new();
        let mut has_admissible = false;
        for selected in 0..2 {
            for ready in [[false, false], [false, true], [true, false], [true, true]] {
                if !impossible
                    && pin.is_none_or(|index| index == selected)
                    && (!require_all || ready.iter().all(|&value| value))
                    && (!require_unready || !ready[selected])
                {
                    has_admissible = true;
                    if ready[selected] {
                        expected.insert((selected, ready, None));
                    }
                }
            }
        }
        let expanded: BTreeSet<_> = expected.iter().flat_map(|&(worker, ready, _)| {
            [(worker, ready, Some(false)), (worker, ready, Some(true))]
        }).collect();
        for (workers, extra, redundant, expected) in [
            (["a", "b"], "", "", &expected),
            (["x", "y"], "", "fact Redundant = ready[selected] implies ready[selected]", &expected),
            (["x", "y"], "const unused: Bool", "", &expanded),
        ] {
            let [first, second] = workers;
            let binding = pin.map(|index| format!("bind selected = {}", workers[index])).unwrap_or_default();
            let source = format!(
                "model Assignment {{
                    sig Worker
                    const ready: TotalMap<Worker, Bool>
                    const selected: Worker
                    {extra}
                    fact Legal = {require_all} implies (all w in Worker: ready[w])
                    fact Possible = {possible}
                    fact Policy = {require_unready} implies not ready[selected]
                    {redundant}
                    predicate Available = ready[selected]
                    scenario S {{
                        scope Worker = {{{first}, {second}}}
                        {binding}
                    }}
                    find instance Available in S
                }}",
                possible = !impossible,
            );
            let doc = prepare(&source).unwrap();
            let ordinary = enumerate_instances(&doc, "S", "Available", None, cap(16), Some(500_000)).unwrap();
            let owned = enumerate_owned_study(&doc, "S", "Available", cap(16), 500_000).unwrap();
            let status = if has_admissible { EnumerationStatus::Exhausted } else { EnumerationStatus::NoInstance };
            prop_assert_eq!(&ordinary.status, &status);
            prop_assert_eq!(&owned.status, &status);
            prop_assert_eq!(&solution_set(&doc, ordinary.artifacts, workers), expected);
            prop_assert_eq!(&solution_set(&doc, owned.artifacts, workers), expected);
        }
    }
}
