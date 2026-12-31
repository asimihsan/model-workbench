//! Admission-only quotient for the bounded fixed safety study.
use std::collections::HashSet;
use std::convert::Infallible;
use std::ops::ControlFlow;
use std::rc::Rc;

use super::super::{
    CheckedTemplate, DeltaGroupCacheStats, EmptyGroupCacheLimits, EmptyGroupCacheStats,
    InstanceStats, ProjectedDeltaCacheReport, ProjectedEmptyCacheReport, Query, ReplayError,
    ReplayFailure, Run, State, Stats, Verdict,
    binding_prefix::{BindingExecution, PrefixCounts, PrefixPlan},
    evaluation, invalid,
    transition_census::{TransitionCacheExecution, TransitionCacheKind, TransitionCensus},
};
use super::{
    ANALYSIS_WORK_LIMIT, DependencyPlan, ReductionDecline, ReductionPlan,
    certified_slots_with_limit,
};
use crate::expression::StorageContext;
use crate::{Diagnostic, Meter, Value};

pub(in crate::search) const RETAINED_NODE_LIMIT: usize = 4_194_304;
const KEY_NODE_LIMIT: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionCutoff {
    Planning,
    DependencyAnalysis,
    Traversal,
    Retention,
    Replay,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProjectionOutcome {
    Checked(Verdict),
    Unsupported,
    ReplayRejected(ReplayError),
}

#[derive(Debug)]
pub struct ProjectionReport {
    pub outcome: ProjectionOutcome,
    /// Retained representatives and generated concrete named edges.
    pub stats: Stats,
    pub analysis_work: u64,
    pub replay_work: u64,
    /// Present when the ordered binding visitor was requested, including partial counts at cutoffs.
    pub binding_counts: Option<PrefixCounts>,
    /// Present once the ordered class traversal has prepared a binding plan.
    pub binding_execution: Option<BindingExecution>,
    /// Present when transition caching was requested.
    pub cache_execution: Option<TransitionCacheExecution>,
    pub cutoff: Option<ProjectionCutoff>,
}

impl CheckedTemplate {
    /// Experimental fixed safety traversal. This always builds its own
    /// dependency plan and never accepts a caller-supplied state key.
    pub fn study_fixed_safety_projection(
        &self,
        query: &Query,
        work_limit: u64,
    ) -> ProjectionReport {
        self.study_projected(query, work_limit, RETAINED_NODE_LIMIT, false)
    }

    /// Check with an explicit dependency ceiling inside the total work limit.
    pub fn study_fixed_safety_projection_with_analysis_limit(
        &self,
        query: &Query,
        work_limit: u64,
        analysis_work_limit: u64,
    ) -> ProjectionReport {
        self.study_projected_with_cache(
            query,
            work_limit,
            RETAINED_NODE_LIMIT,
            false,
            None,
            analysis_work_limit,
        )
    }

    /// Combine the same certified state key with ordered binding pruning.
    /// Returned violations still require ordinary concrete replay.
    pub fn study_fixed_safety_projected_prefix(
        &self,
        query: &Query,
        work_limit: u64,
    ) -> ProjectionReport {
        self.study_projected(query, work_limit, RETAINED_NODE_LIMIT, true)
    }

    /// Reapply bounded cached write deltas on the current concrete source.
    pub fn study_fixed_safety_projection_delta_cache(
        &self,
        query: &Query,
        work_limit: u64,
    ) -> ProjectedDeltaCacheReport {
        let mut cache = None;
        let reference = self.study_projected_with_cache(
            query,
            work_limit,
            RETAINED_NODE_LIMIT,
            false,
            Some(ProjectionCache::Delta(&mut cache)),
            ANALYSIS_WORK_LIMIT,
        );
        ProjectedDeltaCacheReport { reference, cache }
    }

    /// Compare empty-group caching on dependency projection without atom symmetry.
    pub fn study_fixed_safety_projection_empty_cache(
        &self,
        query: &Query,
        work_limit: u64,
    ) -> ProjectedEmptyCacheReport {
        let mut cache = None;
        let reference = self.study_projected_with_cache(
            query,
            work_limit,
            RETAINED_NODE_LIMIT,
            false,
            Some(ProjectionCache::Empty(&mut cache)),
            ANALYSIS_WORK_LIMIT,
        );
        ProjectedEmptyCacheReport { reference, cache }
    }

    pub(in crate::search) fn study_projected(
        &self,
        query: &Query,
        work_limit: u64,
        retained_node_limit: usize,
        prune_bindings: bool,
    ) -> ProjectionReport {
        self.study_projected_with_cache(
            query,
            work_limit,
            retained_node_limit,
            prune_bindings,
            None,
            ANALYSIS_WORK_LIMIT,
        )
    }

    fn study_projected_with_cache(
        &self,
        query: &Query,
        work_limit: u64,
        retained_node_limit: usize,
        prune_bindings: bool,
        cache: Option<ProjectionCache<'_>>,
        analysis_work_limit: u64,
    ) -> ProjectionReport {
        let meter = Meter::new(Some(work_limit));
        let (mut report, prepared, _) = self.prepare_projection_with_analysis_limit(
            query,
            &meter,
            prune_bindings,
            analysis_work_limit,
        );
        let Some(prepared) = prepared else {
            report.cache_execution = cache
                .as_ref()
                .map(ProjectionCache::kind)
                .map(TransitionCacheExecution::not_planned);
            return report;
        };
        self.run_prepared_projection(query, &meter, report, prepared, retained_node_limit, cache)
    }

    /// Plan once and visit representatives only when the key omits a field.
    /// None means a full key was certified and no traversal started. The caller
    /// may then run ordinary checking against the same meter. Every other
    /// result, including incomplete preparation, ends selection.
    pub fn study_distinct_safety_projection(
        &self,
        query: &Query,
        meter: &Meter,
    ) -> Option<ProjectionReport> {
        let (report, prepared, _) =
            self.prepare_projection_with_analysis_limit(query, meter, false, ANALYSIS_WORK_LIMIT);
        let Some(prepared) = prepared else {
            return Some(report);
        };
        if prepared.slots.len() == self.variables.len() {
            return None;
        }
        Some(self.run_prepared_projection(
            query,
            meter,
            report,
            prepared,
            RETAINED_NODE_LIMIT,
            None,
        ))
    }

    fn run_prepared_projection(
        &self,
        query: &Query,
        meter: &Meter,
        mut report: ProjectionReport,
        prepared: PreparedProjection<'_>,
        retained_node_limit: usize,
        cache: Option<ProjectionCache<'_>>,
    ) -> ProjectionReport {
        let mut membership =
            Membership::new(prepared.slots, prepared.argument_nodes, retained_node_limit);
        let bound = self.bind_with_storage(&prepared.constants, prepared.storage);
        let mut run = Run::new(meter);
        run.prefix_plan = prepared.prefix.as_ref();
        run.transition_census = match &cache {
            Some(ProjectionCache::Empty(_)) => {
                TransitionCensus::empty_cache(self, EmptyGroupCacheLimits::default()).ok()
            }
            Some(ProjectionCache::Delta(_)) => TransitionCensus::delta_cache(self).ok(),
            None => None,
        };
        let verdict = bound
            .search_with(
                query,
                &mut run,
                |state, meter| membership.admit(state, meter),
                None,
            )
            .unwrap_or_else(|verdict| verdict);
        let census = run.transition_census.take();
        report.cache_execution = cache.as_ref().map(ProjectionCache::kind).map(|kind| {
            let mut execution = TransitionCacheExecution::prepared(kind, census.as_ref());
            execution.finish(census.as_ref());
            execution
        });
        match cache {
            Some(ProjectionCache::Empty(stats)) => {
                *stats = census.as_ref().map(TransitionCensus::cache_stats)
            }
            Some(ProjectionCache::Delta(stats)) => {
                *stats = census.as_ref().map(TransitionCensus::delta_stats)
            }
            None => {}
        }
        if prepared.prefix.is_some() {
            report.binding_counts = Some(run.prefix_counts);
        }
        report.stats.states = run.states.len();
        report.stats.named_edges = run.stats.named_edges;
        if verdict == Verdict::Cutoff {
            report.cutoff = Some(if membership.limited {
                ProjectionCutoff::Retention
            } else {
                ProjectionCutoff::Traversal
            });
        }
        self.finish_projection(query, &prepared.constants, meter, verdict, report)
    }

    /// Inspect the planning path used by a projected safety search.
    pub fn inspect_fixed_safety_projection(&self, query: &Query, work_limit: u64) -> ReductionPlan {
        self.inspect_fixed_safety_projection_with_analysis_limit(
            query,
            work_limit,
            ANALYSIS_WORK_LIMIT,
        )
    }

    /// Inspect projection with a separate, caller-selected dependency ceiling.
    /// Analysis work remains part of the overall work allowance.
    pub fn inspect_fixed_safety_projection_with_analysis_limit(
        &self,
        query: &Query,
        work_limit: u64,
        analysis_work_limit: u64,
    ) -> ReductionPlan {
        let meter = Meter::new(Some(work_limit));
        let (report, prepared, reason) =
            self.prepare_projection_with_analysis_limit(query, &meter, false, analysis_work_limit);
        match prepared {
            Some(prepared) => ReductionPlan::ready(&meter, prepared.slots),
            None => ReductionPlan::stopped(report, reason),
        }
    }

    pub(in crate::search) fn prepare_projection_with_analysis_limit(
        &self,
        query: &Query,
        meter: &Meter,
        prune_bindings: bool,
        analysis_work_limit: u64,
    ) -> (
        ProjectionReport,
        Option<PreparedProjection<'_>>,
        ReductionDecline,
    ) {
        let mut report = ProjectionReport {
            outcome: ProjectionOutcome::Unsupported,
            stats: Stats {
                work: meter.work(),
                ..Stats::default()
            },
            analysis_work: 0,
            replay_work: 0,
            binding_counts: prune_bindings.then(PrefixCounts::default),
            binding_execution: None,
            cache_execution: None,
            cutoff: None,
        };
        #[cfg(feature = "branch-observation-study")]
        if self.projection_conflicts_with_observation(query, meter) {
            return (report, None, ReductionDecline::ObservationMode);
        }
        let Query::Invariant(predicate) = query else {
            return (report, None, ReductionDecline::QueryKind);
        };

        let storage = Rc::new(StorageContext::new(self.storage_mode()));
        let mut reason = ReductionDecline::FixedConfiguration;
        let result = meter.charge().and_then(|()| {
            for value in &self.static_part.fixed {
                meter.charge()?;
                if value.is_none() {
                    return Ok(ControlFlow::Break(Preparation::Finished(
                        ProjectionOutcome::Unsupported,
                    )));
                }
            }
            reason = ReductionDecline::ObservationMode;
            let outcome = match self.check_projection_query(query, meter) {
                Ok(true) => None,
                Ok(false) => Some(ProjectionOutcome::Unsupported),
                Err(error) => Some(ProjectionOutcome::Checked(invalid(error))),
            };
            if let Some(outcome) = outcome {
                return Ok(ControlFlow::Break(Preparation::Finished(outcome)));
            }
            self.execution.charge(meter)?;
            self.static_part.visit(
                None,
                meter,
                &mut InstanceStats::default(),
                &storage,
                |constants, _| {
                    reason = ReductionDecline::DependencyFootprint;
                    let before = meter.work();
                    let plan = certified_slots_with_limit(
                        self,
                        predicate,
                        constants,
                        meter,
                        analysis_work_limit,
                    );
                    report.analysis_work = meter.work() - before;
                    let slots = match plan? {
                        DependencyPlan::Certified(slots) => slots,
                        DependencyPlan::Unsupported => {
                            reason = ReductionDecline::TransitionForm;
                            return Ok(ControlFlow::Break(Preparation::Finished(
                                ProjectionOutcome::Unsupported,
                            )));
                        }
                        DependencyPlan::AnalysisLimit => {
                            report.cutoff = Some(ProjectionCutoff::DependencyAnalysis);
                            return Ok(ControlFlow::Break(Preparation::Finished(
                                ProjectionOutcome::Checked(Verdict::Cutoff),
                            )));
                        }
                    };
                    reason = ReductionDecline::ArgumentLayout;
                    let Some(argument_nodes) = max_argument_nodes(self, meter)? else {
                        return Ok(ControlFlow::Break(Preparation::Finished(
                            ProjectionOutcome::Unsupported,
                        )));
                    };
                    let before = meter.work();
                    let prefix = prune_bindings
                        .then(|| PrefixPlan::build(self, meter))
                        .transpose();
                    report.analysis_work += meter.work() - before;
                    Ok(ControlFlow::Break(Preparation::Ready(PreparedProjection {
                        constants: constants.to_vec(),
                        storage: Rc::clone(&storage),
                        slots: slots.into_iter().collect(),
                        argument_nodes,
                        prefix: prefix?,
                    })))
                },
            )
        });
        report.stats.work = meter.work();
        report.outcome = match result {
            Ok(ControlFlow::Break(Preparation::Ready(prepared))) => {
                return (report, Some(prepared), reason);
            }
            Ok(ControlFlow::Break(Preparation::Finished(outcome))) => outcome,
            Ok(ControlFlow::Continue(())) => ProjectionOutcome::Checked(Verdict::NoInstance),
            Err(error) => ProjectionOutcome::Checked(evaluation(error)),
        };
        if report.outcome == ProjectionOutcome::Checked(Verdict::Cutoff) {
            report.cutoff.get_or_insert(ProjectionCutoff::Planning);
        }
        (report, None, reason)
    }

    pub(in crate::search) fn finish_projection(
        &self,
        query: &Query,
        constants: &[Value],
        meter: &Meter,
        verdict: Verdict,
        mut report: ProjectionReport,
    ) -> ProjectionReport {
        report.outcome = if let Verdict::Violation(witness) = &verdict {
            let _phase = crate::observe::span(crate::observe::Phase::Replay);
            let before = meter.work();
            let replay = self.validate_pinned_path(
                query,
                constants,
                &witness.initial,
                witness.edges.iter().map(Ok::<_, Infallible>),
                meter,
            );
            report.replay_work = meter.work() - before;
            match replay {
                Ok(()) => ProjectionOutcome::Checked(verdict),
                Err(ReplayFailure::Validation(ReplayError::Cutoff)) => {
                    report.cutoff = Some(ProjectionCutoff::Replay);
                    ProjectionOutcome::Checked(Verdict::Cutoff)
                }
                Err(ReplayFailure::Validation(error)) => ProjectionOutcome::ReplayRejected(error),
                Err(ReplayFailure::Decode(impossible)) => match impossible {},
            }
        } else {
            ProjectionOutcome::Checked(verdict)
        };
        report.stats.work = meter.work();
        report
    }
}

enum Preparation<'a> {
    Ready(PreparedProjection<'a>),
    Finished(ProjectionOutcome),
}

enum ProjectionCache<'a> {
    Empty(&'a mut Option<EmptyGroupCacheStats>),
    Delta(&'a mut Option<DeltaGroupCacheStats>),
}

impl ProjectionCache<'_> {
    fn kind(&self) -> TransitionCacheKind {
        match self {
            Self::Empty(_) => TransitionCacheKind::EmptyGroups,
            Self::Delta(_) => TransitionCacheKind::Deltas,
        }
    }
}

pub(in crate::search) struct PreparedProjection<'a> {
    pub(in crate::search) constants: Vec<Value>,
    pub(in crate::search) storage: Rc<StorageContext>,
    pub(in crate::search) slots: Vec<usize>,
    pub(in crate::search) argument_nodes: usize,
    prefix: Option<PrefixPlan<'a>>,
}

