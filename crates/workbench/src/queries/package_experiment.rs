//! Opt-in relation-generation experiment over the source package fixture.
mod oracle;
mod production;

use std::{collections::BTreeSet, sync::Arc, time::Instant};

use constraint_solver_finite_search::{
    PrunedVisitError, VisitDecision, VisitOutcome,
    dag::{DagInsertion, SmallDag},
    visit_assignments_with_pruning,
};
use model_workbench_core as core;

use crate::{
    elaborate::{SelectedQuery, Selection, elaborate},
    prepare,
};

use super::package_scale::PackageScope;

const FULL_LIMIT: u64 = 1_000_000_000;
const DEFAULT_LIMIT: u64 = 100_000_000;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Catalog {
    names: usize,
    versions: usize,
    edges: u16,
}

fn decode(mut ordinal: usize, radix: usize, width: usize) -> [usize; 4] {
    let mut digits = [0; 4];
    for digit in digits[..width].iter_mut().rev() {
        *digit = ordinal % radix;
        ordinal /= radix;
    }
    digits
}

fn encode(digits: &[usize], radix: usize) -> usize {
    digits.iter().fold(0, |ord, digit| ord * radix + digit)
}

fn edge(width: usize, from: usize, to: usize) -> u16 {
    1 << (from * width + to)
}

fn unwrap_walk(
    result: Result<VisitOutcome<()>, PrunedVisitError<core::Diagnostic>>,
) -> Result<(), core::Diagnostic> {
    match result {
        Ok(VisitOutcome::Exhausted) => Ok(()),
        Ok(VisitOutcome::Cutoff) => Err(core::Diagnostic::WorkLimit),
        Ok(VisitOutcome::Stopped(())) => unreachable!("experiment visitor never stops"),
        Err(PrunedVisitError::Visitor(error)) => Err(error),
        Err(PrunedVisitError::InvalidPrefix { .. }) => unreachable!("bounded scan prefix"),
    }
}

fn dag_table(
    scope: PackageScope,
    meter: &core::Meter,
    tables: &mut Trial,
) -> Result<(), core::Diagnostic> {
    meter.charge()?;
    let width = scope.packages;
    let mut dag = SmallDag::new(width).unwrap();
    let axes = vec![2; width * width];
    let result = visit_assignments_with_pruning(&axes, None, |bits, _| {
        // One unit for entering the tuple and clearing this bounded graph,
        // then one per inspected bit (including any edge insertion).
        meter.charge()?;
        tables.dag_entered += 1;
        dag.clear();
        let mut mask = 0u16;
        for (index, &bit) in bits.iter().enumerate() {
            meter.charge()?;
            mask = (mask << 1) | u16::from(bit != 0);
            // The visitor varies its rightmost axis fastest. Its first
            // digit represents the highest relation ordinal.
            let ordinal = bits.len() - 1 - index;
            if bit != 0
                && dag.try_add_edge(ordinal / width, ordinal % width).unwrap()
                    == DagInsertion::WouldCycle
            {
                return Ok(VisitDecision::SkipPrefix(index + 1));
            }
        }
        tables.masks.push(mask);
        Ok(VisitDecision::Continue)
    })
    .map(|report| report.outcome);
    unwrap_walk(result)
}

#[derive(Default)]
struct Trial {
    masks: Vec<u16>,
    dag_entered: u64,
    entered: u64,
    validated: u64,
    admitted: Vec<Catalog>,
    clashes: Vec<Catalog>,
    setup_work: u64,
    work: u64,
    cutoff: bool,
}

struct Experiment<'a> {
    scope: PackageScope,
    model: &'a core::CheckedStaticTemplate,
    query: &'a core::Expr,
    policy: &'a core::Value,
    package_name: Arc<str>,
    name_name: Arc<str>,
    version_name: Arc<str>,
}

