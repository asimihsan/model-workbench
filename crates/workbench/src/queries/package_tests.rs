use std::{collections::BTreeSet, ops::ControlFlow};

use super::*;
use crate::{State, Value, prepare};

const PACKAGES: &str = include_str!("../../../../examples/pip/packages.model");
const EXHAUSTIVE_LIMIT: u64 = 100_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Catalog {
    names: u8,
    versions: u8,
    edges: u16,
}

#[derive(Default)]
struct Oracle {
    admissible: BTreeSet<Catalog>,
    clashes: BTreeSet<Catalog>,
    legacy_failures: BTreeSet<Catalog>,
    guarded_failures: BTreeSet<Catalog>,
    guarded_useful: BTreeSet<Catalog>,
}

impl Catalog {
    fn name(self, i: usize) -> u8 {
        (self.names >> i) & 1
    }

    fn dependencies(self) -> [u8; 3] {
        let mut closure = std::array::from_fn::<_, 3, _>(|i| ((self.edges >> (3 * i)) & 7) as u8);
        for via in 0..3 {
            for from in 0..3 {
                if closure[from] & (1 << via) != 0 {
                    closure[from] |= closure[via];
                }
            }
        }
        closure
    }

    fn atoms(bits: u8) -> impl Iterator<Item = usize> {
        (0..3).filter(move |i| bits & (1 << i) != 0)
    }

    fn same_name(self, left: usize, right: usize) -> bool {
        self.name(left) == self.name(right)
    }

    fn admissible(self, dependencies: &[u8; 3]) -> bool {
        for (i, &required) in dependencies.iter().enumerate() {
            if required & (1 << i) != 0 {
                return false;
            }
            for j in 0..i {
                if self.same_name(i, j) && (self.versions >> i) & 1 == (self.versions >> j) & 1 {
                    return false;
                }
            }
            let closure = required | (1 << i);
            if Self::atoms(closure)
                .any(|a| Self::atoms(closure).any(|b| a != b && self.same_name(a, b)))
            {
                return false;
            }
        }
        true
    }

    fn clashes(self, dependencies: &[u8; 3]) -> bool {
        dependencies.iter().any(|&required| {
            Self::atoms(required).any(|i| (0..3).any(|j| i != j && self.same_name(i, j)))
        })
    }

    fn complete(installed: u8, dependencies: &[u8; 3]) -> bool {
        Self::atoms(installed).all(|i| dependencies[i] & !installed == 0)
    }

    fn reachable(self, dependencies: &[u8; 3], guarded: bool) -> u8 {
        let mut reached = 1u8;
        loop {
            let mut next = reached;
            for installed in 0..8 {
                if reached & (1 << installed) == 0 {
                    continue;
                }
                for add in Self::atoms(!installed) {
                    let closure = dependencies[add] | (1 << add);
                    let keep = Self::atoms(installed)
                        .filter(|&old| Self::atoms(closure).all(|new| !self.same_name(old, new)))
                        .fold(0, |set, i| set | (1 << i));
                    let target = closure | keep;
                    if !guarded || Self::complete(target, dependencies) {
                        next |= 1 << target;
                    }
                }
            }
            if next == reached {
                return reached;
            }
            reached = next;
        }
    }

    fn from_bindings(bindings: &State) -> Self {
        let field = |name: &str| {
            &bindings
                .iter()
                .find(|binding| binding.name == name)
                .unwrap()
                .value
        };
        let bits = |name, one| {
            let Value::Map(entries) = field(name) else {
                panic!("missing {name} map")
            };
            entries.iter().fold(0, |bits, (key, value)| {
                bits | (u8::from(atom(value) == one) << package_index(key))
            })
        };
        let Value::Set(requires) = field("requires") else {
            panic!("missing requires relation")
        };
        let edges = requires.iter().fold(0, |edges, pair| {
            let Value::Record(values) = pair else {
                panic!("expected relation pair")
            };
            edges | (1 << (3 * package_index(&values[0]) + package_index(&values[1])))
        });
        Catalog {
            names: bits("name", "Lib"),
            versions: bits("version", "V2"),
            edges,
        }
    }
}

fn atom(value: &Value) -> &str {
    let Value::Atom(atom) = value else {
        panic!("expected atom: {value:?}")
    };
    &atom.name
}

fn package_index(value: &Value) -> usize {
    atom(value)
        .strip_prefix("@Package#")
        .unwrap()
        .parse()
        .unwrap()
}