fn max_argument_nodes(
    template: &CheckedTemplate,
    meter: &Meter,
) -> Result<Option<usize>, Diagnostic> {
    let mut maximum = 0;
    for action in &template.actions {
        meter.charge()?;
        let mut action_nodes = 0usize;
        for sort in &action.parameters {
            meter.charge()?;
            let Some(nodes) = sort
                .maximum_value_nodes()
                .and_then(|nodes| action_nodes.checked_add(nodes))
            else {
                return Ok(None);
            };
            action_nodes = nodes;
        }
        maximum = maximum.max(action_nodes);
    }
    Ok(Some(maximum))
}

pub(in crate::search) struct Membership<S = std::hash::RandomState> {
    slots: Vec<usize>,
    keys: HashSet<Vec<Value>, S>,
    retained_nodes: usize,
    argument_nodes: usize,
    retained_node_limit: usize,
    pub(in crate::search) limited: bool,
}

impl Membership {
    pub(in crate::search) fn new(
        slots: Vec<usize>,
        argument_nodes: usize,
        retained_node_limit: usize,
    ) -> Self {
        Self::with_hasher(
            slots,
            argument_nodes,
            retained_node_limit,
            std::hash::RandomState::new(),
        )
    }
}

impl<S: std::hash::BuildHasher> Membership<S> {
    fn with_hasher(
        slots: Vec<usize>,
        argument_nodes: usize,
        retained_node_limit: usize,
        hasher: S,
    ) -> Self {
        Self {
            slots,
            keys: HashSet::with_hasher(hasher),
            retained_nodes: 0,
            argument_nodes,
            retained_node_limit,
            limited: false,
        }
    }