impl<'a> Experiment<'a> {
    fn new(scope: PackageScope, selected: &'a Selection) -> Self {
        let SelectedQuery::Structural {
            model, predicate, ..
        } = &selected.plan
        else {
            panic!("package experiment requires the static VersionClash query")
        };
        let [
            (name, None),
            (version, None),
            (requires, None),
            (policy, Some(value)),
        ] = selected.constants.as_slice()
        else {
            panic!("package constant shapes changed")
        };
        assert_eq!(
            [name, version, requires, policy],
            ["name", "version", "requires", "policy"]
        );
        Self {
            scope,
            model,
            query: predicate,
            policy: value,
            package_name: Arc::from("Package"),
            name_name: Arc::from("Name"),
            version_name: Arc::from("Version"),
        }
    }

    fn constants(&self, catalog: Catalog) -> Vec<core::Value> {
        let width = self.scope.packages;
        let atom = |sort: &Arc<str>, index| core::Value::Atom(Arc::clone(sort), index);
        let map = |ord, radix, label: &Arc<str>| {
            let values = decode(ord, radix, width);
            core::Value::Map(
                (0..width)
                    .map(|job| (atom(&self.package_name, job), atom(label, values[job])))
                    .collect(),
            )
        };
        let mut edges = BTreeSet::new();
        for from in 0..width {
            for to in 0..width {
                if catalog.edges & edge(width, from, to) != 0 {
                    edges.insert(core::Value::Record(vec![
                        atom(&self.package_name, from),
                        atom(&self.package_name, to),
                    ]));
                }
            }
        }
        vec![
            map(catalog.names, self.scope.names, &self.name_name),
            map(catalog.versions, self.scope.versions, &self.version_name),
            core::Value::Set(edges),
            self.policy.clone(),
        ]
    }

    fn trial(&self, representatives: bool, limit: u64) -> Trial {
        let meter = core::Meter::new(Some(limit));
        let start = Instant::now();
        let mut trial = Trial::default();
        let setup = dag_table(self.scope, &meter, &mut trial);
        trial.setup_work = meter.work();
        let result = setup.and_then(|()| self.search(representatives, &meter, &mut trial));
        match result {
            Ok(()) => {}
            Err(core::Diagnostic::WorkLimit) => trial.cutoff = true,
            Err(error) => panic!("package experiment error: {error:?}"),
        }
        trial.work = meter.work();
        eprintln!(
            "package={} names={} versions={} mode={} limit={limit} dag_entered={} dags={} setup_work={} search_work={} work={} entered={} validated={} admitted={} clashes={} cutoff={} elapsed_ms={:.3}",
            self.scope.packages,
            self.scope.names,
            self.scope.versions,
            if representatives {
                "dag+representatives"
            } else {
                "dag+labeled"
            },
            trial.dag_entered,
            trial.masks.len(),
            trial.setup_work,
            trial.work - trial.setup_work,
            trial.work,
            trial.entered,
            trial.validated,
            trial.admitted.len(),
            trial.clashes.len(),
            trial.cutoff,
            start.elapsed().as_secs_f64() * 1000.0,
        );
        trial
    }

    fn search(
        &self,
        representatives: bool,
        meter: &core::Meter,
        trial: &mut Trial,
    ) -> Result<(), core::Diagnostic> {
        let width = self.scope.packages;
        let axes = [
            self.scope.names.pow(width as u32),
            self.scope.versions.pow(width as u32),
            trial.masks.len(),
        ];
        let result = visit_assignments_with_pruning(&axes, None, |ordinals, changed| {
            meter.charge()?;
            trial.entered += 1;
            let &[names, versions, dag] = ordinals else {
                unreachable!("three package axes")
            };
            if changed < 2 {
                let name_values = decode(names, self.scope.names, width);
                let version_values = decode(versions, self.scope.versions, width);
                let mut seen = 0u8;
                let mut previous = None;
                for job in 0..width {
                    meter.charge()?;
                    let pair = name_values[job] * self.scope.versions + version_values[job];
                    let bit = 1 << pair;
                    if seen & bit != 0
                        || (representatives && previous.is_some_and(|last| last >= pair))
                    {
                        return Ok(VisitDecision::SkipPrefix(2));
                    }
                    seen |= bit;
                    previous = Some(pair);
                }
            }
            let catalog = Catalog {
                names,
                versions,
                edges: trial.masks[dag],
            };
            let values = self.constants(catalog);
            let verdict = self.model.run_pinned(self.query, &values, meter).verdict;
            match verdict {
                core::StaticVerdict::Found(found) => {
                    assert_eq!(found, values);
                    trial.admitted.push(catalog);
                    trial.clashes.push(catalog);
                }
                core::StaticVerdict::Unreachable => trial.admitted.push(catalog),
                core::StaticVerdict::NoInstance => {}
                core::StaticVerdict::Cutoff => return Err(core::Diagnostic::WorkLimit),
                core::StaticVerdict::Invalid(error)
                | core::StaticVerdict::EvaluationError(error) => {
                    return Err(error);
                }
            }
            trial.validated += 1;
            Ok(VisitDecision::Continue)
        })
        .map(|report| report.outcome);
        unwrap_walk(result)
    }
}

