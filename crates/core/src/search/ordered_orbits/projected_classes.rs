//! Certified ordered classes over the retained dependency projection.
use super::{
    OrderedAtomPartition, OrderedAtomSwap,
    coupled_certificate::planning_report,
    execution_plan::{BindingPolicy, ExecutionRequest, ReusePolicy},
    traversal,
};
use crate::search::{
    CheckedTemplate, EmptyGroupCacheLimits, ProjectedDeltaCacheReport, ProjectedEmptyCacheReport,
    ProjectedTransitionReuseReport, ProjectionOutcome, ProjectionReport, Query, ReductionDecline,
    transition_census::{TransitionCacheExecution, TransitionCensus},
};
use crate::{BindingStrategy, Meter};

mod planning;
use planning::ClassPlanningFailure;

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
        self.projected_ordered_classes(query, partitions, lifts, meter, ExecutionRequest::default())
            .0
    }

    /// Check a certified class plan with an explicit dependency ceiling.
    pub fn study_fixed_projected_ordered_classes_with_analysis_limit(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        analysis_work_limit: u64,
    ) -> ProjectionReport {
        self.projected_ordered_classes_with_analysis_limit(
            query,
            partitions,
            lifts,
            meter,
            ExecutionRequest::default(),
            analysis_work_limit,
        )
        .0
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
        let (reference, census) = self.projected_ordered_classes(
            query,
            partitions,
            lifts,
            meter,
            ExecutionRequest {
                reuse: ReusePolicy::Observe,
                ..ExecutionRequest::default()
            },
        );
        ProjectedTransitionReuseReport {
            reference,
            counts: census.map(TransitionCensus::into_counts),
        }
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
        let (reference, census) = self.projected_ordered_classes(
            query,
            partitions,
            lifts,
            meter,
            ExecutionRequest {
                reuse: ReusePolicy::EmptyGroups(limits),
                ..ExecutionRequest::default()
            },
        );
        ProjectedEmptyCacheReport {
            reference,
            cache: census.as_ref().map(TransitionCensus::cache_stats),
        }
    }

    /// Combine indexed binding generation with bounded empty-group caching.
    pub fn study_fixed_projected_ordered_class_indexed_empty_cache(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        limits: EmptyGroupCacheLimits,
    ) -> ProjectedEmptyCacheReport {
        self.check_fixed_projected_ordered_classes_with_indexed_cache(
            query, partitions, lifts, meter, limits, None,
        )
    }

    /// Check with membership indexing and bounded empty-group reuse.
    /// Cache hits retain the original logical charges, including on replay.
    pub fn check_fixed_projected_ordered_classes_with_indexed_cache(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        limits: EmptyGroupCacheLimits,
        analysis_work_limit: Option<u64>,
    ) -> ProjectedEmptyCacheReport {
        let (reference, census) = self.projected_ordered_classes_with_analysis_limit(
            query,
            partitions,
            lifts,
            meter,
            ExecutionRequest {
                bindings: BindingPolicy::Membership,
                reuse: ReusePolicy::EmptyGroups(limits),
            },
            analysis_work_limit.unwrap_or(super::super::reduction::ANALYSIS_WORK_LIMIT),
        );
        ProjectedEmptyCacheReport {
            reference,
            cache: census.as_ref().map(TransitionCensus::cache_stats),
        }
    }

    /// Replay bounded nonempty action groups within the certified quotient.
    pub fn study_fixed_projected_ordered_class_delta_cache(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
    ) -> ProjectedDeltaCacheReport {
        let (reference, census) = self.projected_ordered_classes(
            query,
            partitions,
            lifts,
            meter,
            ExecutionRequest {
                reuse: ReusePolicy::Deltas,
                ..ExecutionRequest::default()
            },
        );
        ProjectedDeltaCacheReport {
            reference,
            cache: census.as_ref().map(TransitionCensus::delta_stats),
        }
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
        let bindings = if index_membership {
            BindingPolicy::Membership
        } else {
            BindingPolicy::Prefix
        };
        self.check_fixed_projected_ordered_classes_with_bindings(
            query, partitions, lifts, meter, bindings, None,
        )
    }

    /// Check the certified ordered quotient using the requested binding strategy.
    /// Unsupported actions retain their certified fallback. Replay uses the original model.
    pub fn check_fixed_projected_ordered_classes_with_bindings(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        bindings: BindingStrategy,
        analysis_work_limit: Option<u64>,
    ) -> ProjectionReport {
        self.projected_ordered_classes_with_analysis_limit(
            query,
            partitions,
            lifts,
            meter,
            ExecutionRequest {
                bindings,
                reuse: ReusePolicy::Disabled,
            },
            analysis_work_limit.unwrap_or(super::super::reduction::ANALYSIS_WORK_LIMIT),
        )
        .0
    }

    fn projected_ordered_classes(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        request: ExecutionRequest,
    ) -> (ProjectionReport, Option<TransitionCensus>) {
        self.projected_ordered_classes_with_analysis_limit(
            query,
            partitions,
            lifts,
            meter,
            request,
            super::super::reduction::ANALYSIS_WORK_LIMIT,
        )
    }

    fn projected_ordered_classes_with_analysis_limit(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        request: ExecutionRequest,
        analysis_work_limit: u64,
    ) -> (ProjectionReport, Option<TransitionCensus>) {
        let Some(supported) = request.supported() else {
            return (planning_report(meter, ProjectionOutcome::Unsupported), None);
        };
        let (mut report, census) = self
            .with_projected_class_plan(
                query,
                partitions,
                lifts,
                meter,
                analysis_work_limit,
                |bound, plan, slots, argument_nodes| {
                    traversal::run_planned(
                        bound,
                        query,
                        meter,
                        argument_nodes,
                        supported,
                        |state, meter| {
                            let key = plan.key_on_slots(state, slots, meter)?;
                            let words = key.0.len();
                            Ok((key, words))
                        },
                    )
                    .map_err(|error| {
                        ClassPlanningFailure::at(ReductionDecline::ArgumentLayout, error)
                    })
                },
            )
            .unwrap_or_else(|failure| (failure.report(meter), None));
        if !matches!(request.bindings, BindingPolicy::Enumerate) {
            report.binding_counts.get_or_insert_default();
        }
        if report.cache_execution.is_none() {
            report.cache_execution = request
                .reuse
                .cache_kind()
                .map(TransitionCacheExecution::not_planned);
        }
        (report, census)
    }
}

