//! Share traversal after the ordinary per-query fixed-instance admission.
use super::*;

pub struct SharedInstanceRequest<'query> {
    pub query: &'query Query,
    pub limit: u64,
    /// Already charged by the caller while selecting generation policy.
    pub setup_work: u64,
}

impl CheckedTemplate {
    /// Use the same candidate, fact and transition accounting as `run` when
    /// every constant is fixed. The requests use this template's generation,
    /// storage and execution policies. An incompatible group returns `None`.
    pub fn run_shared_instances(
        &self,
        requests: &[SharedInstanceRequest<'_>],
    ) -> Option<Vec<InstanceReport>> {
        self.measure_shared_instances(requests)
            .map(|(rows, _)| rows)
    }

    /// Return physical generation counts alongside the logical per-query reports.
    /// Preflight rejection or cutoff can leave the traversal with no edges.
    pub fn measure_shared_instances(
        &self,
        requests: &[SharedInstanceRequest<'_>],
    ) -> Option<(Vec<InstanceReport>, SharedTraversal)> {
        if requests
            .iter()
            .any(|request| !request.query.is_invariant() || request.setup_work > request.limit)
        {
            return None;
        }
        let constants = self
            .static_part
            .fixed
            .iter()
            .cloned()
            .collect::<Option<Vec<_>>>()?;
        let bound = self.bind(&constants);
        let mut batch = Batch {
            slots: Vec::with_capacity(requests.len()),
            charged_traversal: 0,
        };
        let mut accounting = Vec::with_capacity(requests.len());
        for request in requests {
            let mut slot = Slot::new(request.query, request.limit);
            let charged = slot.meter.charge_unit_prefix(request.setup_work);
            debug_assert!(charged);
            let mut instances = InstanceStats::default();
            let admission = self
                .preflight_behavior(request.query, true, &slot.meter)
                .map_err(invalid)
                .and_then(|()| {
                    // A fixed template has at most one candidate, even with
                    // generation planning and pruning. Stop once it is admitted.
                    self.static_part
                        .visit(
                            None,
                            &slot.meter,
                            &mut instances,
                            &bound.storage,
                            |admitted, _| {
                                debug_assert_eq!(admitted, constants.as_slice());
                                Ok(ControlFlow::Break(()))
                            },
                        )
                        .map_err(evaluation)
                });
            match admission {
                Ok(ControlFlow::Break(())) => {}
                Ok(ControlFlow::Continue(())) => slot.finish(Verdict::NoInstance, 0, 0),
                Err(verdict) => slot.finish(verdict, 0, 0),
            }
            instances.structural_work = slot.meter.work();
            accounting.push(instances);
            batch.slots.push(slot);
        }
        let traversal = bound.run_shared_walk(&mut batch);
        Some((
            batch
                .slots
                .into_iter()
                .zip(accounting)
                .map(|(slot, mut instances)| {
                    let checked = slot.finished.expect("every admitted query has a result");
                    instances.transition_work = checked.stats.work - instances.structural_work;
                    instances.initialized = u64::from(slot.initialized);
                    InstanceReport {
                        initialization_cutoff: (slot.initializing
                            && checked.verdict == Verdict::Cutoff)
                            .then_some(checked.stats.states),
                        constants: matches!(&checked.verdict, Verdict::Violation(_))
                            .then(|| constants.clone()),
                        verdict: checked.verdict,
                        stats: checked.stats,
                        instances,
                    }
                })
                .collect(),
            traversal,
        ))
    }
}
