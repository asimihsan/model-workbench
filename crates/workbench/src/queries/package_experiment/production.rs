//! Production generation compared with independent labeled and orbit oracles.
use super::*;
use std::ops::ControlFlow;

fn source(scope: PackageScope) -> String {
    scope.source().replace(
        "all p in Package: all q in Package:\n      (name[p] == name[q] and version[p] == version[q]) implies p == q",
        "allDistinct(name, version)",
    ).replace("all p in Package: not (p in dependencies(p))", "acyclic(requires)")
}
fn catalog(values: &[core::Value], width: usize, scope: PackageScope) -> Catalog {
    let ordinal = |value: &core::Value, radix| {
        let core::ValueRef::Map(entries) = value.kind() else {
            panic!("map")
        };
        encode(
            &entries
                .values()
                .map(|value| {
                    let core::ValueRef::Atom(_, i) = value.kind() else {
                        panic!("atom")
                    };
                    i
                })
                .collect::<Vec<_>>(),
            radix,
        )
    };
    let core::ValueRef::Set(edges) = values[2].kind() else {
        panic!("relation")
    };
    let mask = edges.iter().fold(0, |mask, value| {
        let core::ValueRef::Record(pair) = value.kind() else {
            panic!("pair")
        };
        let [left, right] = pair.as_slice() else {
            panic!("endpoints")
        };
        let (core::ValueRef::Atom(_, a), core::ValueRef::Atom(_, b)) = (left.kind(), right.kind())
        else {
            panic!("endpoints")
        };
        mask | edge(width, a, b)
    });
    Catalog {
        names: ordinal(&values[0], scope.names),
        versions: ordinal(&values[1], scope.versions),
        edges: mask,
    }
}
fn run(
    scope: PackageScope,
    mode: core::GenerationMode,
    representatives: bool,
    limit: u64,
) -> Trial {
    let document = prepare(&source(scope)).unwrap();
    let mut selected = elaborate(document.tree.root(), "guarded", "VersionClash").unwrap();
    let SelectedQuery::Structural {
        model, predicate, ..
    } = &mut selected.plan
    else {
        panic!("static")
    };
    let meter = core::Meter::new(Some(limit));
    assert_eq!(
        model.set_generation(mode, &meter).unwrap(),
        mode != core::GenerationMode::Generic
    );
    if representatives {
        assert_eq!(
            model
                .set_canonical_rows(&[0, 1], predicate, &meter)
                .unwrap(),
            "Package"
        );
    }
    let mut trial = Trial::default();
    let result = model.visit_admissible(&meter, |values| {
        let value = catalog(values, scope.packages, scope);
        match model.run_pinned(predicate, values, &meter).verdict {
            core::StaticVerdict::Found(_) => {
                trial.admitted.push(value);
                trial.clashes.push(value);
            }
            core::StaticVerdict::Unreachable => trial.admitted.push(value),
            core::StaticVerdict::Cutoff => return Err(core::Diagnostic::WorkLimit),
            other => panic!("invalid admitted catalog {other:?}"),
        }
        Ok(ControlFlow::<()>::Continue(()))
    });
    trial.cutoff = result == Err(core::Diagnostic::WorkLimit);
    assert!(result.is_ok() || trial.cutoff, "{result:?}");
    trial.work = meter.work();
    eprintln!(
        "production packages={} mode={mode:?} representatives={representatives} cap={limit} work={} admitted={} clashes={} cutoff={}",
        scope.packages,
        trial.work,
        trial.admitted.len(),
        trial.clashes.len(),
        trial.cutoff
    );
    trial
}
fn validate(scope: PackageScope) {
    let expected = oracle::enumerate(scope);
    let labeled = run(scope, core::GenerationMode::Structured, false, FULL_LIMIT);
    assert!(!labeled.cutoff);
    assert_eq!(labeled.admitted, expected.admitted);
    assert_eq!(labeled.clashes, expected.clashes);
    if scope.packages == 3 {
        let generic = run(scope, core::GenerationMode::Generic, false, FULL_LIMIT);
        assert!(!generic.cutoff);
        assert_eq!(generic.admitted, labeled.admitted);
        assert_eq!(generic.clashes, labeled.clashes);
    }
    let representatives = run(scope, core::GenerationMode::Structured, true, FULL_LIMIT);
    assert!(!representatives.cutoff);
    let divisor = if scope.packages == 3 { 6 } else { 24 };
    assert_eq!(
        representatives.admitted.len() * divisor,
        labeled.admitted.len()
    );
    assert_eq!(
        representatives.clashes.len() * divisor,
        labeled.clashes.len()
    );
    assert_eq!(
        oracle::expand(scope, &representatives.admitted),
        labeled.admitted.iter().copied().collect()
    );
    assert_eq!(
        oracle::expand(scope, &representatives.clashes),
        labeled.clashes.iter().copied().collect()
    );
}
#[test]
fn production_three_package_sets_order_and_orbits() {
    validate(PackageScope::THREE);
}
#[test]
#[ignore = "release scale acceptance"]
fn production_four_package_sets_order_and_orbits() {
    validate(PackageScope::FOUR);
    let progress = run(
        PackageScope::FOUR,
        core::GenerationMode::Structured,
        false,
        DEFAULT_LIMIT,
    );
    assert!(progress.cutoff);
    assert_eq!(progress.work, DEFAULT_LIMIT);
    assert!(!progress.admitted.is_empty());
}