    pub(in crate::search) fn admit(
        &mut self,
        source: &State,
        meter: &Meter,
    ) -> Result<bool, Diagnostic> {
        meter.charge()?;
        let mut key_nodes = 0;
        for &slot in &self.slots {
            let mut nodes = 0;
            source[slot].account_nodes(&mut nodes, Some(meter))?;
            key_nodes += nodes;
            if key_nodes > KEY_NODE_LIMIT {
                self.limited = true;
                return Err(Diagnostic::WorkLimit);
            }
        }
        let key: Vec<_> = self
            .slots
            .iter()
            .map(|&slot| source[slot].clone())
            .collect();
        if self.keys.contains(&key) {
            return Ok(false);
        }

        // Count the full concrete representative and a conservative upper
        // bound for its parent call, as well as the projected key itself.
        let mut retained = self
            .retained_nodes
            .saturating_add(key_nodes)
            .saturating_add(self.argument_nodes)
            .saturating_add(1);
        for value in source {
            let mut nodes = 0;
            value.account_nodes(&mut nodes, Some(meter))?;
            retained = retained.saturating_add(nodes);
        }
        if retained > self.retained_node_limit || self.keys.try_reserve(1).is_err() {
            self.limited = true;
            return Err(Diagnostic::WorkLimit);
        }
        self.keys.insert(key);
        self.retained_nodes = retained;
        Ok(true)
    }
}

