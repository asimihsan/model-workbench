//! Measure complete action-group reuse and cache completed groups that have no successors.
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::transition_delta::{Capture, DeltaGroup};

use super::{CheckedTemplate, InstanceReport, PrefixCounts, ProjectionReport, Query, Run, Step};
use crate::expression::dependencies::current_slots;
use crate::{Diagnostic, Meter};

const ANALYSIS_NODES: usize = 65_536;
const MAX_KEYS: usize = 16_384;
const MAX_ORDINALS: usize = 1_048_576;
const MAX_DELTA_WORDS: usize = 262_144;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ActionGroupCounts {
    pub completed: u64,
    pub empty: u64,
    pub repeated: u64,
    pub untracked: u64,
    pub named_edges: u64,
    pub generation_work: u64,
    pub repeated_generation_work: u64,
    /// Completed repeated groups that emitted at least one named edge.
    pub repeated_nonempty: u64,
    /// Named edges in repeated complete groups, including equal destinations.
    pub repeated_named_edges: u64,
    /// Generation work for those nonempty groups, excluding callback work.
    pub repeated_nonempty_generation_work: u64,
}

#[derive(Debug)]
pub struct TransitionReuseReport {
    pub reference: InstanceReport,
    /// An absent row marks a relational action, which has no certified write delta.
    pub actions: Vec<Option<ActionGroupCounts>>,
    pub retained_keys: usize,
    pub retained_ordinals: usize,
}

/// Reuse counts from the concrete states admitted by one search.
#[derive(Debug)]
pub struct TransitionReuseCounts {
    pub actions: Vec<Option<ActionGroupCounts>>,
    pub retained_keys: usize,
    pub retained_ordinals: usize,
}

#[derive(Debug)]
pub struct ProjectedTransitionReuseReport {
    pub reference: ProjectionReport,
    /// Absent when planning declines traversal or the census exceeds its cap.
    pub counts: Option<TransitionReuseCounts>,
}

/// Logical retention bounds for the experimental empty-group cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmptyGroupCacheLimits {
    keys: usize,
    ordinals: usize,
}

impl EmptyGroupCacheLimits {
    pub fn new(keys: usize, ordinals: usize) -> Option<Self> {
        (keys <= MAX_KEYS && ordinals <= MAX_ORDINALS).then_some(Self { keys, ordinals })
    }
}

