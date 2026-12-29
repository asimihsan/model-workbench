//! Certified ordered classes over the retained dependency projection.
use std::collections::BTreeSet;

use super::coupled_certificate::{Certificate, dependency_analysis_cutoff, planning_report};
use super::equivariance::{Image, bounded_arguments, coupled_image, fixed_constants};
use super::{OrderedAtomPartition, OrderedAtomSwap, Swap, traversal};
use crate::search::{
    CheckedTemplate, DeltaGroupCacheStats, EmptyGroupCacheLimits, EmptyGroupCacheStats,
    ProjectedDeltaCacheReport, ProjectedEmptyCacheReport, ProjectedTransitionReuseReport,
    ProjectionOutcome, ProjectionReport, Query, TransitionReuseCounts, Verdict,
    binding_prefix::PrefixPlan,
    invalid,
    reduction::{DependencyPlan, certified_slots},
    transition_census::TransitionCensus,
};
use crate::{Diagnostic, Meter, Sort};

const MAX_GENERATORS: usize = 16;

enum Study<'a> {
    Observe(&'a mut Option<TransitionReuseCounts>),
    CacheEmpty(&'a mut Option<EmptyGroupCacheStats>, EmptyGroupCacheLimits),
    CacheDelta(&'a mut Option<DeltaGroupCacheStats>),
    Bindings { index_membership: bool },
}

impl CheckedTemplate {
    /// Project a fixed safety query and admit representatives of certified
    /// atom classes in the retained ordered state.
    ///
    /// Supply one full involution per adjacent pair in each class, ordered
    /// by sort name, class's first ordinal, and lower ordinal within the
    /// class. Each involution must restrict to precisely its adjacent
    /// transposition on the retained slots. Additional swaps may lift that
    /// transposition through payload ordinals in omitted slots.
    pub fn study_fixed_projected_ordered_classes(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
    ) -> ProjectionReport {
        self.projected_ordered_classes(query, partitions, lifts, meter, None)
    }

    /// Measure repeated concrete inputs after certified projection and symmetry.
    /// The observation has its own analysis and storage caps. All validation,
    /// traversal charges and mandatory witness replay use the ordinary quotient.
    pub fn study_fixed_projected_ordered_class_reuse(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
    ) -> ProjectedTransitionReuseReport {
        let mut counts = None;
        let reference = self.projected_ordered_classes(
            query,
            partitions,
            lifts,
            meter,
            Some(Study::Observe(&mut counts)),
        );
        ProjectedTransitionReuseReport { reference, counts }
    }

    /// Skip previously completed deterministic action groups with no successors.
    /// A hit pays original logical work up front. Groups whose full charge
    /// would exceed the allowance use ordinary evaluation.
    pub fn study_fixed_projected_ordered_class_empty_cache(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
    ) -> ProjectedEmptyCacheReport {
        self.study_fixed_projected_ordered_class_empty_cache_with_limits(
            query,
            partitions,
            lifts,
            meter,
            EmptyGroupCacheLimits::default(),
        )
    }

    /// Compare deterministic cache retention bounds without changing search work.
    pub fn study_fixed_projected_ordered_class_empty_cache_with_limits(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        limits: EmptyGroupCacheLimits,
    ) -> ProjectedEmptyCacheReport {
        let mut cache = None;
        let reference = self.projected_ordered_classes(
            query,
            partitions,
            lifts,
            meter,
            Some(Study::CacheEmpty(&mut cache, limits)),
        );
        ProjectedEmptyCacheReport { reference, cache }
    }

    /// Replay bounded nonempty action groups within the certified quotient.
    pub fn study_fixed_projected_ordered_class_delta_cache(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
    ) -> ProjectedDeltaCacheReport {
        let mut cache = None;
        let reference = self.projected_ordered_classes(
            query,
            partitions,
            lifts,
            meter,
            Some(Study::CacheDelta(&mut cache)),
        );
        ProjectedDeltaCacheReport { reference, cache }
    }

    /// Compare prefix pruning with optional sparse membership indexing after certification.
    pub fn study_fixed_projected_ordered_class_bindings(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        index_membership: bool,
    ) -> ProjectionReport {
        let mut report = self.projected_ordered_classes(
            query,
            partitions,
            lifts,
            meter,
            Some(Study::Bindings { index_membership }),
        );
        report.binding_counts.get_or_insert_default();
        report
    }

    fn projected_ordered_classes(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        study: Option<Study<'_>>,
    ) -> ProjectionReport {
        let result = (|| {
            let Query::Invariant(property) = query else {
                return Err(Diagnostic::InvalidRead);
            };
            #[cfg(feature = "branch-observation-study")]
            if self.projection_conflicts_with_observation(query, meter) {
                return Err(Diagnostic::InvalidRead);
            }
            if lifts.is_empty() || lifts.len() > MAX_GENERATORS {
                return Err(Diagnostic::InvalidRead);
            }
            let constants = fixed_constants(self, meter)?;
            let bound = self.bind(&constants);
            match self.check_projection_query(query, meter) {
                Ok(true) => {}
                Ok(false) => return Err(Diagnostic::InvalidRead),
                Err(error) => {
                    return Ok(planning_report(
                        meter,
                        ProjectionOutcome::Checked(invalid(error)),
                    ));
                }
            }
            match bound.preflight_checked_fixed(meter) {
                Ok(true) => {}
                Ok(false) => {
                    return Ok(planning_report(
                        meter,
                        ProjectionOutcome::Checked(Verdict::NoInstance),
                    ));
                }
                Err(verdict) => {
                    return Ok(planning_report(meter, ProjectionOutcome::Checked(verdict)));
                }
            }
            let slots = match certified_slots(self, property, &constants, meter)? {
                DependencyPlan::Certified(slots) => slots,
                DependencyPlan::Unsupported => return Err(Diagnostic::InvalidRead),
                DependencyPlan::AnalysisLimit => return Ok(dependency_analysis_cutoff(meter)),
            };
            let plan = self.ordered_orbit_plan(partitions, meter)?;
            let mut retained_sorts = BTreeSet::new();
            for &slot in &slots {
                collect_atom_sorts(&self.variables[slot], &mut retained_sorts, meter)?;
            }
            let mut generators = plan.generators();
            for &lift in lifts {
                let swap = generators.next().ok_or(Diagnostic::InvalidRead)?;
                let image = coupled_image(self, lift, meter)?;
                check_restriction(swap, &image, &retained_sorts, meter)?;
                Certificate {
                    bound: &bound,
                    image: &image,
                    meter,
                }
                .prove(property)?;
            }
            if generators.next().is_some() {
                return Err(Diagnostic::InvalidRead);
            }
            let argument_nodes = bounded_arguments(self, meter)?;
            let mut census = match &study {
                Some(Study::Observe(_)) => TransitionCensus::build(self).ok(),
                Some(Study::CacheEmpty(_, limits)) => {
                    TransitionCensus::empty_cache(self, *limits).ok()
                }
                Some(Study::CacheDelta(_)) => TransitionCensus::delta_cache(self).ok(),
                Some(Study::Bindings { .. }) | None => None,
            };
            let prefix = match study.as_ref() {
                Some(Study::Bindings { index_membership }) => {
                    Some(PrefixPlan::build_for(self, meter, *index_membership)?)
                }
                _ => None,
            };
            let traversal_study = match prefix.as_ref() {
                Some(prefix) => traversal::Study::Bindings(prefix),
                None => traversal::Study::Census(&mut census),
            };
            let reference = traversal::run_study(
                &bound,
                query,
                meter,
                meter.work(),
                argument_nodes,
                traversal_study,
                |state, meter| {
                    let key = plan.key_on_slots(state, &slots, meter)?;
                    let words = key.0.len();
                    Ok((key, words))
                },
            );
            match study {
                Some(Study::Observe(counts)) => {
                    *counts = census.map(TransitionCensus::into_counts);
                }
                Some(Study::CacheEmpty(cache, _)) => {
                    *cache = census.as_ref().map(TransitionCensus::cache_stats);
                }
                Some(Study::CacheDelta(cache)) => {
                    *cache = census.as_ref().map(TransitionCensus::delta_stats);
                }
                Some(Study::Bindings { .. }) | None => {}
            }
            Ok(reference)
        })();
        result.unwrap_or_else(|error| {
            let outcome = if error == Diagnostic::WorkLimit {
                ProjectionOutcome::Checked(Verdict::Cutoff)
            } else {
                ProjectionOutcome::Unsupported
            };
            planning_report(meter, outcome)
        })
    }
}

// The orbit planner bounds nesting and rejects unordered state before this walk.
fn collect_atom_sorts<'a>(
    sort: &'a Sort,
    names: &mut BTreeSet<&'a str>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    meter.charge()?;
    match sort {
        Sort::Atom { name, .. } => {
            names.insert(name);
        }
        Sort::Record(fields) => {
            for field in fields {
                collect_atom_sorts(field, names, meter)?;
            }
        }
        Sort::Seq(item, _) => collect_atom_sorts(item, names, meter)?,
        _ => {}
    }
    Ok(())
}

fn check_restriction(
    swap: Swap<'_>,
    image: &Image<'_>,
    retained_sorts: &BTreeSet<&str>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    if !retained_sorts.contains(swap.sort)
        || image.get(&(swap.sort, swap.first)) != Some(&swap.second)
        || image.get(&(swap.sort, swap.second)) != Some(&swap.first)
    {
        return Err(Diagnostic::InvalidRead);
    }
    for &(sort, from) in image.keys() {
        meter.charge()?;
        if retained_sorts.contains(sort)
            && (sort != swap.sort || (from != swap.first && from != swap.second))
        {
            return Err(Diagnostic::InvalidRead);
        }
    }
    Ok(())
}

#[cfg(all(test, not(feature = "branch-observation-study")))]
mod tests {
    use super::*;
    use crate::{Action, Expr, Read, Step, Template, Value};

    fn atom(name: &str, size: usize) -> Sort {
        Sort::Atom {
            name: name.into(),
            size,
        }
    }

    fn equal(left: Expr, right: Expr) -> Expr {
        Expr::Eq(Box::new(left), Box::new(right))
    }

    #[test]
    fn a_diagonal_automorphism_does_not_certify_a_single_axis() {
        let a = Expr::Read(Read::Current(0));
        let b = Expr::Field(Box::new(Expr::Read(Read::Current(1))), 0);
        let a0 = Expr::Literal(atom("A", 2), Value::Atom("A".into(), 0));
        let a1 = Expr::Literal(atom("A", 2), Value::Atom("A".into(), 1));
        let b0 = Expr::Literal(atom("B", 2), Value::Atom("B".into(), 0));
        let agreement = equal(equal(a.clone(), a0.clone()), equal(b, b0));
        let template = Template {
            constants: vec![],
            variables: vec![atom("A", 2), Sort::Record(vec![atom("B", 2)])],
            facts: vec![],
            init: agreement.clone(),
            actions: vec![Action {
                name: "flip".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: Expr::Literal(Sort::Bool, Value::Bool(true)),
                    writes: vec![(
                        0,
                        Expr::If(Box::new(equal(a, a0.clone())), Box::new(a1), Box::new(a0)),
                    )],
                },
            }],
        }
        .check()
        .unwrap();
        let query = Query::Invariant(agreement);
        let lift = [
            OrderedAtomSwap {
                sort: "A",
                first: 0,
                second: 1,
            },
            OrderedAtomSwap {
                sort: "B",
                first: 0,
                second: 1,
            },
        ];
        let diagonal = template.study_fixed_certified_coupled_safety(
            &query,
            &lift,
            &Meter::new(Some(1_000_000)),
        );
        let ProjectionOutcome::Checked(Verdict::Violation(witness)) = diagonal.outcome else {
            panic!("{diagonal:?}");
        };
        assert_eq!(witness.edges.len(), 1);
        assert!(diagonal.replay_work > 0);

        let report = template.study_fixed_projected_ordered_classes(
            &query,
            &[OrderedAtomPartition {
                sort: "A",
                classes: &[0, 0],
            }],
            &[&lift],
            &Meter::new(Some(1_000_000)),
        );
        assert_eq!(report.outcome, ProjectionOutcome::Unsupported);
        assert_eq!(report.stats.states, 0);
    }

    #[test]
    fn a_three_atom_class_requires_both_generators() {
        let a = Expr::Read(Read::Current(0));
        let template = Template {
            constants: vec![],
            variables: vec![atom("A", 3)],
            facts: vec![],
            init: Expr::Literal(Sort::Bool, Value::Bool(true)),
            actions: vec![],
        }
        .check()
        .unwrap();
        let query = Query::Invariant(equal(a.clone(), a));
        let first = [OrderedAtomSwap {
            sort: "A",
            first: 0,
            second: 1,
        }];
        let second = [OrderedAtomSwap {
            sort: "A",
            first: 1,
            second: 2,
        }];
        let partitions = [OrderedAtomPartition {
            sort: "A",
            classes: &[0, 0, 0],
        }];
        let run = |lifts: &[&[OrderedAtomSwap<'_>]], limit| {
            template.study_fixed_projected_ordered_classes(
                &query,
                &partitions,
                lifts,
                &Meter::new(Some(limit)),
            )
        };

        let complete = run(&[&first, &second], 1_000_000);
        assert_eq!(complete.outcome, ProjectionOutcome::Checked(Verdict::Holds));
        assert_eq!(complete.stats.states, 1);
        for wrong in [
            &[first.as_slice()][..],
            &[first.as_slice(), first.as_slice()][..],
        ] {
            let report = run(wrong, 1_000_000);
            assert_eq!(report.outcome, ProjectionOutcome::Unsupported);
            assert_eq!(report.stats.states, 0);
        }
        let pins_last = Query::Invariant(Expr::Not(Box::new(equal(
            Expr::Read(Read::Current(0)),
            Expr::Literal(atom("A", 3), Value::Atom("A".into(), 2)),
        ))));
        let only_first = template.study_fixed_certified_coupled_safety(
            &pins_last,
            &first,
            &Meter::new(Some(1_000_000)),
        );
        assert!(matches!(
            only_first.outcome,
            ProjectionOutcome::Checked(Verdict::Violation(_))
        ));
        let whole_class = template.study_fixed_projected_ordered_classes(
            &pins_last,
            &partitions,
            &[&first, &second],
            &Meter::new(Some(1_000_000)),
        );
        assert_eq!(whole_class.outcome, ProjectionOutcome::Unsupported);
        assert_eq!(whole_class.stats.states, 0);

        let before = run(&[&first, &second], complete.analysis_work - 1);
        assert_eq!(before.cutoff, Some(crate::ProjectionCutoff::Planning));
        assert_eq!(before.stats.states, 0);
    }
    #[test]
    fn projected_census_counts_concrete_repeats_with_identical_work() {
        let a = Expr::Read(Read::Current(0));
        let live = Expr::Read(Read::Current(1));
        let truth = Expr::Literal(Sort::Bool, Value::Bool(true));
        let template = Template {
            constants: vec![],
            variables: vec![atom("A", 3), Sort::Bool],
            facts: vec![],
            init: truth.clone(),
            actions: vec![Action {
                name: "mark".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: truth.clone(),
                    writes: vec![(1, truth)],
                },
            }],
        }
        .check()
        .unwrap();
        let query = Query::Invariant(Expr::And(vec![
            equal(a.clone(), a),
            equal(live.clone(), live),
        ]));
        let first = [OrderedAtomSwap {
            sort: "A",
            first: 0,
            second: 1,
        }];
        let second = [OrderedAtomSwap {
            sort: "A",
            first: 1,
            second: 2,
        }];
        let partitions = [OrderedAtomPartition {
            sort: "A",
            classes: &[0, 0, 0],
        }];
        let lifts: &[&[OrderedAtomSwap<'_>]] = &[&first, &second];
        let reference = |limit| {
            template.study_fixed_projected_ordered_classes(
                &query,
                &partitions,
                lifts,
                &Meter::new(Some(limit)),
            )
        };
        let observe = |limit| {
            template.study_fixed_projected_ordered_class_reuse(
                &query,
                &partitions,
                lifts,
                &Meter::new(Some(limit)),
            )
        };
        let full = reference(1_000_000);
        assert_eq!(full.outcome, ProjectionOutcome::Checked(Verdict::Holds));
        assert_eq!((full.stats.states, full.stats.named_edges), (2, 2));
        for limit in [full.stats.work - 1, full.stats.work, full.stats.work + 1] {
            let expected = reference(limit);
            let study = observe(limit);
            assert_eq!(study.reference.outcome, expected.outcome);
            assert_eq!(study.reference.cutoff, expected.cutoff);
            assert_eq!(study.reference.stats.work, expected.stats.work);
            assert_eq!(study.reference.stats.states, expected.stats.states);
            assert_eq!(
                study.reference.stats.named_edges,
                expected.stats.named_edges
            );
        }

        let study = observe(full.stats.work);
        let counts = study.counts.unwrap();
        let action = counts.actions[0].as_ref().unwrap();
        assert_eq!(
            (action.completed, action.repeated, action.untracked),
            (2, 1, 0)
        );
        assert_eq!(action.named_edges, 2);
        assert_eq!((counts.retained_keys, counts.retained_ordinals), (1, 0));

        for limit in 0..=full.stats.work + 1 {
            let measured = template.study_fixed_projected_ordered_class_delta_cache(
                &query,
                &partitions,
                lifts,
                &Meter::new(Some(limit)),
            );
            let expected = reference(limit);
            assert_eq!(measured.reference.outcome, expected.outcome, "{limit}");
            assert_eq!(measured.reference.cutoff, expected.cutoff, "{limit}");
            assert_eq!(measured.reference.stats, expected.stats, "{limit}");
            assert_eq!(
                measured.reference.analysis_work, expected.analysis_work,
                "{limit}"
            );
            if limit == full.stats.work {
                let cache = measured.cache.unwrap();
                assert_eq!(
                    (cache.hits, cache.replayed_edges, cache.retained_keys),
                    (1, 1, 1)
                );
                assert_eq!(cache.retained_ordinals, 0);
                assert!(cache.retained_delta_words > 0);
            }
        }
    }

    #[test]
    fn empty_cache_preserves_distinct_bindings_and_every_budget_boundary() {
        let a = Expr::Read(Read::Current(0));
        let flag = Expr::Read(Read::Current(1));
        let truth = Expr::Literal(Sort::Bool, Value::Bool(true));
        let template = Template {
            constants: vec![],
            variables: vec![atom("A", 2), Sort::Bool],
            facts: vec![],
            init: truth,
            actions: vec![
                Action {
                    name: "disabled".into(),
                    parameters: vec![atom("A", 2)],
                    step: Step::Update {
                        guard: Expr::Literal(Sort::Bool, Value::Bool(false)),
                        writes: vec![(1, flag.clone())],
                    },
                },
                Action {
                    name: "whenLive".into(),
                    parameters: vec![],
                    step: Step::Update {
                        guard: flag.clone(),
                        writes: vec![],
                    },
                },
            ],
        }
        .check()
        .unwrap();
        let query = Query::Invariant(Expr::And(vec![
            equal(a.clone(), a),
            equal(flag.clone(), flag),
        ]));
        let swap = [OrderedAtomSwap {
            sort: "A",
            first: 0,
            second: 1,
        }];
        let partitions = [OrderedAtomPartition {
            sort: "A",
            classes: &[0, 0],
        }];
        let reference = |limit| {
            template.study_fixed_projected_ordered_classes(
                &query,
                &partitions,
                &[&swap],
                &Meter::new(Some(limit)),
            )
        };
        let cached = |limit| {
            template.study_fixed_projected_ordered_class_empty_cache(
                &query,
                &partitions,
                &[&swap],
                &Meter::new(Some(limit)),
            )
        };
        let full = cached(1_000_000);
        assert_eq!(
            full.reference.outcome,
            ProjectionOutcome::Checked(Verdict::Holds)
        );
        assert_eq!(
            (
                full.reference.stats.states,
                full.reference.stats.named_edges
            ),
            (2, 1)
        );
        let counts = full.cache.unwrap();
        assert_eq!(
            (counts.hits, counts.retained_keys, counts.retained_ordinals),
            (1, 2, 1)
        );
        assert!(counts.charged_work >= 2);
        for limit in 0..=full.reference.stats.work + 1 {
            let expected = reference(limit);
            let actual = cached(limit).reference;
            assert_eq!(actual.outcome, expected.outcome, "at {limit}");
            assert_eq!(actual.cutoff, expected.cutoff, "at {limit}");
            assert_eq!(actual.stats, expected.stats, "at {limit}");
            assert_eq!(actual.analysis_work, expected.analysis_work, "at {limit}");
            assert_eq!(actual.replay_work, expected.replay_work, "at {limit}");
        }
    }
}