#[cfg(all(test, not(feature = "branch-observation-study")))]
mod tests {
    use super::{super::audit, *};
    use crate::{Action, Expr, Read, Sort, Step, Template};
    use std::collections::{BTreeSet, VecDeque};

    #[test]
    fn retention_failure_cannot_admit_an_empty_key_or_prove_exhaustion() {
        let truth = Expr::Literal(Sort::Bool, Value::Bool(true));
        let template = Template {
            constants: Vec::new(),
            variables: Vec::new(),
            facts: Vec::new(),
            init: truth.clone(),
            actions: Vec::new(),
        }
        .check()
        .unwrap();
        let query = Query::Invariant(truth);
        let limited = template.study_projected(&query, 1_000, 0, false);
        assert_eq!(limited.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
        assert_eq!(limited.cutoff, Some(ProjectionCutoff::Retention));
        assert_eq!(limited.stats.states, 0);
        let enough = template.study_projected(&query, 1_000, 1, false);
        assert_eq!(enough.outcome, ProjectionOutcome::Checked(Verdict::Holds));
        assert_eq!(enough.stats.states, 1);
    }

    fn bit(state: u8, slot: usize) -> bool {
        (state & (1 << slot)) != 0
    }

    fn read_slot(slot: usize) -> Expr {
        Expr::Read(Read::Current(slot))
    }

    fn literal(value: bool) -> Expr {
        Expr::Literal(Sort::Bool, Value::Bool(value))
    }

    fn term(encoded: usize) -> Expr {
        match encoded {
            0 => literal(false),
            1 => literal(true),
            index if index % 2 == 0 => read_slot((index - 2) / 2),
            index => Expr::Not(Box::new(read_slot((index - 2) / 2))),
        }
    }

    fn eval_term(encoded: usize, state: u8) -> bool {
        if encoded < 2 {
            return encoded == 1;
        }
        bit(state, (encoded - 2) / 2) ^ (encoded % 2 != 0)
    }

    fn valuation(state: u8) -> Expr {
        Expr::And(
            (0..3)
                .map(|slot| {
                    Expr::Eq(
                        Box::new(read_slot(slot)),
                        Box::new(literal(bit(state, slot))),
                    )
                })
                .collect(),
        )
    }

    fn oracle(
        rows: &[(usize, usize, usize)],
        seeds: u8,
        watched: usize,
    ) -> (Vec<usize>, HashSet<Vec<Value>>) {
        // Compute dependency reachability by Boolean adjacency closure, not
        // the implementation's retained-slot queue.
        let mut paths = [[false; 3]; 3];
        for (index, path) in paths.iter_mut().enumerate() {
            path[index] = true;
        }
        for &(slot, guard, output) in rows {
            if guard != 0 {
                for term in [guard, output] {
                    if term >= 2 {
                        paths[slot][(term - 2) / 2] = true;
                    }
                }
            }
        }
        for via in 0..3 {
            let onward = paths[via];
            for path in &mut paths {
                if path[via] {
                    for (reachable, reachable_via) in path.iter_mut().zip(onward) {
                        *reachable |= reachable_via;
                    }
                }
            }
        }
        let slots: Vec<_> = (0..3).filter(|&slot| paths[watched][slot]).collect();

        let mut seen: BTreeSet<_> = (0..8).filter(|&state| bit(seeds, state as usize)).collect();
        let mut queue = VecDeque::from_iter(seen.iter().copied());
        while let Some(state) = queue.pop_front() {
            for &(slot, guard, output) in rows {
                if eval_term(guard, state) {
                    let target =
                        (state & !(1 << slot)) | (u8::from(eval_term(output, state)) << slot);
                    if seen.insert(target) {
                        queue.push_back(target);
                    }
                }
            }
        }
        let keys = seen
            .into_iter()
            .map(|state| {
                slots
                    .iter()
                    .map(|&slot| Value::Bool(bit(state, slot)))
                    .collect()
            })
            .collect();
        (slots, keys)
    }

    proptest::proptest! {
        #[test]
        fn complete_projection_keys_equal_the_projected_full_graph(
            rows in proptest::collection::vec((0usize..3, 0usize..8, 0usize..8), 0..7),
            seeds in proptest::prelude::any::<u8>(),
            watched in 0usize..3,
            budget in 0u64..1_500,
        ) {
            let template = Template {
                constants: Vec::new(),
                variables: vec![Sort::Bool; 3],
                facts: Vec::new(),
                init: Expr::Or((0..8).filter(|&state| bit(seeds, state as usize)).map(valuation).collect()),
                actions: rows.iter().enumerate().map(|(i, &(slot, guard, rhs))| Action {
                    name: format!("step{i}").into(),
                    parameters: vec![Sort::Bool, Sort::Bool],
                    // Exactly one binding satisfies the guard when the
                    // source-only condition holds, as in the oracle.
                    step: Step::Update {
                        guard: Expr::And(vec![
                            term(guard),
                            Expr::Read(Read::Binding(0)),
                            Expr::Read(Read::Binding(1)),
                        ]),
                        writes: vec![(slot, term(rhs))],
                    },
                }).collect(),
            }.check().unwrap();
            let property = Expr::Eq(Box::new(read_slot(watched)), Box::new(read_slot(watched)));
            let (expected_slots, expected_keys) = oracle(&rows, seeds, watched);
            let meter = Meter::new(Some(10_000));
            let analyzed = audit(&template, &property, &[], &meter, 10_000).unwrap().unwrap();
            let slots: Vec<_> = analyzed.transition_closure.into_iter().collect();
            proptest::prop_assert_eq!(&slots, &expected_slots);
            let prefix = PrefixPlan::build(&template, &meter).unwrap();
            let query = Query::Invariant(property);
            let plan = template.inspect_fixed_safety_projection(&query, 10_000);
            let audit_work = template.prepare_projection_with_analysis_limit(
                &query, &Meter::new(Some(10_000)), false, ANALYSIS_WORK_LIMIT,
            ).0.analysis_work;
            let exact = template.inspect_fixed_safety_projection_with_analysis_limit(
                &query, 10_000, audit_work,
            );
            proptest::prop_assert_eq!(&exact, &plan);
            let short = template.inspect_fixed_safety_projection_with_analysis_limit(
                &query, 10_000, audit_work - 1,
            );
            proptest::prop_assert_eq!(
                short.outcome, crate::ReductionPlanOutcome::Cutoff(ProjectionCutoff::DependencyAnalysis)
            );
            let shared_boundary = template.inspect_fixed_safety_projection_with_analysis_limit(
                &query, short.work, audit_work - 1,
            );
            proptest::prop_assert_eq!(
                shared_boundary.outcome, crate::ReductionPlanOutcome::Cutoff(ProjectionCutoff::Planning)
            );
            proptest::prop_assert_eq!(shared_boundary.work, short.work);

            proptest::prop_assert_eq!(
                plan.outcome, crate::ReductionPlanOutcome::Ready { retained_slots: expected_slots }
            );
            let stopped = template.inspect_fixed_safety_projection(&query, plan.work - 1);
            proptest::prop_assert_eq!(
                stopped.outcome, crate::ReductionPlanOutcome::Cutoff(ProjectionCutoff::Planning)
            );
            let expected_verdict = if seeds == 0 { Verdict::NoInitialState } else { Verdict::Holds };
            let mut observations = Vec::new();
            for plan in [None, Some(&prefix)] {
                let meter = Meter::new(Some(10_000));
                let mut admission = Membership::new(slots.clone(), 2, 10_000);
                let mut colliding = Membership::with_hasher(
                    slots.clone(), 2, 10_000, crate::search::states::tests::Colliding::default(),
                );
                let collision_meter = Meter::new(Some(10_000));
                let mut run = Run::new(&meter);
                run.prefix_plan = plan;
                let mut edges = Vec::new();
                let verdict = template.bind(&[]).search_with_edges(
                    &query,
                    &mut run,
                    |state, meter| {
                        let decision = admission.admit(state, meter);
                        assert_eq!(colliding.admit(state, &collision_meter), decision);
                        decision
                    },
                    None,
                    |source, edge| edges.push((source.clone(), edge.clone())),
                ).unwrap();
                proptest::prop_assert_eq!(&verdict, &expected_verdict);
                proptest::prop_assert_eq!(run.states.len(), expected_keys.len());
                proptest::prop_assert_eq!(&admission.keys, &expected_keys);
                observations.push(edges);
            }
            proptest::prop_assert_eq!(&observations[0], &observations[1]);
            #[cfg(not(feature = "shared-safety-study"))]
            let _ = budget;
            #[cfg(feature = "shared-safety-study")]
            {
                let no_watched = Query::Invariant(Expr::Not(Box::new(read_slot(watched))));
                let requests = [(&query, budget), (&no_watched, 10_000), (&no_watched, budget)];
                let cap = if budget % 2 == 0 { ANALYSIS_WORK_LIMIT } else { budget % 128 };
                let shared = if cap == ANALYSIS_WORK_LIMIT {
                    template.study_shared_projected_safety(&requests)
                } else {
                    template.study_shared_projected_safety_with_analysis_limit(&requests, cap)
                };
                for (actual, (query, limit)) in shared.results.into_iter().zip(requests) {
                    let baseline = template.study_fixed_safety_projection_with_analysis_limit(query, limit, cap);
                    proptest::prop_assert_eq!(actual.outcome, baseline.outcome);
                    proptest::prop_assert_eq!(actual.cutoff, baseline.cutoff);
                    proptest::prop_assert_eq!(actual.analysis_work, baseline.analysis_work);
                    proptest::prop_assert_eq!(actual.replay_work, baseline.replay_work);
                    proptest::prop_assert_eq!(actual.stats.work, baseline.stats.work);
                    proptest::prop_assert_eq!(actual.stats.states, baseline.stats.states);
                    proptest::prop_assert_eq!(actual.stats.named_edges, baseline.stats.named_edges);
                }
            }
        }
    }
}
