//! Share a projected safety walk only within identical certified cohorts.
use std::collections::BTreeMap;

use super::{Batch, Slot};
use crate::Meter;
use crate::search::{
    CheckedTemplate, ProjectionCutoff, ProjectionReport, Query, Run, Verdict, evaluation,
    reduction::{
        ANALYSIS_WORK_LIMIT,
        projection::{Membership, PreparedProjection, RETAINED_NODE_LIMIT},
    },
};

#[derive(Debug)]
pub struct SharedProjectedSafetyBatch {
    pub results: Vec<ProjectionReport>,
    pub traversals: Vec<SharedProjectedTraversal>,
}

#[derive(Debug)]
pub struct SharedProjectedTraversal {
    /// Indices in the original request, including queries that stopped early.
    pub requests: Vec<usize>,
    /// Physical generation and admission work, excluding query-specific work.
    pub work: u64,
    pub named_edges: u64,
}

impl CheckedTemplate {
    /// Study shared state-safety traversal for exactly fixed bindings.
    /// Each query pays for its own certificate, logical traversal, predicates,
    /// and strict concrete replay. Only equal certified keys share admission.
    pub fn study_shared_projected_safety(
        &self,
        requests: &[(&Query, u64)],
    ) -> SharedProjectedSafetyBatch {
        self.study_shared_projected_safety_with_analysis_limit(requests, ANALYSIS_WORK_LIMIT)
    }

    /// Apply the ceiling independently to each dependency pass.
    pub fn study_shared_projected_safety_with_analysis_limit(
        &self,
        requests: &[(&Query, u64)],
        analysis_work_limit: u64,
    ) -> SharedProjectedSafetyBatch {
        self.shared_projected_safety(requests, RETAINED_NODE_LIMIT, analysis_work_limit)
    }

    fn shared_projected_safety(
        &self,
        requests: &[(&Query, u64)],
        retained_node_limit: usize,
        analysis_work_limit: u64,
    ) -> SharedProjectedSafetyBatch {
        let mut cohorts: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut results: Vec<_> = requests.iter().map(|_| None).collect();
        for (index, &(query, limit)) in requests.iter().enumerate() {
            let slot = Slot::new(query, limit);
            let (report, plan, _) = self.prepare_projection_with_analysis_limit(
                query,
                &slot.meter,
                false,
                analysis_work_limit,
            );
            if let Some(plan) = plan {
                cohorts
                    .entry(plan.slots.clone())
                    .or_default()
                    .push((index, slot, report, plan));
            } else {
                results[index] = Some(report);
            }
        }
        let mut traversals = Vec::new();
        for (slots, cohort) in cohorts {
            let mut requests = Vec::with_capacity(cohort.len());
            let mut reports = Vec::with_capacity(cohort.len());
            let mut batch = Batch {
                slots: Vec::with_capacity(cohort.len()),
                charged_traversal: 0,
            };
            let mut prepared: Option<PreparedProjection<'_>> = None;
            for (index, slot, report, plan) in cohort {
                requests.push(index);
                reports.push(report);
                batch.slots.push(slot);
                // All plans attest the same template and its fixed bindings.
                prepared.get_or_insert(plan);
            }
            let prepared = prepared.expect("nonempty cohort");
            let bound = self.bind_with_storage(&prepared.constants, prepared.storage);
            let mut membership =
                Membership::new(slots, prepared.argument_nodes, retained_node_limit);
            let meter = Meter::new(Some(0));
            let mut run = Run::new(&meter);
            let _ = batch.next_generation(&meter);
            let verdict = bound
                .shared_walk_admitted(&mut run, &mut batch, |state, meter| {
                    membership.admit(state, meter)
                })
                .unwrap_or_else(evaluation);
            batch.synchronize(&run, run.stats.named_edges);
            if membership.limited && verdict == Verdict::Cutoff {
                for (slot, report) in batch.slots.iter().zip(&mut reports) {
                    if slot.finished.is_none() {
                        report.cutoff = Some(ProjectionCutoff::Retention);
                    }
                }
            }
            batch.finish_remaining(&run, verdict);
            for ((&index, mut slot), mut report) in requests.iter().zip(batch.slots).zip(reports) {
                let result = slot.finished.take().expect("each cohort member finished");
                report.stats = result.stats;
                if result.verdict == Verdict::Cutoff && report.cutoff.is_none() {
                    report.cutoff = Some(ProjectionCutoff::Traversal);
                }
                results[index] = Some(self.finish_projection(
                    slot.query,
                    &prepared.constants,
                    &slot.meter,
                    result.verdict,
                    report,
                ));
            }
            traversals.push(SharedProjectedTraversal {
                requests,
                work: meter.work(),
                named_edges: run.stats.named_edges,
            });
        }
        SharedProjectedSafetyBatch {
            results: results
                .into_iter()
                .map(|row| row.expect("every request finished"))
                .collect(),
            traversals,
        }
    }
}

#[cfg(all(test, not(feature = "branch-observation-study")))]
mod tests {
    use super::*;
    use crate::search::{Action, ProjectionOutcome, Step, Template};
    use crate::{Expr, Read, Sort, Value};

    fn bit(value: bool) -> Expr {
        Expr::Literal(Sort::Bool, Value::Bool(value))
    }

    fn read(index: usize) -> Expr {
        Expr::Read(Read::Current(index))
    }

    fn not(expr: Expr) -> Expr {
        Expr::Not(Box::new(expr))
    }

