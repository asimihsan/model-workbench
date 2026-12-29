//! Behavioral traversal over independently admitted static instances.
use super::super::exhaustion::{AggregateOutcome, aggregate_exhaustion};
use super::super::{InvariantProgress, ProgressObserver, Query, Run, Stats, evaluation, invalid};
use super::*;

impl CheckedTemplate {
    pub fn set_generation(
        &mut self,
        mode: GenerationMode,
        meter: &Meter,
    ) -> Result<bool, Diagnostic> {
        self.static_part.set_generation(mode, meter)
    }

    /// Visit facts-admissible constants without evaluating initialization or actions.
    pub fn visit_admissible<B>(
        &self,
        meter: &Meter,
        visit: impl FnMut(&[Value]) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        self.static_part.visit_admissible(meter, visit)
    }

    pub fn run(&self, query: &Query, meter: &Meter) -> InstanceReport {
        self.run_with(query, None, meter, |bound, run| bound.search(query, run))
    }

    pub fn run_pinned(&self, query: &Query, constants: &[Value], meter: &Meter) -> InstanceReport {
        self.run_with(query, Some(constants), meter, |bound, run| {
            bound.search(query, run)
        })
    }

    /// Check with an opt-in progress snapshot on a labeled invariant work cutoff.
    /// Other queries return their usual report without an invariant snapshot.
    pub fn run_with_invariant_progress(
        &self,
        query: &Query,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (InstanceReport, Option<InvariantProgress>) {
        if !matches!(query, Query::Invariant(_)) {
            return (
                self.run_with(query, pinned, meter, |bound, run| bound.search(query, run)),
                None,
            );
        }
        let mut completed_instances = 0;
        let mut active = None;
        let report = self.run_with(query, pinned, meter, |bound, run| {
            let mut observer = ProgressObserver::default();
            let result = bound.search_with(query, run, |_, _| Ok(true), Some(&mut observer));
            match result {
                Ok(Verdict::Holds | Verdict::NoInitialState) => completed_instances += 1,
                Err(Verdict::Cutoff) => active = Some(observer.snapshot(run.states.len())),
                _ => {}
            }
            result
        });
        // The active traversal is recorded only when it stops on a work
        // limit. A structural cutoff between traversals has no active source.
        let progress = (report.verdict == Verdict::Cutoff).then_some(InvariantProgress {
            completed_instances,
            active,
        });
        (report, progress)
    }

    /// Check a fixed safety instance with a certified participant quotient.
    #[cfg(feature = "safety-orbit-study")]
    pub fn run_safety_orbits(
        &self,
        query: &Query,
        participant: &str,
        meter: &Meter,
    ) -> Result<InstanceReport, Diagnostic> {
        use super::super::safety_orbits::{Plan, certify_expr};

        let plan = match (|| {
            let plan = Plan::certify(self, query, participant, meter)?;
            for fact in &self.static_part.facts {
                certify_expr(fact, participant, meter, 0)?;
            }
            Ok(plan)
        })() {
            Ok(plan) => plan,
            Err(Diagnostic::WorkLimit) => {
                return Ok(InstanceReport {
                    initialization_cutoff: None,
                    verdict: Verdict::Cutoff,
                    stats: Stats {
                        work: meter.work(),
                        ..Stats::default()
                    },
                    constants: None,
                    instances: InstanceStats {
                        structural_work: meter.work(),
                        ..InstanceStats::default()
                    },
                });
            }
            Err(error) => return Err(error),
        };
        Ok(self.run_with(query, None, meter, |bound, run| {
            bound.search_with(query, run, plan.membership(), None)
        }))
    }

    pub(in crate::search) fn preflight_behavior(
        &self,
        query: &Query,
        generated: bool,
        meter: &Meter,
    ) -> Result<(), Diagnostic> {
        self.check_query_metered(query, Some(meter))?;
        self.static_part.check_generation(generated)?;
        self.execution.charge(meter)
    }

    pub(in crate::search) fn run_with(
        &self,
        query: &Query,
        pinned: Option<&[Value]>,
        meter: &Meter,
        mut search: impl FnMut(&super::super::Bound<'_>, &mut Run<'_>) -> Result<Verdict, Verdict>,
    ) -> InstanceReport {
        let storage = std::rc::Rc::new(crate::expression::StorageContext::new(self.storage_mode()));
        let mut instances = InstanceStats::default();
        let mut stats = Stats::default();
        let mut evidence = None;
        let mut initialization_cutoff = None;
        let invariant = query.is_invariant();
        let verdict = if let Err(error) = self.preflight_behavior(query, pinned.is_none(), meter) {
            invalid(error)
        } else {
            let result = self.static_part.visit(
                pinned,
                meter,
                &mut instances,
                &storage,
                |constants, instances| {
                    let before = meter.work();
                    let mut run = Run::new(meter);
                    let bound = self.bind_with_storage(constants, std::rc::Rc::clone(&storage));
                    let verdict = search(&bound, &mut run).unwrap_or_else(|verdict| verdict);
                    if run.initialization_cutoff {
                        initialization_cutoff = Some(run.states.len());
                    }
                    instances.transition_work = instances
                        .transition_work
                        .saturating_add(meter.work() - before);
                    instances.initialized = instances
                        .initialized
                        .saturating_add(u64::from(run.initialized));
                    stats.states = stats.states.saturating_add(run.states.len());
                    stats.named_edges = stats.named_edges.saturating_add(run.stats.named_edges);
                    Ok(match verdict {
                        Verdict::Holds | Verdict::Unreachable | Verdict::NoInitialState => {
                            ControlFlow::Continue(())
                        }
                        Verdict::Found(_) | Verdict::Violation(_) => {
                            evidence = Some(constants.to_vec());
                            ControlFlow::Break(verdict)
                        }
                        Verdict::Cutoff => return Err(Diagnostic::WorkLimit),
                        other => ControlFlow::Break(other),
                    })
                },
            );
            match result {
                Ok(ControlFlow::Break(verdict)) => verdict,
                Ok(ControlFlow::Continue(())) => exhausted(true, &instances, invariant),
                Err(Diagnostic::WorkLimit) => exhausted(false, &instances, invariant),
                Err(Diagnostic::InvalidPinnedConstants) => {
                    Verdict::Invalid(Diagnostic::InvalidPinnedConstants)
                }
                Err(error) => evaluation(error),
            }
        };
        stats.work = meter.work();
        instances.structural_work = stats.work.saturating_sub(instances.transition_work);
        InstanceReport {
            initialization_cutoff,
            verdict,
            stats,
            constants: evidence,
            instances,
        }
    }
}

fn exhausted(exhausted: bool, stats: &InstanceStats, invariant: bool) -> Verdict {
    match aggregate_exhaustion!(
        exhausted,
        stats.admissible != 0,
        stats.initialized != 0,
        invariant,
        AggregateOutcome
    ) {
        AggregateOutcome::Cutoff => Verdict::Cutoff,
        AggregateOutcome::NoInstance => Verdict::NoInstance,
        AggregateOutcome::NoInitialState => Verdict::NoInitialState,
        AggregateOutcome::Holds => Verdict::Holds,
        AggregateOutcome::Unreachable => Verdict::Unreachable,
    }
}