fn assert_complete(trial: &Trial, masks: &[u16], admitted: &[Catalog], clashes: &[Catalog]) {
    assert!(!trial.cutoff);
    assert_eq!(trial.masks, masks);
    assert_eq!(trial.admitted, admitted);
    assert_eq!(trial.clashes, clashes);
}

#[test]
fn experiment_ordinals_match_the_runtime_catalog_order() {
    use std::ops::ControlFlow;

    let scope = PackageScope::THREE;
    let document = prepare(&scope.source()).unwrap();
    let selected = elaborate(document.tree.root(), "guarded", "VersionClash").unwrap();
    let experiment = Experiment::new(scope, &selected);
    let mut expected = oracle::enumerate(scope).admitted.into_iter();
    let result = experiment
        .model
        .visit_admissible(
            &core::Meter::new(Some(crate::DEFAULT_WORK_LIMIT)),
            |values| {
                let catalog = expected.next().expect("unexpected admissible catalog");
                assert_eq!(values, experiment.constants(catalog));
                Ok(ControlFlow::<()>::Continue(()))
            },
        )
        .unwrap();
    assert!(result.is_continue());
    assert!(expected.next().is_none());
}

#[test]
#[ignore = "release-only package generation experiment"]
fn package_dag_and_representative_experiment() {
    for (scope, counts, rep_counts) in [
        (PackageScope::THREE, (25, 144, 48), (24, 8)),
        (PackageScope::FOUR, (543, 28_008, 14_112), (1_167, 588)),
    ] {
        let expected = oracle::enumerate(scope);
        assert_eq!(
            (
                expected.masks.len(),
                expected.admitted.len(),
                expected.clashes.len()
            ),
            counts
        );

        let document = prepare(&scope.source()).unwrap();
        let selected = elaborate(document.tree.root(), "guarded", "VersionClash").unwrap();
        let experiment = Experiment::new(scope, &selected);
        let complete = experiment.trial(false, FULL_LIMIT);
        assert_complete(
            &complete,
            &expected.masks,
            &expected.admitted,
            &expected.clashes,
        );

        if scope.packages == 4 {
            let limited = experiment.trial(false, DEFAULT_LIMIT);
            assert!(limited.cutoff);
            assert_eq!(limited.masks, expected.masks);
            assert_eq!(limited.work, DEFAULT_LIMIT);
            assert!(limited.validated > 0);
            assert!(!limited.admitted.is_empty());
            assert!(limited.admitted.len() < expected.admitted.len());
            assert!(expected.admitted.starts_with(&limited.admitted));
            assert!(expected.clashes.starts_with(&limited.clashes));
        }

        let representatives = experiment.trial(true, DEFAULT_LIMIT);
        let expected_admitted = oracle::representatives(scope, &expected.admitted);
        let expected_clashes = oracle::representatives(scope, &expected.clashes);
        assert_eq!(
            (expected_admitted.len(), expected_clashes.len()),
            rep_counts
        );
        assert_complete(
            &representatives,
            &expected.masks,
            &expected_admitted,
            &expected_clashes,
        );
        assert_eq!(
            oracle::expand(scope, &representatives.admitted),
            expected.admitted.iter().copied().collect()
        );
        assert_eq!(
            oracle::expand(scope, &representatives.clashes),
            expected.clashes.iter().copied().collect()
        );
    }
}
