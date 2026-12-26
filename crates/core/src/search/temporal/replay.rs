mod projection;

pub use projection::{
    LassoSchedule, TemporalCall, TemporalScheduleObservations, TemporalScheduleReport,
};

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use super::fairness::fair_on_loop;
use super::graph::FairLookup;
use super::{
    Bound, CheckedTemplate, Diagnostic, FairnessKind, GroundAction, LassoAssessment, LassoStart,
    Meter, Run, State, TemporalQuery, TemporalStep, Value,
};
use crate::search::replay::{ReplayError, ReplayFailure, typed};

const MAX_EXPLAINED_RULES: usize = 32;
const MAX_EXPLAINED_POSITIONS: usize = 128;
const MAX_SHOWN_DISABLING_EDGES: usize = 128;

/// Disabling transitions for one shown rule, in loop order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReplayDisablingEdges {
    /// Complete count, including the closing edge.
    pub count: usize,
    /// Absolute zero-based source state indices of the first disabling edges.
    pub sources: Vec<usize>,
}

#[derive(Default)]
struct DisablingEdges {
    first: bool,
    previous: bool,
    edges: ReplayDisablingEdges,
}

impl DisablingEdges {
    fn record(&mut self, source: usize, destination_enabled: bool) {
        if self.previous && !destination_enabled {
            self.edges.count += 1;
            if self.edges.sources.len() < MAX_SHOWN_DISABLING_EDGES {
                self.edges.sources.push(source);
            }
        }
        self.previous = destination_enabled;
    }
}

/// Diagnostic evidence for a grounded action at a replayed state.
#[derive(Debug, PartialEq, Eq)]
pub enum ReplayGuard {
    /// The guard evaluated false. Localization is optional diagnostic work.
    False {
        conjunct: Result<Vec<usize>, Diagnostic>,
    },
    Unchanged,
    Changing,
    Relation,
}

/// Fairness observations from a successfully validated lasso.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReplayFairness {
    pub loop_start: usize,
    pub loop_positions: usize,
    pub grounded_rules: usize,
    /// The first grounded rules, in the same order as validation.
    pub rules: Vec<ReplayFairnessRule>,
}

impl ReplayFairness {
    /// The number of loop source positions retained for each shown rule.
    pub fn shown_positions(&self) -> usize {
        self.loop_positions.min(MAX_EXPLAINED_POSITIONS)
    }

    fn new(loop_start: usize, fairness: &[super::GroundFairness]) -> Self {
        Self {
            loop_start,
            loop_positions: 0,
            grounded_rules: fairness.len(),
            rules: fairness
                .iter()
                .take(MAX_EXPLAINED_RULES)
                .map(|rule| ReplayFairnessRule {
                    action: rule.key.action,
                    arguments: rule.key.bindings.clone(),
                    kind: rule.kind,
                    enabled_count: 0,
                    satisfied_count: 0,
                    positions: Vec::new(),
                })
                .collect(),
        }
    }

    fn record(&mut self, rule: usize, enabled: bool, satisfies: bool) {
        if let Some(row) = self.rules.get_mut(rule) {
            row.enabled_count += usize::from(enabled);
            row.satisfied_count += usize::from(satisfies);
            if self.loop_positions <= MAX_EXPLAINED_POSITIONS {
                row.positions
                    .push(ReplayFairnessPosition { enabled, satisfies });
            }
        }
    }
}

/// A grounded rule and its complete loop counts. Positions correspond to a
/// prefix of that loop's source states in trace order, including repeats.
#[derive(Debug, PartialEq, Eq)]
pub struct ReplayFairnessRule {
    pub action: usize,
    pub arguments: Vec<Value>,
    pub kind: FairnessKind,
    pub enabled_count: usize,
    pub satisfied_count: usize,
    pub positions: Vec<ReplayFairnessPosition>,
}

/// The rule's semantics at one loop source and adjoining replayed state pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayFairnessPosition {
    pub enabled: bool,
    pub satisfies: bool,
}

impl CheckedTemplate {
    /// Evaluate a grounded update with a caller-supplied diagnostic meter.
    pub fn diagnose_pinned_replay_guard(
        &self,
        constants: &[Value],
        state: &State,
        action: usize,
        arguments: &[Value],
        meter: &Meter,
    ) -> Result<ReplayGuard, Diagnostic> {
        let action = self.actions.get(action).ok_or(Diagnostic::InvalidLiteral)?;
        self.static_part.validate_pin(constants, meter)?;
        if !typed(&self.variables, state, Some(meter))?
            || !typed(&action.parameters, arguments, Some(meter))?
        {
            return Err(Diagnostic::InvalidLiteral);
        }
        let crate::Step::Update { guard, writes } = &action.step else {
            return Ok(ReplayGuard::Relation);
        };
        let bound = self.bind(constants);
        match bound.update(
            state,
            arguments,
            &action.parameters,
            guard,
            writes,
            Some(meter),
        )? {
            Some(target) if target == *state => Ok(ReplayGuard::Unchanged),
            Some(_) => Ok(ReplayGuard::Changing),
            None => {
                let mut context = bound
                    .context(state, &[], arguments, Some(meter))
                    .with_binding_sorts(&action.parameters);
                let conjunct = first_false_conjunct(guard, &mut context, meter);
                Ok(ReplayGuard::False { conjunct })
            }
        }
    }