impl Default for EmptyGroupCacheLimits {
    fn default() -> Self {
        Self {
            keys: MAX_KEYS,
            ordinals: MAX_ORDINALS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionCacheKind {
    EmptyGroups,
    Deltas,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionCacheAvailability {
    NotPlanned,
    AnalysisLimit,
    Ready {
        eligible_actions: usize,
        retention_disabled: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionCacheExecution {
    pub requested: TransitionCacheKind,
    pub availability: TransitionCacheAvailability,
    /// Completed eligible groups blocked by a logical retention cap.
    pub retention_limited_groups: u64,
}

impl TransitionCacheExecution {
    /// Record a request for which no executable cache plan was installed.
    pub fn not_planned(requested: TransitionCacheKind) -> Self {
        Self {
            requested,
            availability: TransitionCacheAvailability::NotPlanned,
            retention_limited_groups: 0,
        }
    }

    pub(super) fn prepared(
        requested: TransitionCacheKind,
        census: Option<&TransitionCensus>,
    ) -> Self {
        let availability = census.map_or(TransitionCacheAvailability::AnalysisLimit, |census| {
            TransitionCacheAvailability::Ready {
                eligible_actions: census
                    .actions
                    .iter()
                    .flatten()
                    .filter(|action| action.cache_eligible)
                    .count(),
                retention_disabled: census.retention.keys == 0,
            }
        });
        Self {
            requested,
            availability,
            retention_limited_groups: 0,
        }
    }

    pub(super) fn finish(&mut self, census: Option<&TransitionCensus>) {
        self.retention_limited_groups = census.map_or(0, |census| census.retention_limited_groups);
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct EmptyGroupCacheStats {
    pub hits: u64,
    /// Logical work charged for cache hits, irrespective of elapsed time.
    pub charged_work: u64,
    pub retained_keys: usize,
    pub retained_ordinals: usize,
}

#[derive(Debug)]
pub struct ProjectedEmptyCacheReport {
    pub reference: ProjectionReport,
    pub cache: Option<EmptyGroupCacheStats>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DeltaGroupCacheStats {
    pub hits: u64,
    pub replayed_edges: u64,
    pub retained_keys: usize,
    pub retained_ordinals: usize,
    pub retained_delta_words: usize,
}

#[derive(Debug)]
pub struct ProjectedDeltaCacheReport {
    pub reference: ProjectionReport,
    pub cache: Option<DeltaGroupCacheStats>,
}

#[derive(Clone, Copy, Debug)]
struct EmptyCost {
    work: u64,
    bindings: PrefixCounts,
}

#[derive(Debug)]
enum Keys {
    Observed(HashSet<Vec<u32>>),
    EmptyCosts(HashMap<Vec<u32>, u64>),
    IndexedEmptyCosts(HashMap<Vec<u32>, EmptyCost>),
    Deltas(HashMap<Vec<u32>, Rc<DeltaGroup>>),
}

#[derive(Debug)]
struct ActionCensus {
    reads: Vec<usize>,
    keys: Keys,
    cache_eligible: bool,
    counts: ActionGroupCounts,
}

pub(super) struct TransitionCensus {
    source: Option<usize>,
    actions: Vec<Option<ActionCensus>>,
    keys: usize,
    ordinals: usize,
    retention: EmptyGroupCacheLimits,
    cache_hits: u64,
    cache_work: u64,
    delta_words: usize,
    delta_edges: u64,
    retention_limited_groups: u64,
}

pub(super) struct Group {
    action: usize,
    key: Vec<u32>,
    start_work: u64,
    start_edges: u64,
    start_bindings: PrefixCounts,
    pub(super) callback_work: u64,
    pub(super) capture: Option<Capture>,
    pub(super) retention_blocked: bool,
}

impl CheckedTemplate {
    /// Observe reuse on a fixed-configured ordinary invariant check. Census
    /// analysis and retained keys have separate caps and do not change the
    /// ordinary check's deterministic work allowance.
    pub fn study_fixed_transition_reuse(
        &self,
        query: &Query,
        meter: &Meter,
    ) -> Result<Option<TransitionReuseReport>, Diagnostic> {
        if cfg!(feature = "branch-observation-study")
            || !query.is_invariant()
            || self.static_part.fixed.iter().any(Option::is_none)
        {
            return Ok(None);
        }
        let census = TransitionCensus::build(self)?;
        let mut pending = Some(census);
        let reference = self.run_with(query, None, meter, |bound, run| {
            run.transition_census = pending.take();
            let result = bound.search(query, run);
            pending = run.transition_census.take();
            result
        });
        let census = pending.expect("fixed census is returned after traversal");
        Ok(Some(TransitionReuseReport {
            reference,
            retained_keys: census.keys,
            retained_ordinals: census.ordinals,
            actions: census.into_actions(),
        }))
    }
}

impl TransitionCensus {
    pub(super) fn build(template: &CheckedTemplate) -> Result<Self, Diagnostic> {
        Self::with_keys(template, EmptyGroupCacheLimits::default(), || {
            Keys::Observed(HashSet::new())
        })
    }

    pub(super) fn empty_cache(
        template: &CheckedTemplate,
        retention: EmptyGroupCacheLimits,
    ) -> Result<Self, Diagnostic> {
        Self::with_keys(template, retention, || Keys::EmptyCosts(HashMap::new()))
    }

    pub(super) fn indexed_empty_cache(
        template: &CheckedTemplate,
        retention: EmptyGroupCacheLimits,
    ) -> Result<Self, Diagnostic> {
        Self::with_keys(template, retention, || {
            Keys::IndexedEmptyCosts(HashMap::new())
        })
    }

    pub(super) fn delta_cache(template: &CheckedTemplate) -> Result<Self, Diagnostic> {
        Self::with_keys(template, EmptyGroupCacheLimits::default(), || {
            Keys::Deltas(HashMap::new())
        })
    }

    fn with_keys(
        template: &CheckedTemplate,
        retention: EmptyGroupCacheLimits,
        keys: impl Fn() -> Keys,
    ) -> Result<Self, Diagnostic> {
        let mut remaining = ANALYSIS_NODES;
        let mut actions = Vec::with_capacity(template.actions.len());
        for (index, action) in template.actions.iter().enumerate() {
            remaining = remaining.checked_sub(1).ok_or(Diagnostic::WorkLimit)?;
            let Step::Update { guard, writes } = &action.step else {
                actions.push(None);
                continue;
            };
            let keys = keys();
            let mut reads = current_slots(guard, &mut remaining)?;
            if !matches!(&keys, Keys::EmptyCosts(_) | Keys::IndexedEmptyCosts(_)) {
                for (_, write) in writes {
                    reads.extend(current_slots(write, &mut remaining)?);
                }
            }
            // The empty cache only records exhausted groups where every
            // guard rejected its binding. No write expression ran.
            let cache_eligible = match &keys {
                Keys::Observed(_) => false,
                Keys::EmptyCosts(_) => true,
                Keys::IndexedEmptyCosts(_) => !template.parameter_widths[index].contains(&0),
                Keys::Deltas(_) => template.successor_writes[index].is_some(),
            };
            actions.push(Some(ActionCensus {
                reads: reads.into_iter().collect(),
                keys,
                cache_eligible,
                counts: ActionGroupCounts::default(),
            }));
        }
        Ok(Self {
            source: None,
            actions,
            keys: 0,
            ordinals: 0,
            retention,
            cache_hits: 0,
            cache_work: 0,
            delta_words: 0,
            delta_edges: 0,
            retention_limited_groups: 0,
        })
    }

    pub(super) fn cache_stats(&self) -> EmptyGroupCacheStats {
        EmptyGroupCacheStats {
            hits: self.cache_hits,
            charged_work: self.cache_work,
            retained_keys: self.keys,
            retained_ordinals: self.ordinals,
        }
    }

    pub(super) fn delta_stats(&self) -> DeltaGroupCacheStats {
        DeltaGroupCacheStats {
            hits: self.cache_hits,
            replayed_edges: self.delta_edges,
            retained_keys: self.keys,
            retained_ordinals: self.ordinals,
            retained_delta_words: self.delta_words,
        }
    }

    pub(super) fn record_delta_edge(&mut self) {
        self.delta_edges += 1;
    }

    pub(super) fn into_counts(self) -> TransitionReuseCounts {
        TransitionReuseCounts {
            retained_keys: self.keys,
            retained_ordinals: self.ordinals,
            actions: self.into_actions(),
        }
    }

    fn into_actions(self) -> Vec<Option<ActionGroupCounts>> {
        self.actions
            .into_iter()
            .map(|action| action.map(|action| action.counts))
            .collect()
    }

    pub(super) fn source(&mut self, index: usize) {
        self.source = Some(index);
    }

    pub(super) fn begin_indexed_empty(run: &Run<'_>, action: usize) -> Option<Group> {
        let keys = &run
            .transition_census
            .as_ref()?
            .actions
            .get(action)?
            .as_ref()?
            .keys;
        // The empty cache needs only the guard's reads, which include the
        // source sequence used to enumerate indexed candidates.
        if matches!(keys, Keys::IndexedEmptyCosts(_)) {
            Self::begin(run, action)
        } else {
            None
        }
    }

    pub(super) fn begin(run: &Run<'_>, action: usize) -> Option<Group> {
        let census = run.transition_census.as_ref()?;
        if census.retention.keys == 0 {
            return None;
        }
        let source = census.source?;
        let group = census.actions.get(action)?.as_ref()?;
        let key = run.states.project_ordinals(source, &group.reads);
        let is_delta = matches!(&group.keys, Keys::Deltas(_));
        let fits_delta = census.keys < census.retention.keys
            && key.len() <= census.retention.ordinals - census.ordinals
            && census.delta_words < MAX_DELTA_WORDS;
        let capture = (is_delta && group.cache_eligible && fits_delta).then(|| Capture {
            after_callback: run.meter.work(),
            words: 0,
            remaining_words: MAX_DELTA_WORDS - census.delta_words,
            edges: Vec::new(),
        });
        Some(Group {
            action,
            key,
            start_work: run.meter.work(),
            start_edges: run.stats.named_edges,
            start_bindings: run.prefix_counts,
            callback_work: 0,
            capture,
            retention_blocked: is_delta && group.cache_eligible && !fits_delta,
        })
    }

    pub(super) fn use_empty_hit(run: &mut Run<'_>, group: &Group) -> bool {
        let Some(census) = &mut run.transition_census else {
            return false;
        };
        let Some(action) = &census.actions[group.action] else {
            return false;
        };
        let cost = match &action.keys {
            Keys::EmptyCosts(entries) => entries.get(&group.key).map(|&work| EmptyCost {
                work,
                bindings: PrefixCounts::default(),
            }),
            Keys::IndexedEmptyCosts(entries) => entries.get(&group.key).copied(),
            _ => None,
        };
        let Some(cost) = cost else {
            return false;
        };
        // Fall through to ordinary generation if the whole charge does not
        // fit. It establishes the same exact prefix and cutoff as a miss.
        if !run.meter.try_charge(cost.work) {
            return false;
        }
        census.cache_hits += 1;
        census.cache_work += cost.work;
        run.prefix_counts.candidates = run
            .prefix_counts
            .candidates
            .saturating_add(cost.bindings.candidates);
        run.prefix_counts.rejections = run
            .prefix_counts
            .rejections
            .saturating_add(cost.bindings.rejections);
        true
    }

    pub(super) fn delta_hit(run: &mut Run<'_>, group: &Group) -> Option<Rc<DeltaGroup>> {
        let census = run.transition_census.as_mut()?;
        let Keys::Deltas(entries) = &census.actions[group.action].as_ref()?.keys else {
            return None;
        };
        let hit = Rc::clone(entries.get(&group.key)?);
        census.cache_hits += 1;
        Some(hit)
    }

    pub(super) fn complete(run: &mut Run<'_>, group: Group) {
        let Some(census) = &mut run.transition_census else {
            return;
        };
        let Some(action) = &mut census.actions[group.action] else {
            return;
        };
        let edges = run.stats.named_edges - group.start_edges;
        let generated = run.meter.work() - group.start_work - group.callback_work;
        let may_retain = census.keys < census.retention.keys
            && group.key.len() <= census.retention.ordinals - census.ordinals;
        if let Keys::Deltas(entries) = &mut action.keys {
            if edges > 0 && group.retention_blocked {
                census.retention_limited_groups = census.retention_limited_groups.saturating_add(1);
            }
            if let Some(capture) = group.capture
                && !capture.edges.is_empty()
                && let std::collections::hash_map::Entry::Vacant(entry) = entries.entry(group.key)
            {
                census.keys += 1;
                census.ordinals += entry.key().len();
                census.delta_words += capture.words;
                entry.insert(Rc::new(DeltaGroup {
                    edges: capture.edges,
                    tail: run.meter.work() - capture.after_callback,
                }));
            }
            return;
        }
        let Keys::Observed(seen) = &mut action.keys else {
            if edges == 0 && !may_retain {
                census.retention_limited_groups = census.retention_limited_groups.saturating_add(1);
            }
            if edges == 0 && may_retain {
                let ordinals = group.key.len();
                let inserted = match &mut action.keys {
                    Keys::EmptyCosts(entries) => retain_empty(entries, group.key, generated),
                    Keys::IndexedEmptyCosts(entries) => retain_empty(
                        entries,
                        group.key,
                        EmptyCost {
                            work: generated,
                            bindings: PrefixCounts {
                                candidates: run.prefix_counts.candidates
                                    - group.start_bindings.candidates,
                                rejections: run.prefix_counts.rejections
                                    - group.start_bindings.rejections,
                            },
                        },
                    ),
                    _ => false,
                };
                if inserted {
                    census.keys += 1;
                    census.ordinals += ordinals;
                }
            }
            return;
        };
        let counts = &mut action.counts;
        counts.completed = counts.completed.saturating_add(1);
        counts.empty = counts.empty.saturating_add(u64::from(edges == 0));
        counts.named_edges = counts.named_edges.saturating_add(edges);
        counts.generation_work = counts.generation_work.saturating_add(generated);
        if seen.contains(&group.key) {
            counts.repeated = counts.repeated.saturating_add(1);
            counts.repeated_generation_work =
                counts.repeated_generation_work.saturating_add(generated);
            if edges > 0 {
                counts.repeated_nonempty = counts.repeated_nonempty.saturating_add(1);
                counts.repeated_named_edges = counts.repeated_named_edges.saturating_add(edges);
                counts.repeated_nonempty_generation_work = counts
                    .repeated_nonempty_generation_work
                    .saturating_add(generated);
            }
        } else if may_retain {
            census.keys += 1;
            census.ordinals += group.key.len();
            seen.insert(group.key);
        } else {
            counts.untracked = counts.untracked.saturating_add(1);
        }
    }
}

fn retain_empty<V>(entries: &mut HashMap<Vec<u32>, V>, key: Vec<u32>, cost: V) -> bool {
    if entries.len() == entries.capacity() && entries.try_reserve(1).is_err() {
        return false;
    }
    let std::collections::hash_map::Entry::Vacant(entry) = entries.entry(key) else {
        return false;
    };
    entry.insert(cost);
    true
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use crate::{Action, Expr, Sort, Template, Value};

    use super::{MAX_DELTA_WORDS, Meter, Run, Step, TransitionCensus};

    #[test]
    fn ordered_orbits_distinguishes_delta_capacity_from_missing_interned_values() {
        let yes = Expr::Literal(Sort::Bool, Value::Bool(true));
        let template = Template {
            constants: vec![],
            variables: vec![Sort::Bool; 2],
            facts: vec![],
            init: yes.clone(),
            actions: vec![Action {
                name: "mark".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: yes.clone(),
                    writes: vec![(0, yes)],
                },
            }],
        }
        .check()
        .unwrap();
        let bound = template.bind(&[]);
        let source = vec![Value::Bool(false); 2];
        for (near_cap, intern_value, stop, expected) in [
            (true, true, false, 1),
            (true, true, true, 0),
            (false, false, false, 0),
        ] {
            let meter = Meter::new(None);
            let mut run = Run::new(&meter);
            let row = run.states.row(&source).unwrap();
            let index = run.insert(row, None).unwrap();
            let mut census = TransitionCensus::delta_cache(&template).unwrap();
            if near_cap {
                // A nullary edge with one written value needs four words.
                census.delta_words = MAX_DELTA_WORDS - 3;
            }
            census.source(index);
            run.transition_census = Some(census);
            let result = bound
                .visit_named(&source, &mut run, |run, edge| {
                    if intern_value {
                        let _ = run.states.row(&edge.target)?;
                    }
                    Ok(if stop {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    })
                })
                .unwrap();
            assert_eq!(result.is_break(), stop);
            assert_eq!(run.stats.named_edges, 1);
            let census = run.transition_census.unwrap();
            assert_eq!(census.delta_stats().retained_keys, 0);
            assert_eq!(census.retention_limited_groups, expected);
        }
    }
}
