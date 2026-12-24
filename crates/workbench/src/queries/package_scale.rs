//! Shared source fixture for the structural search scale checks.

use crate::{DEFAULT_WORK_LIMIT, DiagnosticKind, Outcome, Value, check, check_instance, prepare};

const PACKAGES: &str = include_str!("../../../../examples/archive/legacy/packages.model");

#[derive(Clone, Copy)]
pub(super) struct PackageScope {
    pub(super) packages: usize,
    pub(super) names: usize,
    pub(super) versions: usize,
}

impl PackageScope {
    pub(super) const THREE: Self = Self {
        packages: 3,
        names: 2,
        versions: 2,
    };
    pub(super) const FOUR: Self = Self {
        packages: 4,
        names: 3,
        versions: 2,
    };
    pub(super) const FIVE: Self = Self {
        packages: 5,
        names: 3,
        versions: 3,
    };

    pub(super) fn source(self) -> String {
        let original = PACKAGES
            .trim_end()
            .strip_suffix('}')
            .expect("model closing brace");
        let mut source = original.replace("exactly 3", &format!("exactly {}", self.packages));
        if self.names == 3 {
            source = source.replace("enum Name { App, Lib }", "enum Name { App, Lib, Util }");
        }
        if self.versions == 3 {
            source = source.replace("enum Version { V1, V2 }", "enum Version { V1, V2, V3 }");
        }
        source.push_str(
            "\n  predicate AnyCatalog = true
  predicate NoCatalog = false
  find instance AnyCatalog in guarded
  find instance NoCatalog in guarded
  find instance VersionClash in guarded
}\n",
        );
        source
    }
}

#[test]
fn ordered_prefix_pruning_reaches_first_catalog_at_larger_scopes() {
    for (scope, entered) in [(PackageScope::FOUR, 70), (PackageScope::FIVE, 1_019)] {
        let doc = prepare(&scope.source()).unwrap();
        let report = check(&doc, "guarded", "AnyCatalog", None).unwrap();
        assert_eq!(report.outcome, Outcome::InstanceFound);
        assert_eq!(report.stats.admissible_instances, 1);
        assert_eq!(report.stats.candidates_started, entered);
        assert!(report.stats.work < DEFAULT_WORK_LIMIT);
        assert!(report.instance.unwrap().bindings.iter().any(|binding| {
            binding.name == "requires" && binding.value == Value::Set(Vec::new())
        }));
    }
}

#[test]
fn relabeling_a_fixed_package_catalog_changes_its_pin() {
    let doc = prepare(PACKAGES).unwrap();
    let original = check(&doc, "fixture", "InstalledDependencies", None).unwrap();
    let mut pin = original.instance.unwrap();
    let unchanged = check_instance(&doc, "fixture", "InstalledDependencies", &pin, None).unwrap();
    assert_eq!(unchanged.outcome, Outcome::Violation);
    assert_eq!(unchanged.witness, original.witness);
    let swap = |value: &mut Value| {
        if let Value::Atom(atom) = value {
            atom.name = match atom.name.as_str() {
                "app" => "lib1".to_owned(),
                "lib1" => "app".to_owned(),
                _ => return,
            };
        }
    };
    for binding in &mut pin.bindings {
        match &mut binding.value {
            Value::Map(entries) => {
                for (key, _) in entries.iter_mut() {
                    swap(key);
                }
                entries.sort_by(|(left, _), (right, _)| left.cmp(right));
            }
            Value::Set(entries) => {
                for entry in entries.iter_mut() {
                    let Value::Record(endpoints) = entry else {
                        panic!("expected an edge tuple");
                    };
                    endpoints.iter_mut().for_each(swap);
                }
                entries.sort();
            }
            _ => {}
        }
    }
    let error = check_instance(&doc, "fixture", "InstalledDependencies", &pin, None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("InvalidPinnedConstants"));
}
