use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use super::fairness::fair_on_loop;
use super::graph::FairLookup;
use super::{
    Bound, CheckedTemplate, Diagnostic, FairnessKind, GroundAction, LassoStart, Meter, Run, State,
    TemporalQuery, TemporalStep, Value,
};
use crate::search::replay::{ReplayError, ReplayFailure, typed};

impl CheckedTemplate {
    /// Replay a lasso under its supplied constants without regenerating instances.
    pub fn validate_pinned_lasso<T: Borrow<TemporalStep>, E>(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        start: LassoStart<'_>,
        steps: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<(), ReplayFailure<E>> {
        self.static_part
            .validate_pin(constants, meter)
            .map_err(|error| {
                if error == Diagnostic::InvalidPinnedConstants {
                    ReplayError::BadInstance
                } else {
                    ReplayError::from(error)
                }
            })?;
        self.bind(constants)
            .validate_lasso(query, start, steps, meter)
    }
}

#[derive(Clone, Copy)]
struct Observation {
    enabled_somewhere: bool,
    enabled_everywhere: bool,
    occurs: bool,
}

#[derive(Default)]
struct LoopSuccessors {
    enabled: BTreeSet<usize>,
    occurrences: BTreeMap<State, BTreeSet<usize>>,
}

impl Bound<'_> {
    fn validate_lasso<T: Borrow<TemporalStep>, E>(
        &self,
        query: &TemporalQuery,
        start: LassoStart<'_>,
        steps: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<(), ReplayFailure<E>> {
        self.template
            .check_temporal_metered(query, Some(meter))
            .map_err(|error| {
                if error == Diagnostic::WorkLimit {
                    ReplayError::Cutoff
                } else {
                    ReplayError::InvalidQuery(error)
                }
            })?;
        if !self.admissible_instance(meter).map_err(ReplayError::from)? {
            return Err(ReplayError::NoInstance.into());
        }
        self.validate_initial(start.initial, meter)?;
        let response = query
            .responses
            .get(start.response)
            .ok_or(ReplayError::BadLasso)?;
        if start.trigger > start.loop_start
            || !typed(&response.binders, start.bindings, Some(meter)).map_err(ReplayError::from)?
        {
            return Err(ReplayError::BadLasso.into());
        }
        let fairness = self
            .ground_fairness(query, meter)
            .map_err(ReplayError::from)?;
        let lookup = FairLookup::build(&fairness, meter).map_err(ReplayError::from)?;
        let mut observations = vec![
            Observation {
                enabled_somewhere: false,
                enabled_everywhere: true,
                occurs: false,
            };
            fairness.len()
        ];
        let mut previous: Option<T> = None;
        let mut loop_entry = None;
        let mut loop_cache = BTreeMap::<State, LoopSuccessors>::new();
        for (ordinal, step) in steps.into_iter().enumerate() {
            meter.charge().map_err(ReplayError::from)?;
            let step = step.map_err(ReplayFailure::Decode)?;
            let source = previous
                .as_ref()
                .map_or(start.initial, |step| destination(step.borrow()));
            if ordinal >= start.trigger {
                let mut context = self
                    .context(source, &[], start.bindings, Some(meter))
                    .with_binding_sorts(&response.binders);
                if (ordinal == start.trigger
                    && !response
                        .trigger
                        .predicate(&mut context)
                        .map_err(ReplayError::from)?)
                    || response
                        .response
                        .predicate(&mut context)
                        .map_err(ReplayError::from)?
                {
                    return Err(ReplayError::BadLasso.into());
                }
            }
            if ordinal == start.loop_start {
                loop_entry = Some(source.clone());
            }
            let valid = match step.borrow() {
                TemporalStep::Named(edge) => self
                    .allows_metered(source, edge, Some(meter))
                    .map_err(ReplayError::from)?,
                TemporalStep::Stutter(target) => source == target,
            };
            if !valid {
                return Err(ReplayError::BadEdge(ordinal).into());
            }
            if ordinal >= start.loop_start && !observations.is_empty() {
                if !loop_cache.contains_key(source) {
                    let successors = self
                        .loop_successors(source, &lookup, meter)
                        .map_err(ReplayError::from)?;
                    loop_cache.insert(source.clone(), successors);
                }
                let successors = &loop_cache[source];
                let occurred = successors.occurrences.get(destination(step.borrow()));
                for (rule, observed) in observations.iter_mut().enumerate() {
                    meter.charge().map_err(ReplayError::from)?;
                    let enabled = successors.enabled.contains(&rule);
                    observed.enabled_somewhere |= enabled;
                    observed.enabled_everywhere &= enabled;
                    // A pair can satisfy several actions regardless of its label.
                    observed.occurs |= occurred.is_some_and(|rules| rules.contains(&rule));
                }
            }
            previous = Some(step);
        }
        let Some(last) = previous else {
            return Err(ReplayError::BadLasso.into());
        };
        if loop_entry.as_ref() != Some(destination(last.borrow())) {
            return Err(ReplayError::BadLasso.into());
        }
        for (kind, observed) in lookup.kinds.iter().zip(observations) {
            meter.charge().map_err(ReplayError::from)?;
            if !fair_on_loop!(
                *kind == FairnessKind::Strong,
                observed.enabled_somewhere,
                observed.enabled_everywhere,
                observed.occurs
            ) {
                return Err(ReplayError::BadLasso.into());
            }
        }
        Ok(())
    }

    fn loop_successors(
        &self,
        source: &State,
        lookup: &FairLookup,
        meter: &Meter,
    ) -> Result<LoopSuccessors, Diagnostic> {
        let mut successors = LoopSuccessors::default();
        let mut run = Run::new(meter);
        let _ = self.visit_named(source, &mut run, |_, edge| {
            meter.charge()?;
            if &edge.target != source {
                let key = GroundAction::from(&edge);
                let matching = lookup.matched(&key);
                if !matching.is_empty() {
                    let occurrence = successors.occurrences.entry(edge.target).or_default();
                    for &rule in matching {
                        let rule = rule.index();
                        meter.charge()?;
                        successors.enabled.insert(rule);
                        occurrence.insert(rule);
                    }
                }
            }
            Ok(ControlFlow::<()>::Continue(()))
        })?;
        Ok(successors)
    }
}

fn destination(step: &TemporalStep) -> &State {
    match step {
        TemporalStep::Named(edge) => &edge.target,
        TemporalStep::Stutter(target) => target,
    }
}