    fn template() -> CheckedTemplate {
        Template {
            constants: vec![],
            variables: vec![Sort::Bool; 2],
            facts: vec![],
            init: not(read(1)),
            actions: [
                ("hidden", 0, not(read(0))),
                ("loop", 1, read(1)),
                ("visible", 1, bit(true)),
            ]
            .into_iter()
            .map(|(name, index, value)| Action {
                name: name.into(),
                parameters: vec![],
                step: Step::Update {
                    guard: bit(true),
                    writes: vec![(index, value)],
                },
            })
            .collect(),
        }
        .check()
        .unwrap()
    }

    fn assert_same(actual: &ProjectionReport, expected: &ProjectionReport, limit: u64) {
        assert_eq!(actual.outcome, expected.outcome, "limit {limit}");
        assert_eq!(actual.cutoff, expected.cutoff, "limit {limit}");
        assert_eq!(
            actual.analysis_work, expected.analysis_work,
            "limit {limit}"
        );
        assert_eq!(actual.replay_work, expected.replay_work, "limit {limit}");
        assert_eq!(actual.stats.work, expected.stats.work, "limit {limit}");
        assert_eq!(actual.stats.states, expected.stats.states, "limit {limit}");
        assert_eq!(
            actual.stats.named_edges, expected.stats.named_edges,
            "limit {limit}"
        );
    }

    #[test]
    fn shared_projection_matches_every_budget_and_replays_the_first_real_edge() {
        let template = template();
        let fails = Query::Invariant(not(read(1)));
        let holds = Query::Invariant(Expr::Eq(Box::new(read(1)), Box::new(read(1))));
        let other = Query::Invariant(Expr::Eq(Box::new(read(0)), Box::new(read(0))));
        let violation = template.study_fixed_safety_projection(&fails, 1_000_000);
        let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &violation.outcome else {
            panic!("{violation:?}");
        };
        assert_eq!(witness.edges.len(), 1);
        assert_eq!(witness.edges[0].name.as_ref(), "visible");
        assert_eq!(violation.stats.named_edges, 3);
        assert_eq!(
            template
                .study_fixed_safety_projection(&fails, violation.stats.work - 1)
                .cutoff,
            Some(ProjectionCutoff::Replay),
        );
        let reference = template.study_fixed_safety_projection(&holds, 1_000_000);
        assert_eq!(
            reference.outcome,
            ProjectionOutcome::Checked(Verdict::Holds)
        );
        assert_eq!(
            (reference.stats.states, reference.stats.named_edges),
            (2, 6)
        );
        for limit in 0..=reference.stats.work + 1 {
            let shared = template.study_shared_projected_safety(&[
                (&fails, limit),
                (&holds, 1_000_000),
                (&other, 1_000_000),
                (&holds, limit),
            ]);
            assert_same(
                &shared.results[0],
                &template.study_fixed_safety_projection(&fails, limit),
                limit,
            );
            assert_same(&shared.results[1], &reference, 1_000_000);
            assert_same(
                &shared.results[2],
                &template.study_fixed_safety_projection(&other, 1_000_000),
                1_000_000,
            );
            assert_same(
                &shared.results[3],
                &template.study_fixed_safety_projection(&holds, limit),
                limit,
            );
        }
        let high = template.study_shared_projected_safety(&[
            (&fails, 1_000_000),
            (&holds, 1_000_000),
            (&other, 1_000_000),
        ]);
        assert_eq!(high.traversals.len(), 2);
        let shared = high
            .traversals
            .iter()
            .find(|group| group.requests == [0, 1])
            .unwrap();
        assert_eq!(shared.named_edges, 6);
        assert!(shared.work < high.results[0].stats.work + high.results[1].stats.work);
    }

    #[test]
    fn a_dependency_cutoff_does_not_admit_the_row_to_a_shared_walk() {
        let template = template();
        let quick = Query::Invariant(bit(true));
        let expensive = Query::Invariant(Expr::And(vec![bit(true); 32]));
        let overall = 100_000;
        let cap = template
            .study_fixed_safety_projection(&quick, overall)
            .analysis_work;
        let requests = [(&quick, overall), (&expensive, overall), (&quick, overall)];
        let batch = template.study_shared_projected_safety_with_analysis_limit(&requests, cap);
        assert_eq!(batch.traversals.len(), 1);
        assert_eq!(batch.traversals[0].requests, [0, 2]);
        assert_eq!(
            batch.results[1].cutoff,
            Some(ProjectionCutoff::DependencyAnalysis)
        );
        assert_eq!(batch.results[1].stats.states, 0);
        for (actual, (query, limit)) in batch.results.iter().zip(requests) {
            let independent =
                template.study_fixed_safety_projection_with_analysis_limit(query, limit, cap);
            assert_same(actual, &independent, limit);
        }
    }

    #[test]
    fn retention_and_meter_cutoffs_can_diverge_in_the_same_admission() {
        let template = template();
        let query = Query::Invariant(not(read(1)));
        let full = template.study_projected(&query, 1_000_000, 0, false);
        assert_eq!(full.cutoff, Some(ProjectionCutoff::Retention));
        let earlier = full.stats.work - 1;
        let early = template.study_projected(&query, earlier, 0, false);
        assert_eq!(early.cutoff, Some(ProjectionCutoff::Traversal));
        let batch = template.shared_projected_safety(
            &[(&query, earlier), (&query, 1_000_000)],
            0,
            ANALYSIS_WORK_LIMIT,
        );
        assert_same(&batch.results[0], &early, earlier);
        assert_same(&batch.results[1], &full, 1_000_000);
    }
}