fn oracle() -> Oracle {
    let mut result = Oracle::default();
    let mut raw = 0;
    for names in 0..8 {
        for versions in 0..8 {
            for edges in 0..512 {
                raw += 1;
                let catalog = Catalog {
                    names,
                    versions,
                    edges,
                };
                let deps = catalog.dependencies();
                if !catalog.admissible(&deps) {
                    continue;
                }
                result.admissible.insert(catalog);
                let clash = catalog.clashes(&deps);
                if clash {
                    result.clashes.insert(catalog);
                }
                for (guarded, failures) in [
                    (false, &mut result.legacy_failures),
                    (true, &mut result.guarded_failures),
                ] {
                    let reached = catalog.reachable(&deps, guarded);
                    if (0..8).any(|set| reached & (1 << set) != 0 && !Catalog::complete(set, &deps))
                    {
                        failures.insert(catalog);
                    }
                    if clash
                        && guarded
                        && (0..8).any(|set| {
                            reached & (1 << set) != 0 && Catalog::atoms(set).any(|i| deps[i] != 0)
                        })
                    {
                        result.guarded_useful.insert(catalog);
                    }
                }
            }
        }
    }
    assert_eq!(raw, 32_768);
    result
}

fn admitted(document: &Document, scenario: &str) -> Vec<Instance> {
    let selected = elaborate(document.tree.root(), scenario, "InstalledDependencies").unwrap();
    let SelectedQuery::Behavior { model, .. } = &selected.plan else {
        panic!("behavior")
    };
    let mut instances = Vec::new();
    let meter = core::Meter::new(Some(EXHAUSTIVE_LIMIT));
    let result = model
        .visit_admissible(&meter, |values| {
            instances.push(report::instance(&selected, values.to_vec()));
            Ok(ControlFlow::<()>::Continue(()))
        })
        .unwrap();
    assert!(matches!(result, ControlFlow::Continue(())));
    instances
}

#[test]
fn package_sweep_matches_independent_assignment_and_behavior_sets() {
    let expected = oracle();
    assert_eq!(expected.admissible.len(), 144);
    assert_eq!(expected.clashes.len(), 48);
    assert_eq!(expected.legacy_failures, expected.clashes);
    assert!(expected.guarded_failures.is_empty());
    assert_eq!(expected.guarded_useful, expected.clashes);

    let document = prepare(PACKAGES).unwrap();
    let guarded = check(&document, "guarded", "InstalledDependencies", None).unwrap();
    assert_eq!(guarded.outcome, Outcome::Holds);
    assert_eq!(guarded.stats.admissible_instances, 144);
    let mut expected_order = expected.admissible.iter().copied().collect::<Vec<_>>();
    // The rightmost package map entry varies fastest, while the oracle stores
    // that entry in the highest bit of each map.
    expected_order.sort_by_key(|catalog| {
        (
            catalog.names.reverse_bits(),
            catalog.versions.reverse_bits(),
            catalog.edges,
        )
    });
    let mut clashes = BTreeSet::new();
    let mut legacy_failures = BTreeSet::new();
    let mut guarded_failures = BTreeSet::new();
    let mut guarded_useful = BTreeSet::new();
    for scenario in ["inferred", "guarded"] {
        let candidates = admitted(&document, scenario);
        assert_eq!(candidates.len(), expected.admissible.len());
        let actual = candidates
            .iter()
            .map(|pin| Catalog::from_bindings(&pin.bindings))
            .collect::<Vec<_>>();
        assert_eq!(expected_order, actual);
        for pin in &candidates {
            let key = Catalog::from_bindings(&pin.bindings);
            let outcome = |property| {
                check_instance(&document, scenario, property, pin, None)
                    .unwrap()
                    .outcome
            };
            if scenario == "inferred" {
                match outcome("VersionClash") {
                    Outcome::InstanceFound => {
                        clashes.insert(key);
                    }
                    Outcome::InstanceNotFound => {}
                    other => panic!("{key:?}: {other:?}"),
                }
            } else {
                match outcome("CanInstall") {
                    Outcome::Found => {
                        guarded_useful.insert(key);
                    }
                    Outcome::Unreachable => {}
                    other => panic!("{key:?}: {other:?}"),
                }
            }
            match outcome("InstalledDependencies") {
                Outcome::Violation => {
                    let failures = if scenario == "guarded" {
                        &mut guarded_failures
                    } else {
                        &mut legacy_failures
                    };
                    failures.insert(key);
                }
                Outcome::Holds => {}
                other => panic!("{key:?}: {other:?}"),
            }
        }
    }
    assert_eq!(clashes, expected.clashes);
    assert_eq!(legacy_failures, expected.legacy_failures);
    assert_eq!(guarded_failures, expected.guarded_failures);
    assert_eq!(guarded_useful, expected.guarded_useful);
}