    /// Replay a lasso under its supplied constants without regenerating instances.
    pub fn validate_pinned_lasso<T: Borrow<TemporalStep>, E>(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        start: LassoStart<'_>,
        steps: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<(), ReplayFailure<E>> {
        self.validate_pinned_lasso_inner::<false, false, _, _>(
            query, constants, start, steps, meter, None,
        )
        .map(drop)
    }

    /// Validate normally and retain bounded, exact observations of loop fairness.
    /// The same work is charged as in [Self::validate_pinned_lasso].
    pub fn observe_pinned_lasso<T: Borrow<TemporalStep>, E>(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        start: LassoStart<'_>,
        steps: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<ReplayFairness, ReplayFailure<E>> {
        self.validate_pinned_lasso_inner::<true, false, _, _>(
            query, constants, start, steps, meter, None,
        )
        .map(|(fairness, _)| fairness)
    }

    /// Validate normally and retain disabling edges for the shown rules.
    pub fn observe_pinned_lasso_transitions<T: Borrow<TemporalStep>, E>(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        start: LassoStart<'_>,
        steps: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<(ReplayFairness, Vec<ReplayDisablingEdges>), ReplayFailure<E>> {
        self.validate_pinned_lasso_inner::<true, true, _, _>(
            query, constants, start, steps, meter, None,
        )
    }

    /// Assess every fairness obligation after validating the lasso structure.
    /// An unfair lasso can be assessed, but strict replay still rejects it.
    pub fn assess_pinned_lasso<T: Borrow<TemporalStep>, E>(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        start: LassoStart<'_>,
        steps: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<LassoAssessment, ReplayFailure<E>> {
        let mut assessment = LassoAssessment::default();
        self.validate_pinned_lasso_inner::<false, false, _, _>(
            query,
            constants,
            start,
            steps,
            meter,
            Some(&mut assessment),
        )?;
        Ok(assessment)
    }

    fn validate_pinned_lasso_inner<
        const EXPLAIN: bool,
        const TRANSITIONS: bool,
        T: Borrow<TemporalStep>,
        E,
    >(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        start: LassoStart<'_>,
        steps: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
        assessment: Option<&mut LassoAssessment>,
    ) -> Result<(ReplayFairness, Vec<ReplayDisablingEdges>), ReplayFailure<E>> {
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
            .validate_lasso::<EXPLAIN, TRANSITIONS, _, _>(query, start, steps, meter, assessment)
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
    occurrences: BTreeMap<State, LoopOccurrence>,
    sample_index: Option<u8>,
}

#[derive(Default)]
struct LoopOccurrence {
    rules: BTreeSet<usize>,
    sample_index: Option<u8>,
}

#[derive(Default)]
struct LoopSamples {
    pairs: Vec<(u8, Option<u8>)>,
}

impl LoopSamples {
    fn remember(&mut self, source_index: &mut Option<u8>, occurrence: Option<&mut LoopOccurrence>) {
        if self.pairs.len() == MAX_EXPLAINED_POSITIONS {
            return;
        }
        let position = u8::try_from(self.pairs.len()).expect("bounded sample position");
        let source = *source_index.get_or_insert(position);
        let pair = occurrence.map(|entry| *entry.sample_index.get_or_insert(position));
        self.pairs.push((source, pair));
    }

    fn finish(&self, assessment: &mut LassoAssessment, cache: &BTreeMap<State, LoopSuccessors>) {
        let mut enabled = [None; MAX_EXPLAINED_POSITIONS];
        let mut occurs = [None; MAX_EXPLAINED_POSITIONS];
        for entry in cache.values() {
            if let Some(index) = entry.sample_index {
                enabled[usize::from(index)] = Some(&entry.enabled);
                for occurrence in entry.occurrences.values() {
                    if let Some(index) = occurrence.sample_index {
                        occurs[usize::from(index)] = Some(&occurrence.rules);
                    }
                }
            }
        }
        for rule in assessment.sample_rows(MAX_EXPLAINED_RULES) {
            assessment.rules[rule].positions = self
                .pairs
                .iter()
                .map(|&(source, pair)| ReplayFairnessPosition {
                    enabled: enabled[usize::from(source)]
                        .is_some_and(|rules| rules.contains(&rule)),
                    satisfies: pair
                        .and_then(|index| occurs[usize::from(index)])
                        .is_some_and(|rules| rules.contains(&rule)),
                })
                .collect();
        }
    }
}

impl Bound<'_> {
    fn validate_lasso<const EXPLAIN: bool, const TRANSITIONS: bool, T: Borrow<TemporalStep>, E>(
        &self,
        query: &TemporalQuery,
        start: LassoStart<'_>,
        steps: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
        mut assessment: Option<&mut LassoAssessment>,
    ) -> Result<(ReplayFairness, Vec<ReplayDisablingEdges>), ReplayFailure<E>> {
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
        let mut explanation = if EXPLAIN {
            ReplayFairness::new(start.loop_start, &fairness)
        } else {
            ReplayFairness::default()
        };
        if let Some(assessment) = assessment.as_deref_mut() {
            assessment.initialize(start.loop_start, &fairness);
        }
        let mut disabling = Vec::new();
        if TRANSITIONS {
            disabling.resize_with(explanation.rules.len(), DisablingEdges::default);
        }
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
        let mut samples = LoopSamples::default();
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
            if EXPLAIN && ordinal >= start.loop_start {
                explanation.loop_positions = ordinal - start.loop_start + 1;
            }
            if ordinal >= start.loop_start
                && let Some(assessment) = assessment.as_deref_mut()
            {
                assessment.loop_positions = ordinal - start.loop_start + 1;
            }
            if ordinal >= start.loop_start && !observations.is_empty() {
                let successors = self
                    .cached_loop_successors(&mut loop_cache, source, &lookup, meter)
                    .map_err(ReplayError::from)?;
                let mut occurred = successors.occurrences.get_mut(destination(step.borrow()));
                if assessment.is_some() {
                    samples.remember(&mut successors.sample_index, occurred.as_deref_mut());
                }
                for (rule, observed) in observations.iter_mut().enumerate() {
                    meter.charge().map_err(ReplayError::from)?;
                    let enabled = successors.enabled.contains(&rule);
                    observed.enabled_somewhere |= enabled;
                    observed.enabled_everywhere &= enabled;
                    // A pair can satisfy several actions regardless of its label.
                    let satisfies = occurred
                        .as_ref()
                        .is_some_and(|entry| entry.rules.contains(&rule));
                    observed.occurs |= satisfies;
                    if EXPLAIN {
                        explanation.record(rule, enabled, satisfies);
                    }
                    if let Some(assessment) = assessment.as_deref_mut() {
                        assessment.rules[rule].record(ordinal, enabled, satisfies);
                    }
                    if TRANSITIONS && let Some(tracker) = disabling.get_mut(rule) {
                        if ordinal == start.loop_start {
                            tracker.first = enabled;
                            tracker.previous = enabled;
                        } else {
                            tracker.record(ordinal - 1, enabled);
                        }
                    }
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
        for (rule, (kind, observed)) in lookup.kinds.iter().zip(observations).enumerate() {
            meter.charge().map_err(ReplayError::from)?;
            if !fair_on_loop!(
                *kind == FairnessKind::Strong,
                observed.enabled_somewhere,
                observed.enabled_everywhere,
                observed.occurs
            ) {
                if let Some(assessment) = assessment.as_deref_mut() {
                    assessment.rules[rule].rejects = true;
                } else {
                    return Err(ReplayError::BadLasso.into());
                }
            }
        }
        if let Some(assessment) = assessment {
            samples.finish(assessment, &loop_cache);
        }
        let disabling = if TRANSITIONS {
            let last_source = start.loop_start + explanation.loop_positions - 1;
            disabling
                .into_iter()
                .map(|mut tracker| {
                    tracker.record(last_source, tracker.first);
                    tracker.edges
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok((explanation, disabling))
    }

    fn cached_loop_successors<'a>(
        &self,
        cache: &'a mut BTreeMap<State, LoopSuccessors>,
        source: &State,
        lookup: &FairLookup,
        meter: &Meter,
    ) -> Result<&'a mut LoopSuccessors, Diagnostic> {
        if !cache.contains_key(source) {
            let successors = self.loop_successors(source, lookup, meter)?;
            cache.insert(source.clone(), successors);
        }
        Ok(cache.get_mut(source).expect("cached successors"))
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
                        occurrence.rules.insert(rule);
                    }
                }
            }
            Ok(ControlFlow::<()>::Continue(()))
        })?;
        Ok(successors)
    }
}

// Follow only conjunction operands the ordinary evaluator would visit.
fn first_false_conjunct(
    mut expression: &crate::Expr,
    context: &mut crate::expression::Context<'_, Value>,
    meter: &Meter,
) -> Result<Vec<usize>, Diagnostic> {
    let mut path = Vec::new();
    while let crate::Expr::And(parts) = expression {
        meter.charge()?;
        let mut failed = None;
        for (index, part) in parts.iter().enumerate() {
            if !part.predicate(context)? {
                failed = Some((index, part));
                break;
            }
        }
        let (index, part) = failed.ok_or(Diagnostic::InvalidLiteral)?;
        path.push(index);
        expression = part;
    }
    Ok(path)
}

fn destination(step: &TemporalStep) -> &State {
    match step {
        TemporalStep::Named(edge) => &edge.target,
        TemporalStep::Stutter(target) => target,
    }
}