#[cfg(all(test, not(feature = "branch-observation-study")))]
mod tests {
    use super::*;
    use crate::{Action, Expr, ProjectionOutcome, Read, Sort, Step, Template, Value, Verdict};

    #[test]
    fn unsupported_execution_requests_decline_before_metered_planning() {
        let truth = Expr::Literal(Sort::Bool, Value::Bool(true));
        let template = Template {
            constants: vec![],
            variables: vec![atom("A", 2)],
            facts: vec![],
            init: truth.clone(),
            actions: vec![],
        }
        .check()
        .unwrap();
        let value = Expr::Read(Read::Current(0));
        let query = Query::Invariant(equal(value.clone(), value));
        let partitions = [OrderedAtomPartition {
            sort: "A",
            classes: &[0, 0],
        }];
        let swaps = [OrderedAtomSwap {
            sort: "A",
            first: 0,
            second: 1,
        }];
        let complete = template.study_fixed_projected_ordered_classes(
            &query,
            &partitions,
            &[&swaps],
            &Meter::new(Some(10_000)),
        );
        assert_eq!(complete.outcome, ProjectionOutcome::Checked(Verdict::Holds));
        assert!(complete.analysis_work > 0);
        let empty = ReusePolicy::EmptyGroups(EmptyGroupCacheLimits::default());
        for (bindings, reuse) in [
            (BindingPolicy::Prefix, ReusePolicy::Observe),
            (BindingPolicy::Prefix, empty),
            (BindingPolicy::Prefix, ReusePolicy::Deltas),
            (BindingPolicy::Membership, ReusePolicy::Observe),
            (BindingPolicy::Membership, ReusePolicy::Deltas),
        ] {
            for limit in [0, 10_000] {
                let meter = Meter::new(Some(limit));
                let (report, census) = template.projected_ordered_classes(
                    &query,
                    &partitions,
                    &[&swaps],
                    &meter,
                    ExecutionRequest { bindings, reuse },
                );
                assert_eq!(report.outcome, ProjectionOutcome::Unsupported);
                assert_eq!(report.cutoff, None);
                assert_eq!(report.analysis_work, 0);
                assert_eq!(report.binding_counts, None);
                assert!(census.is_none());
                assert_eq!(meter.work(), 0);
            }
        }
    }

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
        let inspect = |lifts: &[&[OrderedAtomSwap<'_>]], limit| {
            template.inspect_fixed_projected_ordered_classes(
                &query,
                &partitions,
                lifts,
                &Meter::new(Some(limit)),
            )
        };
        let planned = inspect(&[&first, &second], complete.analysis_work);
        assert_eq!(planned.work, complete.analysis_work);
        assert_eq!(
            planned.outcome,
            crate::ReductionPlanOutcome::Ready {
                retained_slots: vec![0]
            }
        );
        assert_eq!(
            inspect(&[&first, &second], complete.analysis_work - 1).outcome,
            crate::ReductionPlanOutcome::Cutoff(crate::ProjectionCutoff::Planning)
        );
        assert_eq!(
            inspect(&[&first], 1_000_000).outcome,
            crate::ReductionPlanOutcome::Declined(ReductionDecline::SymmetryClass)
        );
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
        let declined = template.inspect_fixed_projected_ordered_classes(
            &pins_last,
            &partitions,
            &[&first, &second],
            &Meter::new(Some(1_000_000)),
        );
        assert_eq!(
            declined.outcome,
            crate::ReductionPlanOutcome::Declined(ReductionDecline::SymmetryCertificate)
        );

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

#[cfg(all(test, not(feature = "branch-observation-study")))]
#[path = "projected_classes/expansion_tests.rs"]
mod expansion_tests;
